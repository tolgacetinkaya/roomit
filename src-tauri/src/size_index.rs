use roomit_core::{EntryKind, SizeSink, SizedEntry};
use rusqlite::{Connection, OpenFlags, params};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, io, path::PathBuf,
    sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}};
use tempfile::TempDir;

const PAGE_SIZE: usize = 50;
const INSERT: &str = "INSERT OR REPLACE INTO entries(kind,sort_key,path,search_key,complete,parent_key,allocated) VALUES(?1,?2,?3,?4,?5,?6,?7)";
const FILTER: &str = "kind=?1 AND sort_key<=?2 AND instr(search_key,?3)>0";

fn kind_number(kind: &str) -> Result<i64, String> {
    match kind { "file" => Ok(0), "directory" => Ok(1), _ => Err("Invalid item type.".into()) }
}
fn search_key(text: &str) -> String { text.replace('I', "ı").replace('İ', "i").to_lowercase() }
fn size_key(bytes: u64) -> String { format!("{:020}", u64::MAX - bytes) }
pub(crate) fn map_key(path: &str) -> String {
    let path = path.replace('\\', "/");
    if path.as_bytes().get(1) == Some(&b':') { path.trim_end_matches('/').to_lowercase() } else { path.trim_end_matches('/').to_string() }
}

/// This writer owns an app-created temporary database, never a scanned file.
/// Each insert updates the disk B-tree; there is no final all-results sort.
pub(crate) struct IndexWriter {
    pub track_sessions: bool,
    pub category_roots: Vec<(PathBuf, String)>,
    pub breakdown: crate::storage::Breakdown,
    pub skipped_models: usize,
    connection: Connection,
    directory: TempDir,
    rows_in_batch: usize,
}
impl IndexWriter {
    pub fn directories_to_exclude(&self) -> Vec<PathBuf> {
        let path = self.directory.path().to_path_buf();
        #[cfg(target_os = "macos")]
        {
            // APFS Data can expose the same directory through a second path.
            let mut paths = vec![path.clone()];
            if let Ok(relative) = path.strip_prefix("/") {
                paths.push(PathBuf::from("/System/Volumes/Data").join(relative));
            }
            paths
        }
        #[cfg(not(target_os = "macos"))]
        { vec![path] }
    }
    #[cfg(test)]
    pub fn new() -> Result<Self, String> {
        let directory = tempfile::Builder::new().prefix("roomit-results-").tempdir().map_err(|e| e.to_string())?;
        Self::in_directory(directory)
    }
    pub fn new_in(parent: &std::path::Path) -> Result<Self, String> {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let directory = tempfile::Builder::new().prefix("scan-").tempdir_in(parent).map_err(|e| e.to_string())?;
        Self::in_directory(directory)
    }
    fn in_directory(directory: TempDir) -> Result<Self, String> {
        let connection = Connection::open(directory.path().join("results.sqlite")).map_err(|e| e.to_string())?;
        connection.execute_batch("PRAGMA journal_mode=DELETE; PRAGMA synchronous=NORMAL;
            PRAGMA cache_size=-4096; PRAGMA temp_store=FILE; PRAGMA mmap_size=0;
            CREATE TABLE entries(kind INTEGER NOT NULL, sort_key TEXT NOT NULL, path TEXT NOT NULL,
                search_key TEXT NOT NULL, complete INTEGER NOT NULL, parent_key TEXT NOT NULL, allocated INTEGER,
                PRIMARY KEY(kind,sort_key,path)) WITHOUT ROWID;
            CREATE INDEX map_children ON entries(parent_key,sort_key,path);
            CREATE TABLE folder_keys(key TEXT PRIMARY KEY, search_key TEXT NOT NULL) WITHOUT ROWID;
            CREATE TABLE session_ids(path TEXT PRIMARY KEY, identity TEXT NOT NULL) WITHOUT ROWID;
            CREATE TABLE model_files(bytes INTEGER NOT NULL, identity TEXT NOT NULL, modified TEXT NOT NULL, path TEXT NOT NULL, PRIMARY KEY(bytes,identity)) WITHOUT ROWID;
            BEGIN IMMEDIATE;").map_err(|e| e.to_string())?;
        Ok(Self { connection, directory, rows_in_batch: 0, track_sessions: false, category_roots: crate::storage::category_roots(), breakdown: Default::default(), skipped_models:0 })
    }
    pub fn finish(self, id: String) -> Result<IndexSnapshot, String> {
        self.connection.execute_batch("COMMIT;").map_err(|e| e.to_string())?;
        // Close before allowing the temporary directory to be deleted on Windows.
        let Self { connection, directory, .. } = self;
        drop(connection);
        Ok(IndexSnapshot { id, slot:"folder", database: directory.path().join("results.sqlite"), directory: Some(directory), persistent_root: None, retired: AtomicBool::new(false) })
    }
}
impl SizeSink for IndexWriter {
    fn record(&mut self, entry: &SizedEntry) -> io::Result<()> {
        let session = crate::storage::record(&mut self.breakdown, &self.category_roots, entry);
        let result = (|| -> rusqlite::Result<()> {
            // Capture identity next to the size observation. A running agent may
            // append to this file before the remainder of the walk completes.
            if self.track_sessions && session {
                if let Ok(identity) = crate::models::file_identity(std::path::Path::new(&entry.path), entry.logical_bytes) {
                    self.connection.prepare_cached("INSERT OR REPLACE INTO session_ids VALUES(?1,?2)")?
                        .execute(params![entry.path,identity])?;
                }
            }
            let kind = if entry.kind == EntryKind::File { 0 } else { 1 };
            if !crate::models::record(&self.connection,entry)? {self.skipped_models+=1;}
            self.connection.prepare_cached(INSERT)?.execute(params![kind, size_key(entry.logical_bytes),
                entry.path, search_key(&entry.path), entry.size_complete,
                map_key(&std::path::Path::new(&entry.path).parent().unwrap_or(std::path::Path::new("")).to_string_lossy()),
                entry.allocated_bytes.map(|n| n as i64)])?;
            if kind==1 {
                self.connection.prepare_cached("INSERT OR REPLACE INTO folder_keys VALUES(?1,?2)")?
                    .execute(params![map_key(&entry.path), search_key(&entry.path)])?;
            }
            self.rows_in_batch += 1;
            if self.rows_in_batch >= 1000 {
                self.connection.execute_batch("COMMIT; BEGIN IMMEDIATE;")?;
                self.rows_in_batch = 0;
            }
            Ok(())
        })();
        result.map_err(|error| io::Error::other(format!("Could not write to the temporary result directory: {error}")))
    }
}

pub(crate) struct IndexSnapshot {
    pub(super) slot: &'static str,
    pub id: String,
    pub(super) database: PathBuf,
    pub(super) directory: Option<TempDir>,
    pub(super) persistent_root: Option<PathBuf>,
    pub(super) retired: AtomicBool,
}
impl Drop for IndexSnapshot {
    fn drop(&mut self) {
        if self.retired.load(Ordering::Relaxed) {
            if let Some(root) = &self.persistent_root { crate::saved_scan::cleanup_generation(&self.database, root); }
        }
    }
}
#[derive(Clone, Default)]
pub(crate) struct ResultIndexes(Arc<Mutex<HashMap<&'static str,Arc<IndexSnapshot>>>>);
impl ResultIndexes {
    #[cfg(test)]
    pub fn clear(&self) -> Result<(), String> {
        let old = self.0.lock().map_err(|_| "Could not lock result directory.")?.drain().collect::<Vec<_>>();
        drop(old); Ok(())
    }
    pub fn publish(&self, snapshot: IndexSnapshot) -> Result<(), String> {
        let database = snapshot.database.clone();
        let persistent = snapshot.persistent_root.is_some();
        let old = self.0.lock().map_err(|_| "Could not lock result directory.")?.insert(snapshot.slot,Arc::new(snapshot));
        if let Some(old) = &old {
            if persistent && old.database != database { old.retired.store(true, Ordering::Relaxed); }
        }
        drop(old); Ok(())
    }
    pub fn get(&self, id: &str) -> Result<Arc<IndexSnapshot>, String> {
        self.0.lock().map_err(|_| "Could not lock result directory.")?.values()
            .find(|snapshot| snapshot.id == id).cloned()
            .ok_or_else(|| "These scan results are no longer open. Please rescan.".into())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Cursor { pub sort_key: String, pub path: String }
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PageRequest {
    pub index_id: String,
    pub request_id: String,
    pub kind: String,
    pub minimum_bytes: String,
    pub parent: Option<String>,
    pub query: String,
    pub cursor: Option<Cursor>,
    pub direction: String,
    pub include_total: bool,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SizePage {
    pub entries: Vec<SizedEntry>,
    pub folder_bytes: Option<String>,
    pub folder_complete: bool,
    pub total: Option<String>,
    pub first: Option<Cursor>,
    pub last: Option<Cursor>,
    pub has_previous: bool,
    pub has_next: bool,
}

// The new column is optional for old read-only indexes. Preserve all 64 bits
// in SQLite's signed integer slot. Sorting and thresholds still use sort_key.
fn allocation_column(db: &Connection) -> rusqlite::Result<&'static str> {
    let present: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('entries') WHERE name='allocated')",
        [], |row| row.get(0),
    )?;
    Ok(if present { "allocated" } else { "NULL" })
}

fn allocation(row: &rusqlite::Row<'_>, column: usize) -> rusqlite::Result<Option<u64>> {
    Ok(row.get::<_, Option<i64>>(column)?.map(|n| n as u64))
}

// Saved scans from before hierarchical browsing lack the lookup table.
// Build it only in SQLite temporary storage, leaving the saved scan untouched.
fn ensure_folder_keys(db:&Connection) -> rusqlite::Result<()> {
    if db.table_exists(Some("main"),"folder_keys")? { return Ok(()); }
    db.execute_batch("CREATE TEMP TABLE folder_keys(key TEXT PRIMARY KEY, search_key TEXT NOT NULL) WITHOUT ROWID")?;
    let mut all=db.prepare("SELECT path,search_key FROM entries WHERE kind=1")?;
    let mut rows=all.query([])?;
    let mut insert=db.prepare("INSERT OR IGNORE INTO folder_keys VALUES(?1,?2)")?;
    while let Some(row)=rows.next()? {
        insert.execute(params![map_key(&row.get::<_,String>(0)?),row.get::<_,String>(1)?])?;
    }
    Ok(())
}

impl IndexSnapshot {
    /// Recheck only notified paths. File size matches use the index primary key;
    /// missing paths use the indexed parent to check for a recorded removal.
    pub fn storage_difference(&self, paths: std::collections::BTreeMap<PathBuf, bool>, roots: &[PathBuf]) -> Result<Option<String>, String> {
        let db = Connection::open_with_flags(&self.database, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|e| e.to_string())?;
        for (path, structural) in paths {
            let name = roomit_core::display_path(&path);
            let parent = std::path::Path::new(&name).parent().map(|p| map_key(&p.to_string_lossy())).unwrap_or_default();
            let matches = match std::fs::symlink_metadata(&path) {
                Ok(meta) if meta.is_file() => db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM entries WHERE kind=0 AND sort_key=?1 AND path=?2)",
                    params![size_key(meta.len()),name], |r| r.get::<_,bool>(0)),
                Ok(meta) if meta.is_dir() && !structural => {
                    if roots.contains(&path) { continue; }
                    db.query_row("SELECT EXISTS(SELECT 1 FROM entries WHERE parent_key=?1 AND path=?2 AND kind=1)",
                        params![parent,name], |r| r.get(0))
                }
                Err(e) if e.kind()==io::ErrorKind::NotFound && !roots.contains(&path) => db.query_row(
                    "SELECT NOT EXISTS(SELECT 1 FROM entries WHERE parent_key=?1 AND path=?2)",
                    params![parent,name], |r| r.get(0)),
                Err(e) if e.kind()!=io::ErrorKind::NotFound => return Err(format!("Could not check {name}: {e}")),
                _ => return Ok(Some(name)),
            }.map_err(|e|e.to_string())?;
            if !matches {return Ok(Some(name));}
        }
        Ok(None)
    }
    pub fn map_children(&self, path: &str) -> Result<Vec<SizedEntry>, String> {
        if path.len() > 131_072 { return Err("Invalid folder path.".into()); }
        let connection = Connection::open_with_flags(&self.database, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(|e| e.to_string())?;
        let disk = allocation_column(&connection).map_err(|e| e.to_string())?;
        let mut statement = connection.prepare(&format!("SELECT kind,sort_key,path,complete,{disk} FROM entries WHERE parent_key=?1 ORDER BY sort_key,path LIMIT 80"))
            .map_err(|_| "This older scan has no subfolder map. Rescan to enable it.".to_string())?;
        let entries = statement.query_map([map_key(path)], |row| {
            let key: String = row.get(1)?;
            Ok(SizedEntry { allocated_bytes: allocation(row, 4)?, kind: if row.get::<_,i64>(0)? == 0 { EntryKind::File } else { EntryKind::Directory }, logical_bytes: u64::MAX - key.parse::<u64>().map_err(|_| rusqlite::Error::InvalidQuery)?, path: row.get(2)?, size_complete: row.get(3)? })
        }).map_err(|e| e.to_string())?.collect::<rusqlite::Result<_>>().map_err(|e| e.to_string())?;
        Ok(entries)
    }
    pub fn query(&self, request: &PageRequest, cancel: Arc<AtomicBool>) -> Result<SizePage, String> {
        if cancel.load(Ordering::Relaxed) { return Err("Result loading cancelled.".into()); }
        let kind = kind_number(&request.kind)?;
        let minimum = request.minimum_bytes.parse::<u64>().map_err(|_| "Invalid size filter.")?;
        if request.query.len() > 4096 { return Err("Search text is too long.".into()); }
        let previous = match request.direction.as_str() { "next" => false, "previous" => true, _ => return Err("Invalid page direction.".into()) };
        if let Some(cursor) = &request.cursor {
            if cursor.sort_key.len() != 20 || cursor.sort_key.parse::<u64>().is_err() || cursor.path.len() > 131_072 {
                return Err("Invalid result page.".into());
            }
        }
        let connection = Connection::open_with_flags(&self.database, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
            .map_err(|e| e.to_string())?;
        connection.execute_batch("PRAGMA cache_size=-4096; PRAGMA temp_store=FILE; PRAGMA mmap_size=0;").map_err(|e| e.to_string())?;
        let interrupted = cancel.clone();
        connection.progress_handler(1000, Some(move || interrupted.load(Ordering::Relaxed)));
        let result = (|| -> rusqlite::Result<SizePage> {
            let threshold = size_key(minimum);
            let needle = search_key(request.query.trim());
            let parent = request.parent.as_deref().map(map_key);
            // A folder contains its descendants' sizes and their paths include its
            // entire path. Only return the outermost match before paginating.
            let scope = match (kind,parent.is_some()) {
                (_,true) => "parent_key=?4",
                (1,false) => {
                    ensure_folder_keys(&connection)?;
                    "?4 IS NULL AND NOT EXISTS(SELECT 1 FROM folder_keys f WHERE f.key=entries.parent_key AND instr(f.search_key,?3)>0)"
                }
                _ => "?4 IS NULL",
            };
            let filter=format!("{FILTER} AND {scope}");
            let mut folder_bytes=None;
            let mut folder_complete=true;
            let total = if !request.include_total { None } else if kind==1 {
                let mut stmt=connection.prepare(&format!("SELECT sort_key,complete FROM entries WHERE {filter}"))?;
                let mut rows=stmt.query(params![kind,threshold,needle,parent])?;
                let (mut count,mut bytes)=(0u64,0u128);
                while let Some(row)=rows.next()? {
                    let key=row.get::<_,String>(0)?.parse::<u64>().map_err(|_|rusqlite::Error::InvalidQuery)?;
                    count+=1;
                    bytes+=u128::from(u64::MAX-key);
                    folder_complete &= row.get::<_,bool>(1)?;
                }
                folder_bytes=Some(bytes.to_string());
                Some(count.to_string())
            } else {
                Some(connection.query_row(&format!("SELECT count(*) FROM entries WHERE {filter}"),
                    params![kind,threshold,needle,parent], |row| row.get::<_, i64>(0))?.to_string())
            };
            let boundary = if request.cursor.is_some() { if previous { " AND (sort_key,path)<(?5,?6)" } else { " AND (sort_key,path)>(?5,?6)" } } else { "" };
            let order = if previous { "sort_key DESC,path DESC" } else { "sort_key,path" };
            let disk = allocation_column(&connection)?;
            let sql = format!("SELECT sort_key,path,complete,{disk} FROM entries WHERE {filter}{boundary} ORDER BY {order} LIMIT {PAGE_SIZE}");
            let mut statement = connection.prepare(&sql)?;
            let map_row = |row: &rusqlite::Row<'_>| -> rusqlite::Result<(Cursor, bool, Option<u64>)> {
                Ok((Cursor { sort_key: row.get(0)?, path: row.get(1)? }, row.get(2)?, allocation(row, 3)?))
            };
            let mut values: Vec<(Cursor, bool, Option<u64>)> = if let Some(cursor) = &request.cursor {
                statement.query_map(params![kind, threshold, needle, parent, cursor.sort_key, cursor.path], map_row)?.collect::<rusqlite::Result<_>>()?
            } else { statement.query_map(params![kind, threshold, needle, parent], map_row)?.collect::<rusqlite::Result<_>>()? };
            if previous { values.reverse(); }
            let first = values.first().map(|(cursor, ..)| cursor.clone());
            let last = values.last().map(|(cursor, ..)| cursor.clone());
            let exists = |cursor: &Cursor, operator: &str| -> rusqlite::Result<bool> {
                connection.query_row(&format!("SELECT EXISTS(SELECT 1 FROM entries WHERE {filter} AND (sort_key,path){operator}(?5,?6) LIMIT 1)"),
                    params![kind, threshold, needle, parent, cursor.sort_key, cursor.path], |row| row.get(0))
            };
            let has_previous = first.as_ref().map(|cursor| exists(cursor, "<")).transpose()?.unwrap_or(false);
            let has_next = last.as_ref().map(|cursor| exists(cursor, ">")).transpose()?.unwrap_or(false);
            let entries = values.into_iter().map(|(cursor, complete, allocated_bytes)| {
                let key = cursor.sort_key.parse::<u64>().map_err(|e| rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e)))?;
                Ok(SizedEntry { allocated_bytes, logical_bytes: u64::MAX - key,
                    path: cursor.path, kind: if kind == 0 { EntryKind::File } else { EntryKind::Directory }, size_complete: complete })
            }).collect::<rusqlite::Result<_>>()?;
            Ok(SizePage { entries, folder_bytes, folder_complete, total, first, last, has_previous, has_next })
        })();
        result.map_err(|error| if cancel.load(Ordering::Relaxed) { "Result loading cancelled.".into() } else { format!("Could not read results: {error}") })
    }
}

#[derive(Clone, Default)]
pub(crate) struct QueryRegistry(Arc<Mutex<HashMap<i64, QueryJob>>>);
struct QueryJob { id: String, cancel: Arc<AtomicBool> }
pub(crate) struct QueryLease { registry: QueryRegistry, kind: i64, id: String, pub cancel: Arc<AtomicBool> }
impl QueryRegistry {
    pub fn begin(&self, request: &PageRequest) -> Result<QueryLease, String> {
        let kind = kind_number(&request.kind)?;
        if request.request_id.is_empty() || request.request_id.len() > 128 { return Err("Invalid query ID.".into()); }
        let mut jobs = self.0.lock().map_err(|_| "Could not read result loading state.")?;
        if let Some(old) = jobs.remove(&kind) { old.cancel.store(true, Ordering::Relaxed); }
        let cancel = Arc::new(AtomicBool::new(false));
        jobs.insert(kind, QueryJob { id: request.request_id.clone(), cancel: cancel.clone() });
        Ok(QueryLease { registry: self.clone(), kind, id: request.request_id.clone(), cancel })
    }
    pub fn cancel(&self, id: &str) -> Result<bool, String> {
        let jobs = self.0.lock().map_err(|_| "Could not read result loading state.")?;
        for job in jobs.values().filter(|job| job.id == id) { job.cancel.store(true, Ordering::Relaxed); return Ok(true); }
        Ok(false)
    }
    pub fn cancel_all(&self) -> Result<(), String> {
        for job in self.0.lock().map_err(|_| "Could not read result loading state.")?.values() { job.cancel.store(true, Ordering::Relaxed); }
        Ok(())
    }
}
impl Drop for QueryLease {
    fn drop(&mut self) {
        if let Ok(mut jobs) = self.registry.0.lock() {
            if jobs.get(&self.kind).is_some_and(|job| job.id == self.id) { jobs.remove(&self.kind); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::HashSet, time::Instant};
    fn request(kind: &str, minimum: u64) -> PageRequest {
        PageRequest { index_id: "test".into(), request_id: "query".into(), kind: kind.into(),
            minimum_bytes: minimum.to_string(), parent: None, query: String::new(), cursor: None,
            direction: "next".into(), include_total: true }
    }
    fn entry(path: String, bytes: u64, kind: EntryKind) -> SizedEntry {
        SizedEntry { path, allocated_bytes: None, logical_bytes: bytes, kind, size_complete: true }
    }
    fn page(index: &IndexSnapshot, request: &PageRequest) -> SizePage {
        index.query(request, Arc::new(AtomicBool::new(false))).unwrap()
    }

    #[test]
    fn allocation_survives_paging_and_read_only_legacy_indexes() {
        let mut writer = IndexWriter::new().unwrap();
        let mut item = entry("/sample/file".into(), u64::MAX, EntryKind::File);
        item.allocated_bytes = Some(u64::MAX - 4);
        writer.record(&item).unwrap();
        let index = writer.finish("new".into()).unwrap();
        assert_eq!(page(&index, &request("file", 0)).entries, [item.clone()]);
        assert_eq!(index.map_children("/sample").unwrap(), [item]);
        // Simulate a pre-0.5.5 database, without changing the read path.
        Connection::open(&index.database).unwrap()
            .execute_batch("ALTER TABLE entries DROP COLUMN allocated").unwrap();
        assert_eq!(page(&index, &request("file", 0)).entries[0].allocated_bytes, None);
        assert_eq!(index.map_children("/sample").unwrap()[0].allocated_bytes, None);
    }

    #[test]
    fn map_reads_only_direct_children_in_exact_size_order_with_a_bounded_index_query() {
        let fixture = tempfile::tempdir().unwrap(); let root = fixture.path().join(".ollama");
        let mut writer = IndexWriter::new().unwrap();
        for n in 0..90 { writer.record(&entry(root.join(format!("model-{n}.bin")).to_string_lossy().into_owned(), n, EntryKind::File)).unwrap(); }
        writer.record(&entry(root.join("models/nested.bin").to_string_lossy().into_owned(), u64::MAX, EntryKind::File)).unwrap();
        writer.record(&entry(root.with_file_name(".ollama-other").join("sibling").to_string_lossy().into_owned(), u64::MAX, EntryKind::File)).unwrap();
        let index = writer.finish("map".into()).unwrap(); let children = index.map_children(&root.to_string_lossy()).unwrap();
        assert_eq!(children.len(), 80); assert_eq!(children[0].logical_bytes, 89); assert_eq!(children.last().unwrap().logical_bytes, 10);
        let db = Connection::open(&index.database).unwrap();
        let plan: String = db.query_row("EXPLAIN QUERY PLAN SELECT kind,sort_key,path,complete FROM entries WHERE parent_key=?1 ORDER BY sort_key,path LIMIT 80", [""], |row| row.get(3)).unwrap();
        assert!(plan.contains("map_children"));
        assert_eq!(index.map_children(&root.join("models").to_string_lossy()).unwrap()[0].logical_bytes, u64::MAX);
    }
    #[test]
    fn old_saved_index_without_parent_metadata_requests_rescan_without_writing_it() {
        let index = IndexWriter::new().unwrap().finish("old".into()).unwrap();
        let db = Connection::open(&index.database).unwrap();
        db.execute_batch("DROP INDEX map_children; ALTER TABLE entries DROP COLUMN parent_key;").unwrap(); drop(db);
        let before = std::fs::read(&index.database).unwrap();
        assert!(index.map_children("/models").unwrap_err().contains("Rescan"));
        assert_eq!(std::fs::read(&index.database).unwrap(),before);
    }
    #[test]
    fn nested_folders_have_one_total_and_independent_child_pages() {
        let mut writer=IndexWriter::new().unwrap();
        let root=std::path::PathBuf::from("/projects").join("outfit-simulator");
        let child=root.join("Veyra");
        for p in [&root,&child] {
            writer.record(&entry(p.to_string_lossy().into_owned(),22_317_668_434,EntryKind::Directory)).unwrap();
        }
        for n in 0..53 {
            writer.record(&entry(child.join(format!("sub-{n}")).to_string_lossy().into_owned(),1,EntryKind::Directory)).unwrap();
        }
        let index=writer.finish("test".into()).unwrap();
        for legacy in [false,true] {
            if legacy {Connection::open(&index.database).unwrap().execute_batch("DROP TABLE folder_keys").unwrap();}
            let mut req=request("directory",0);
            let top=page(&index,&req);
            assert_eq!(top.total.as_deref(),Some("1"));
            assert_eq!(top.folder_bytes.as_deref(),Some("22317668434"));
            assert_eq!(top.entries[0].path,root.to_string_lossy());
            req.query="Veyra".into();
            assert_eq!(page(&index,&req).entries[0].path,child.to_string_lossy());
            req.query.clear();
            req.parent=Some(root.to_string_lossy().into_owned());
            assert_eq!(page(&index,&req).total.as_deref(),Some("1"));
            req.parent=Some(child.to_string_lossy().into_owned());
            let first=page(&index,&req);
            assert_eq!(first.total.as_deref(),Some("53"));
            req.cursor=first.last;
            assert_eq!(page(&index,&req).entries.len(),3);
        }
    }

    #[test]
    fn every_match_beyond_ten_thousand_is_reachable_for_both_kinds_with_stable_ties() {
        let mut writer = IndexWriter::new().unwrap();
        for number in 0..10_073 {
            for kind in [EntryKind::File, EntryKind::Directory] {
                writer.record(&entry(format!("/Türkçe/item-{number:05}"), 5_000_000_000 + number % 7, kind)).unwrap();
            }
        }
        let index = writer.finish("test".into()).unwrap();
        for kind in ["file", "directory"] {
            let mut request = request(kind, 5_000_000_000);
            let first = page(&index, &request);
            assert_eq!(first.total.as_deref(), Some("10073"));
            assert_eq!(first.entries.len(), PAGE_SIZE);
            assert!(!first.has_previous && first.has_next);
            let first_paths: Vec<_> = first.entries.iter().map(|e| e.path.clone()).collect();
            request.cursor = first.last.clone(); request.include_total = false;
            let second = page(&index, &request);
            request.cursor = second.first; request.direction = "previous".into();
            let backwards = page(&index, &request);
            assert_eq!(backwards.entries.iter().map(|e| e.path.clone()).collect::<Vec<_>>(), first_paths);
            let mut seen = HashSet::new();
            request.cursor = None; request.direction = "next".into();
            loop {
                let response = page(&index, &request);
                assert!(response.entries.len() <= PAGE_SIZE);
                for entry in &response.entries { assert!(seen.insert(entry.path.clone()), "duplicate cursor row"); }
                if !response.has_next { break; }
                request.cursor = response.last;
            }
            assert_eq!(seen.len(), 10_073);
            request.cursor = None; request.minimum_bytes = "5000000007".into(); request.include_total = true;
            assert_eq!(page(&index, &request).total.as_deref(), Some("0"));
            request.minimum_bytes = "0".into(); request.query = "item-10072".into();
            assert_eq!(page(&index, &request).entries.len(), 1);
        }
    }

    #[test]
    fn exact_u64_sizes_literal_search_partial_flags_and_cursor_validation() {
        let mut writer = IndexWriter::new().unwrap();
        writer.record(&entry("/below".into(), 4_999_999_999, EntryKind::File)).unwrap();
        writer.record(&entry("/equal".into(), 5_000_000_000, EntryKind::File)).unwrap();
        writer.record(&entry("/max".into(), u64::MAX, EntryKind::File)).unwrap();
        writer.record(&SizedEntry { size_complete: false, ..entry("/İstanbul/Işık/%_'quote".into(), 5_000_000_000, EntryKind::Directory) }).unwrap();
        let index = writer.finish("test".into()).unwrap();
        let result = page(&index, &request("file", 5_000_000_000));
        assert_eq!(result.total.as_deref(), Some("2"));
        assert_eq!(result.entries[0].logical_bytes, u64::MAX);
        assert_eq!(page(&index, &request("file", u64::MAX)).entries.len(), 1);
        let mut req = request("directory", 5_000_000_000); req.query = "istanbul/ışık/%_'".into();
        assert!(!page(&index, &req).entries[0].size_complete);
        req.minimum_bytes = "-1".into();
        assert!(index.query(&req, Arc::new(AtomicBool::new(false))).is_err());
        req.minimum_bytes = "0".into(); req.cursor = Some(Cursor { sort_key: "not-a-key".into(), path: String::new() });
        assert!(index.query(&req, Arc::new(AtomicBool::new(false))).is_err());
    }

    #[test]
    fn canceled_query_generations_do_not_cancel_the_next_job_or_the_other_kind() {
        let registry = QueryRegistry::default();
        let old = registry.begin(&request("file", 0)).unwrap();
        let mut req = request("file", 0); req.request_id = "new".into();
        let new = registry.begin(&req).unwrap();
        let directory = registry.begin(&request("directory", 0)).unwrap();
        assert!(old.cancel.load(Ordering::Relaxed));
        assert!(!new.cancel.load(Ordering::Relaxed));
        drop(old);
        assert!(registry.cancel("new").unwrap());
        assert!(new.cancel.load(Ordering::Relaxed));
        assert!(!directory.cancel.load(Ordering::Relaxed));
        registry.cancel_all().unwrap(); assert!(directory.cancel.load(Ordering::Relaxed));
        let index = IndexWriter::new().unwrap().finish("test".into()).unwrap();
        assert!(index.query(&request("file", 0), Arc::new(AtomicBool::new(true))).unwrap_err().contains("cancelled"));
    }

    #[test]
    fn replacing_an_index_keeps_inflight_readers_alive_and_removes_only_owned_temp_data() {
        let indexes = ResultIndexes::default();
        indexes.publish(IndexWriter::new().unwrap().finish("old".into()).unwrap()).unwrap();
        let reader = indexes.get("old").unwrap(); let path = reader.database.clone();
        indexes.publish(IndexWriter::new().unwrap().finish("new".into()).unwrap()).unwrap();
        assert!(indexes.get("old").is_err()); assert!(path.exists());
        assert_eq!(page(&reader, &request("file", 0)).total.as_deref(), Some("0"));
        drop(reader); assert!(!path.exists());
        let current = indexes.get("new").unwrap().database.clone();
        indexes.clear().unwrap(); assert!(!current.exists());
    }

    #[test]
    #[ignore = "Manual scan benchmark with disposable files and the desktop SQLite index"]
    fn profile_storage_scan() {
        use crate::locations::{AiSink, Plan};
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let folders: u64 = std::env::var("ROOMIT_PROFILE_FOLDERS").ok()
            .and_then(|v| v.parse().ok()).unwrap_or(100);
        assert!((1..=10000).contains(&folders));
        for i in 0..folders {
            let dir = root.join(format!("folder-{i:05}"));
            std::fs::create_dir(&dir).unwrap();
            for j in 0..100 {
                std::fs::write(dir.join(format!("{j}.dat")), [42u8; 1024]).unwrap();
            }
        }
        for trial in 1..=3 {
            let mut writer = IndexWriter::new().unwrap();
            let start = Instant::now();
            let report = roomit_core::scan_workspace_with_sink(
                root, roomit_core::ScanOptions::computer(None), &AtomicBool::new(false), |_| {},
                &mut AiSink::new(&Plan::default(), &mut writer),
            ).unwrap();
            let walk = start.elapsed();
            let index = writer.finish("bench".into()).unwrap();
            let commit = start.elapsed() - walk;
            let first_page = page(&index, &request("file", 0));
            let query = start.elapsed() - walk - commit;
            assert_eq!(report.stats.total_logical_bytes, folders * 100 * 1024);
            assert_eq!(report.stats.errors, 0);
            assert_eq!(first_page.total, Some((folders * 100).to_string()));
            assert_eq!(first_page.entries.len(), PAGE_SIZE);
            println!("trial={trial} entries={} walk+index={walk:?} commit={commit:?} first_page+count={query:?} catalog_bytes={}",
                report.stats.entries_seen, std::fs::metadata(index.database.as_path()).unwrap().len());
        }
    }

    #[test]
    fn large_catalog_keeps_pages_small_and_uses_the_ordered_primary_index() {
        let started = Instant::now(); let mut writer = IndexWriter::new().unwrap();
        for number in 0..100_001 {
            writer.record(&entry(format!("/models/model-{number:06}.bin"), 5_000_000_000 + number, EntryKind::File)).unwrap();
        }
        let index = writer.finish("test".into()).unwrap(); let indexed = started.elapsed();
        let query_start = Instant::now(); let result = page(&index, &request("file", 0)); let query_time = query_start.elapsed();
        assert_eq!(result.total.as_deref(), Some("100001")); assert_eq!(result.entries.len(), PAGE_SIZE);
        let connection = Connection::open(&index.database).unwrap();
        let plan: Vec<String> = connection.prepare("EXPLAIN QUERY PLAN SELECT sort_key,path,complete FROM entries WHERE kind=0 AND sort_key<='18446744073709551615' AND (sort_key,path)>('00000000000000000000','') ORDER BY sort_key,path LIMIT 50").unwrap()
            .query_map([], |row| row.get(3)).unwrap().collect::<rusqlite::Result<_>>().unwrap();
        assert!(!plan.iter().any(|line| line.to_lowercase().contains("temp b-tree")), "{plan:?}");
        println!("100001-row metadata catalog: write={indexed:?}, first 50 rows + exact count={query_time:?}, database={} bytes; 4 MiB connection cache", std::fs::metadata(&index.database).unwrap().len());
    }

    #[test]
    fn cancelled_walk_finishes_a_queryable_partial_index() {
        let fixture = tempfile::tempdir().unwrap();
        std::fs::create_dir(fixture.path().join("nested")).unwrap();
        for number in 0..20 { std::fs::write(fixture.path().join(format!("nested/{number:02}")), b"abc").unwrap(); }
        let cancel = AtomicBool::new(false); let mut writer = IndexWriter::new().unwrap(); let mut received = 0;
        let mut sink = |entry: &SizedEntry| {
            writer.record(entry)?;
            if entry.kind == EntryKind::File { received += 1; if received == 2 { cancel.store(true, Ordering::Relaxed); } }
            Ok(())
        };
        let report = roomit_core::scan_workspace_with_sink(fixture.path(), roomit_core::ScanOptions::default(), &cancel, |_| {}, &mut sink).unwrap();
        drop(sink);
        assert_eq!(report.status, roomit_core::ScanStatus::Cancelled);
        assert_eq!(report.stats.total_logical_bytes, 6);
        let index = writer.finish("partial".into()).unwrap();
        assert_eq!(page(&index, &request("file", 0)).total.as_deref(), Some("2"));
        let directories = page(&index, &request("directory", 0));
        assert!(!directories.entries[0].size_complete);
    }
}
