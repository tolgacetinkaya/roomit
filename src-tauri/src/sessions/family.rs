use super::{Analysis, Totals, agents};
use crate::size_index::ResultIndexes;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde::{Deserialize, Serialize};

pub(super) fn valid(id: &str) -> bool {
    !id.is_empty() && id.len() <= 96 &&
        id.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

// Each database is a separate namespace. Unsupported schemas fall back to
// individual measured files, never a guessed relationship based on timestamps.
pub(super) fn links(db: &Connection, source: &Connection, namespace: &str, job: &Analysis) -> rusqlite::Result<()> {
    let mut query = source.prepare("SELECT child_thread_id, parent_thread_id FROM thread_spawn_edges")?;
    let mut rows = query.query([])?;
    let mut add = db.prepare("INSERT INTO edges VALUES(?1,?2,?3)")?;
    while let Some(row) = rows.next()? {
        job.check()?;
        let child: String = row.get(0)?;
        let parent: String = row.get(1)?;
        if !valid(&child) || !valid(&parent) { return Err(rusqlite::Error::InvalidQuery); }
        add.execute(params![namespace,child,parent])?;
    }
    Ok(())
}

pub(super) fn ancestor(db: &Connection, namespace: &str, id: &str) -> rusqlite::Result<Option<String>> {
    let mut lookup = db.prepare_cached("SELECT parent FROM edges WHERE source=?1 AND child=?2")?;
    let mut current = id.to_owned();
    // This guards malformed cycles and depth, independently of the number of files.
    for _ in 0..64 {
        match lookup.query_row([namespace,&current], |row| row.get(0)).optional()? {
            Some(parent) => current = parent,
            None => return Ok(Some(current)),
        }
    }
    Ok(None)
}

#[derive(Default)]
struct Measurement {
    bytes: u64,
    delta: i128,
    comparable: bool,
    count: usize,
    largest: Option<(u64,String)>,
}

impl Measurement {
    fn add(&mut self, path: &str, bytes: u64, change: Option<i128>) {
        self.bytes += bytes;
        self.comparable = (self.count == 0 || self.comparable) && change.is_some();
        self.delta += change.unwrap_or_default();
        self.count += 1;
        if self.largest.as_ref().is_none_or(|(n,_)| *n < bytes) {
            self.largest = Some((bytes,path.to_owned()));
        }
    }

    // Fixed-width keys sort unsigned sizes and signed changes outside SQLite's i64 range.
    fn delta_key(&self) -> Option<String> {
        self.comparable.then(|| format!("{:020}",self.delta + i128::from(u64::MAX)))
    }
}

#[derive(Default)]
pub(super) struct Aggregate {
    pub key: (String, Option<String>, String),
    tree: usize,
    total: Measurement,
    member: Option<(String, Measurement)>,
    parent_measured: bool,
    descendants: usize,
}

impl Aggregate {
    pub(super) fn new(key: (String, Option<String>, String), tree: usize) -> Self {
        // The first file ordinal is unique within this snapshot, even across identical IDs.
        Self {key,tree,..Self::default()}
    }

    // Measured files arrive in thread order. Keep one member in memory for any fan-out.
    pub(super) fn add(&mut self, db: &Connection, thread: Option<String>, path: String,
        bytes: u64, change: Option<i128>) -> rusqlite::Result<()> {
        self.total.add(&path,bytes,change);
        if self.key.1.is_some() && let Some(id) = thread {
            if self.member.as_ref().is_none_or(|(last,_)| *last != id) {
                if id == self.key.2 {
                    self.parent_measured = true;
                } else {
                    self.descendants += 1;
                }
                self.flush(db)?;
            }
            self.member.get_or_insert_with(|| (id,Measurement::default())).1.add(&path,bytes,change);
        }
        Ok(())
    }

    fn flush(&mut self, db: &Connection) -> rusqlite::Result<()> {
        if self.descendants == 0 { return Ok(()) }
        if let Some((thread, member)) = self.member.take() {
            let parent = agents::connect(db,self.tree,&self.key,&thread)?;
            db.prepare_cached("INSERT OR REPLACE INTO agent_nodes VALUES(?1,?2,?3,?4,?5,?6,?7)")?
                .execute(params![self.tree,thread,parent,format!("{:020}",member.bytes),
                    member.delta_key(),member.count,member.largest.map(|(_,p)| p)])?;
        }
        Ok(())
    }

    pub(super) fn finish(mut self, db: &Connection) -> rusqlite::Result<()> {
        self.flush(db)?;
        let (owner, source, id) = self.key;
        let delta = self.total.delta_key();
        let family = Family {
            tree_id: (self.descendants>0).then_some(self.tree),
            thread: source.map(|_| id),
            parent_measured: self.parent_measured,
            descendants: self.descendants,
            count: self.total.count,
            bytes: self.total.bytes.to_string(),
            delta: self.total.comparable.then(|| self.total.delta.to_string()),
            largest_path: self.total.largest.map(|(_,p)| p).unwrap_or_default(),
        };
        db.prepare_cached("INSERT INTO ranked(owner,delta,bytes,data) VALUES(?1,?2,?3,?4)")?
            .execute(params![owner,delta,format!("{:020}",self.total.bytes),
                serde_json::to_string(&family).map_err(|_|rusqlite::Error::InvalidQuery)?])?;
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all="camelCase")]
pub(crate) struct Family {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree_id: Option<usize>,
    pub thread: Option<String>,
    pub parent_measured: bool,
    pub descendants: usize,
    pub count: usize,
    pub bytes: String,
    pub delta: Option<String>,
    pub largest_path: String,
}

pub(super) fn save(db: &Connection, groups: &[(String, Totals)]) -> rusqlite::Result<()> {
    db.execute_batch("CREATE TEMP TABLE ranks(owner TEXT PRIMARY KEY, project INTEGER) WITHOUT ROWID;
        CREATE TABLE session_families (
            project INTEGER NOT NULL, position INTEGER NOT NULL, data TEXT NOT NULL,
            PRIMARY KEY(project,position)) WITHOUT ROWID;")?;
    let mut insert = db.prepare("INSERT INTO ranks VALUES(?1,?2)")?;
    for (project, (owner,_)) in groups.iter().enumerate() {
        insert.execute(params![owner,project])?;
    }
    db.execute_batch("INSERT INTO session_families
        SELECT project, row_number() OVER (
            PARTITION BY project ORDER BY delta DESC,bytes DESC,ranked.rowid
        )-1, data FROM ranked JOIN ranks USING(owner)")?;
    Ok(())
}

pub(super) fn page(db: &Connection, project: usize, offset: usize) -> rusqlite::Result<Vec<Family>> {
    let mut query = db.prepare("SELECT data FROM session_families
        WHERE project=?1 AND position>=?2 ORDER BY position LIMIT 10")?;
    query.query_map(params![project, offset], |row| {
        serde_json::from_str(&row.get::<_,String>(0)?).map_err(|_| rusqlite::Error::InvalidQuery)
    })?.collect()
}

#[tauri::command]
pub(crate) async fn session_families(index_id: String, project: usize, offset: usize,
    indexes: tauri::State<'_,ResultIndexes>) -> Result<Vec<Family>,String> {
    let index = indexes.get(&index_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        Connection::open_with_flags(&index.database, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .and_then(|db| page(&db, project, offset)).map_err(|e| e.to_string())
    }).await.map_err(|e|e.to_string())?
}
