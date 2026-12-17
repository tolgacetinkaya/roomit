//! Keep one disk-backed reference per retained scan scope. Even the old preview's
//! JSON reference is migrated row by row rather than loaded into a Rust map.
use super::{Analysis, IndexSnapshot};
use rusqlite::{Connection, OptionalExtension, params};

pub(super) fn restore(db: &Connection, prior: Option<&IndexSnapshot>, job: Option<&Analysis>)
    -> rusqlite::Result<()> {
    db.execute_batch("
        CREATE TABLE session_scopes(slot INTEGER PRIMARY KEY, scope TEXT UNIQUE, at_ms INTEGER NOT NULL);
        CREATE TABLE session_bytes(slot INTEGER, identity TEXT, bytes TEXT NOT NULL, owner TEXT NOT NULL,
            PRIMARY KEY(slot,identity)) WITHOUT ROWID;")?;
    let Some(previous) = prior else { return Ok(()) };
    if let Some(job) = job { job.check()?; }
    // Cancelled walks still save a partial report. Copy retained references in
    // bulk inside SQLite so finalization avoids a Rust round trip per file.
    let mut uri = tauri::Url::from_file_path(dunce::simplified(&previous.database))
        .map_err(|_|rusqlite::Error::InvalidPath(previous.database.clone()))?;
    uri.set_query(Some("mode=ro"));
    db.execute("ATTACH DATABASE ?1 AS prior", [uri.as_str()])?;
    if db.table_exists(Some("prior"),"session_scopes")? {
        db.execute_batch("
            INSERT INTO session_scopes SELECT slot,scope,at_ms FROM prior.session_scopes
                WHERE scope IN (SELECT scope FROM main.baseline UNION ALL SELECT 'multi:'||scope FROM main.baseline);
            INSERT INTO session_bytes SELECT slot,identity,bytes,owner FROM prior.session_bytes
                WHERE slot IN (SELECT slot FROM main.session_scopes);")?;
    } else if db.table_exists(Some("prior"),"session_reference")? {
        db.execute_batch("
            INSERT INTO session_scopes(scope,at_ms) SELECT scope,at_ms FROM prior.session_reference
                WHERE scope IN (SELECT scope FROM main.baseline);
            INSERT INTO session_bytes SELECT s.slot,item.key,item.value -> 0,item.value -> 1
                FROM prior.session_reference r JOIN main.session_scopes s USING(scope),
                    json_each(r.data) item;")?;
    }
    Ok(())
}

pub(super) fn previous(db: &Connection, scope: &str) -> rusqlite::Result<Option<(i64,u64)>> {
    db.query_row("SELECT slot,at_ms FROM session_scopes WHERE scope=?1",
        [scope],|r|Ok((r.get(0)?,r.get(1)?))).optional()
}

pub(super) fn replace(db: &Connection, scope: &str, time: u64) -> rusqlite::Result<()> {
    let slot: i64 = db.query_row("INSERT INTO session_scopes(scope,at_ms) VALUES(?1,?2)
        ON CONFLICT(scope) DO UPDATE SET at_ms=excluded.at_ms RETURNING slot",
        params![scope,time],|r|r.get(0))?;
    db.execute("DELETE FROM session_bytes WHERE slot=?1",[slot])?;
    db.execute("INSERT INTO session_bytes SELECT ?1,identity,bytes,owner FROM measured",[slot])?;
    Ok(())
}
