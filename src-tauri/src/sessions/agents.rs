//! Per-thread measurements stay in the scan index. Only linked ancestors of
//! measured files are materialized, never unrelated records from an AI database.
use crate::size_index::ResultIndexes;
use rusqlite::{Connection, OpenFlags, params};
use serde::Serialize;

pub(super) fn connect(
    db: &Connection,
    tree: usize,
    (owner, source, root): &(String, Option<String>, String),
    thread: &str,
) -> rusqlite::Result<String> {
    let source = source.as_deref().ok_or(rusqlite::Error::InvalidQuery)?;
    let parent = |id: &str| -> rusqlite::Result<String> {
        if id == root {
            Ok(String::new())
        } else if owner.starts_with("claude-code|") {
            // The transcript lives directly in <session>/subagents.
            Ok(root.clone())
        } else {
            db.prepare_cached("SELECT parent FROM edges WHERE source=?1 AND child=?2")?
                .query_row(params![source,id], |r| r.get(0))
        }
    };
    let direct = parent(thread)?;
    let mut next = direct.clone();
    // The ancestor walk already validated this chain. A missing or out-of-project
    // ancestor carries no bytes. A later measurement can replace the placeholder.
    let mut insert = db.prepare_cached(
        "INSERT OR IGNORE INTO agent_nodes VALUES(?1,?2,?3,NULL,NULL,0,NULL)",
    )?;
    while !next.is_empty() {
        let above = parent(&next)?;
        if insert.execute(params![tree,next,above])? == 0 {
            break;
        }
        next = above;
    }
    Ok(direct)
}

pub(super) fn save(db: &Connection) -> rusqlite::Result<()> {
    // Rank once at scan time for bounded, indexed paging even on the final page.
    db.execute_batch(
        "CREATE TABLE session_agents(
            tree INTEGER, parent TEXT, position INTEGER, thread TEXT NOT NULL,
            bytes TEXT, delta TEXT, files INTEGER NOT NULL, path TEXT, children INTEGER NOT NULL,
            PRIMARY KEY(tree,parent,position)
        ) WITHOUT ROWID;
        CREATE INDEX agent_children ON agent_nodes(tree,parent);
        INSERT INTO session_agents
        SELECT n.tree,n.parent,row_number() OVER (
            PARTITION BY n.tree,n.parent ORDER BY n.delta DESC,n.bytes DESC,n.thread
        )-1, n.thread,n.bytes,n.delta,n.files,n.path,
        (SELECT count(*) FROM agent_nodes c WHERE c.tree=n.tree AND c.parent=n.thread)
        FROM agent_nodes n;",
    )
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Agent {
    pub thread: String,
    pub bytes: Option<String>,
    pub delta: Option<String>,
    pub count: usize,
    pub largest_path: Option<String>,
    pub children: usize,
}

pub(super) fn page(
    db: &Connection,
    tree: usize,
    parent: Option<&str>,
    offset: usize,
) -> rusqlite::Result<Vec<Agent>> {
    if parent.is_some_and(|id| !super::family::valid(id)) {
        return Err(rusqlite::Error::InvalidQuery);
    }
    let mut query = db.prepare(
        "SELECT thread,bytes,delta,files,path,children FROM session_agents
        WHERE tree=?1 AND parent=?2 AND position>=?3 ORDER BY position LIMIT 10",
    )?;
    query.query_map(params![tree,parent.unwrap_or_default(),offset], |row| {
        let bytes = row.get::<_, Option<String>>(1)?
            .map(super::parse_bytes).transpose()?.map(|v| v.to_string());
        let delta = row.get::<_, Option<String>>(2)?
            .map(|key| key.parse::<i128>().map_err(|_| rusqlite::Error::InvalidQuery))
            .transpose()?.map(|v| (v-i128::from(u64::MAX)).to_string());
        Ok(Agent {
            thread: row.get(0)?,
            bytes,
            delta,
            count: row.get(3)?,
            largest_path: row.get(4)?,
            children: row.get(5)?,
        })
    })?.collect()
}

#[tauri::command]
pub(crate) async fn session_agents(
    index_id: String,
    tree_id: usize,
    parent: Option<String>,
    offset: usize,
    indexes: tauri::State<'_,ResultIndexes>,
) -> Result<Vec<Agent>, String> {
    let index = indexes.get(&index_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        Connection::open_with_flags(&index.database, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .and_then(|db| page(&db,tree_id,parent.as_deref(),offset))
            .map_err(|e| e.to_string())
    }).await.map_err(|e| e.to_string())?
}
