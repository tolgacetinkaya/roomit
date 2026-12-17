use super::{Analysis, Totals};
use crate::size_index::ResultIndexes;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde::{Deserialize, Serialize};

pub(super) fn valid(id: &str) -> bool {
    !id.is_empty() && id.len() <= 96 &&
        id.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

// Each database is a separate namespace. Unsupported schemas fall back to
// individual measured files, never a guessed relationship based on timestamps.
pub(super) fn links(db: &Connection, source: &Connection, job: &Analysis) -> rusqlite::Result<()> {
    let mut query = source.prepare("SELECT child_thread_id, parent_thread_id FROM thread_spawn_edges")?;
    let mut rows = query.query([])?;
    let mut add = db.prepare("INSERT INTO edges VALUES(?1,?2)")?;
    while let Some(row) = rows.next()? {
        job.check()?;
        let child: String = row.get(0)?;
        let parent: String = row.get(1)?;
        if !valid(&child) || !valid(&parent) { return Err(rusqlite::Error::InvalidQuery); }
        add.execute(params![child,parent])?;
    }
    Ok(())
}

pub(super) fn ancestor(db: &Connection, id: &str) -> rusqlite::Result<Option<String>> {
    let mut lookup = db.prepare_cached("SELECT parent FROM edges WHERE child=?1")?;
    let mut current = id.to_owned();
    // This guards malformed cycles and depth, independently of the number of files.
    for _ in 0..64 {
        match lookup.query_row([&current], |row| row.get(0)).optional()? {
            Some(parent) => current = parent,
            None => return Ok(Some(current)),
        }
    }
    Ok(None)
}

#[derive(Default)]
pub(super) struct Aggregate {
    pub key: (String, Option<String>, String),
    bytes: u64,
    delta: i128,
    comparable: bool,
    last_thread: Option<String>,
    parent_measured: bool,
    descendants: usize,
    count: usize,
    largest: Option<(u64,String)>,
}

impl Aggregate {
    // Rows arrive in member order, so a family with millions of children needs
    // just one previous thread ID for an exact distinct count.
    pub(super) fn add(&mut self, thread: Option<String>, path: String, bytes: u64, change: Option<i128>) {
        if self.key.1.is_some() && thread.is_some() && thread != self.last_thread {
            if thread.as_ref() == Some(&self.key.2) {
                self.parent_measured = true;
            } else {
                self.descendants += 1;
            }
            self.last_thread = thread;
        }
        self.bytes += bytes;
        self.comparable = (self.count == 0 || self.comparable) && change.is_some();
        self.delta += change.unwrap_or_default();
        self.count += 1;
        if self.largest.as_ref().is_none_or(|(n,_)| *n < bytes) {
            self.largest = Some((bytes,path));
        }
    }

    pub(super) fn finish(self, db: &Connection) -> rusqlite::Result<()> {
        let (owner, source, id) = self.key;
        let family = Family {
            thread: source.map(|_| id),
            parent_measured: self.parent_measured,
            descendants: self.descendants,
            count: self.count,
            bytes: self.bytes.to_string(),
            delta: self.comparable.then(|| self.delta.to_string()),
            largest_path: self.largest.map(|(_,p)| p).unwrap_or_default(),
        };
        // Fixed-width keys preserve unsigned file sizes and signed changes
        // outside SQLite's signed 64-bit integer range.
        let delta = self.comparable.then(|| format!("{:020}",self.delta + i128::from(u64::MAX)));
        db.prepare_cached("INSERT INTO ranked(owner,delta,bytes,data) VALUES(?1,?2,?3,?4)")?
            .execute(params![owner,delta,format!("{:020}",self.bytes),
                serde_json::to_string(&family).map_err(|_|rusqlite::Error::InvalidQuery)?])?;
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all="camelCase")]
pub(crate) struct Family {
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
