//! Temporary indexed tables belong to Roomit's scan connection. The Codex
//! database is always opened separately, read-only, and never joined by ATTACH.
use super::{Analysis, Insights, Owner, family, map_key, providers, workspaces};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use std::{path::Path, time::Duration};

pub(super) fn prepare(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("
        CREATE TEMP TABLE observed(
            key TEXT PRIMARY KEY, identity TEXT NOT NULL, bytes TEXT NOT NULL,
            path TEXT NOT NULL, owner TEXT, thread TEXT, family TEXT, bucket INTEGER DEFAULT 0, assigned INTEGER DEFAULT 0
        ) WITHOUT ROWID;
        CREATE TEMP TABLE projects(cwd TEXT PRIMARY KEY, owner TEXT) WITHOUT ROWID;
        CREATE TEMP TABLE db_sessions(source TEXT,thread TEXT,owner TEXT,path TEXT,updated INTEGER,
            PRIMARY KEY(source,thread)) WITHOUT ROWID;
        CREATE TEMP TABLE edges(source TEXT, child TEXT, parent TEXT NOT NULL,
            PRIMARY KEY(source,child)) WITHOUT ROWID;
        CREATE TEMP TABLE agent_nodes(
            tree INTEGER, thread TEXT, parent TEXT NOT NULL, bytes TEXT, delta TEXT,
            files INTEGER NOT NULL, path TEXT, PRIMARY KEY(tree,thread)
        ) WITHOUT ROWID;
        CREATE TEMP TABLE measured(
            identity TEXT PRIMARY KEY, bytes TEXT NOT NULL, path TEXT NOT NULL,
            owner TEXT NOT NULL, source TEXT, thread TEXT, family TEXT, aliases INTEGER NOT NULL
        ) WITHOUT ROWID;")
}

fn read_index(db: &Connection, root: &Path, tool: &str, job: &Analysis) -> rusqlite::Result<bool> {
    let root_key = map_key(&root.to_string_lossy());
    let mut add = db.prepare_cached("INSERT OR IGNORE INTO observed(key,identity,bytes,path) VALUES(?1,?2,?3,?4)")?;
    let folders:&[&str]=match tool {
        "claude-code"=>&["projects"], "gemini"=>&["tmp"], _=>&["sessions","archived_sessions"]
    };
    let mut full=true;
    for folder in folders {
        let directory = root.join(folder);
        if job.policy.contains(&directory) { continue; }
        let key = map_key(&directory.to_string_lossy());
        let complete = db.prepare_cached("SELECT path,complete FROM entries WHERE parent_key=?1 AND kind=1")?
            .query_map([&root_key], |row| Ok((row.get::<_,String>(0)?, row.get::<_,bool>(1)?)))?
            .find_map(|row| match row {
                Ok((path,full)) if map_key(&path)==key => Some(Ok(full)),
                Ok(_) => None,
                Err(e) => Some(Err(e)),
            }).transpose()?;
        match complete {
            Some(true) => {}
            None if std::fs::symlink_metadata(&directory).is_err_and(|e|e.kind()==std::io::ErrorKind::NotFound) => continue,
            _ => full=false,
        }
        let mut query = db.prepare_cached("SELECT path,sort_key,identity FROM entries
            LEFT JOIN session_ids USING(path) WHERE kind=0 AND
            (parent_key=?1 OR (parent_key>=?2 AND parent_key<?3))")?;
        let mut rows = query.query(params![key,format!("{key}/"),format!("{key}0")])?;
        while let Some(row) = rows.next()? {
            job.check()?;
            let path: String = row.get(0)?;
            let Ok(relative)=Path::new(&path).strip_prefix(root) else {continue};
            if !crate::storage::session_file(tool,relative) {continue}
            if job.policy.contains(Path::new(&path)) { full=false; continue; }
            let bytes = u64::MAX - super::parse_bytes(row.get(1)?)?;
            let Some(identity) = row.get::<_,Option<String>>(2)? else {full=false; continue};
            if add.execute(params![map_key(&path),identity,bytes.to_string(),path])? != 1 {
                full=false;
            }
        }
    }
    Ok(full)
}

pub(super) fn open_source(path: &Path, job: &Analysis) -> rusqlite::Result<Connection> {
    let policy = job.policy;
    if workspaces::local_path(path, policy).as_deref()!=Some(path) ||
        ["-wal","-shm","-journal"].iter().any(|suffix| {
            let mut sidecar=path.as_os_str().to_owned();
            sidecar.push(suffix);
            let sidecar=std::path::PathBuf::from(sidecar);
            policy.contains(&sidecar) || std::fs::symlink_metadata(&sidecar).is_ok_and(|m|m.is_symlink())
        }) {return Err(rusqlite::Error::InvalidPath(path.into()));}
    let source = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    source.busy_timeout(Duration::from_millis(200))?;
    source.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; BEGIN;")?;
    job.interruptible(&source);
    Ok(source)
}

fn metadata(db: &Connection, root: &Path, namespace: &str, job: &Analysis) -> rusqlite::Result<()> {
    let policy=job.policy;
    let source=open_source(&root.join("state_5.sqlite"),job)?;
    if family::links(db, &source, namespace, job).is_err() {
        job.check()?;
        db.execute("DELETE FROM edges WHERE source=?1", [namespace])?;
    }
    let mut stmt = source.prepare("SELECT rollout_path,cwd,id FROM threads")
        .or_else(|_|source.prepare("SELECT rollout_path,cwd,NULL FROM threads"))?;
    let mut rows = stmt.query([])?;
    let home = crate::computer::user_home();
    let mut matched = db.prepare("SELECT 1 FROM observed WHERE key=?1")?;
    let mut cached = db.prepare("SELECT owner FROM projects WHERE cwd=?1")?;
    let mut remember = db.prepare("INSERT INTO projects VALUES(?1,?2)")?;
    // Conflicting thread records for one rollout path cannot prove a parent.
    let mut assign = db.prepare("UPDATE observed SET owner=CASE
            WHEN ?2 IS NULL THEN owner WHEN owner IS NULL OR owner=?2 THEN ?2 ELSE ?3 END,
            thread=CASE WHEN assigned=0 OR thread IS ?4 THEN ?4 END,
            family=CASE WHEN assigned=0 OR thread IS ?4 THEN ?5 END,
            assigned=1 WHERE key=?1")?;
    let shared = Owner::Shared.encode()?;
    while let Some(row) = rows.next()? {
        job.check()?;
        let Some(path) = row.get::<_,Option<String>>(0)? else {continue};
        let key = map_key(&roomit_core::display_path(Path::new(&path)));
        if !matched.exists([&key])? {continue}
        let thread = row.get::<_,String>(2).ok().filter(|id| family::valid(id));
        let parent = match &thread {
            Some(id) => family::ancestor(db,namespace,id)?,
            None => None,
        };
        let mut owner = None;
        if let Some(cwd) = row.get::<_,Option<String>>(1)? {
            owner = match cached.query_row([&cwd], |r| r.get(0)).optional()? {
                Some(value) => value,
                None => {
                    let value = workspaces::project_folder(Path::new(&cwd),policy,true)
                        .filter(|p| Some(p)!=home.as_ref())
                        .map(|p| Owner::Project(roomit_core::display_path(&p)).encode()).transpose()?;
                    remember.execute(params![cwd,value])?;
                    value
                }
            };
        }
        assign.execute(params![key,owner,shared,thread,parent])?;
    }
    Ok(())
}

pub(super) fn collect(db: &Connection, roots: &[(&str,&Path)], job: &Analysis, summary: &mut Insights)
    -> rusqlite::Result<()> {
    prepare(db)?;
    let mut ordered=roots.to_vec();
    ordered.sort_by_key(|(tool,_)|match *tool {"claude-code"=>2,"gemini"=>1,_=>0});
    let mut opened=false;
    for (source, &(tool,root)) in ordered.iter().enumerate() {
        job.check()?;
        if tool=="opencode" {
            let path=root.join("opencode.db");
            if job.policy.contains(&path) || !db.prepare_cached("SELECT 1 FROM entries WHERE parent_key=?1 AND kind=0 AND path=?2")?
                .exists(params![map_key(&root.to_string_lossy()),path.to_string_lossy()])? {continue}
            db.execute_batch("SAVEPOINT db_records")?;
            if providers::opencode(db,&path,job).is_err() {
                job.check()?;
                db.execute_batch("ROLLBACK TO db_records")?;
                summary.opencode_unavailable=true;
            } else {opened=true;}
            db.execute_batch("RELEASE db_records")?;
            continue
        }
        db.execute_batch("DELETE FROM observed;")?;
        summary.incomplete |= !read_index(db,root,tool,job)?;
        if !db.prepare("SELECT 1 FROM observed LIMIT 1")?.exists([])? {continue}
        // If the source is busy or incompatible, don't keep a partial set of links.
        if tool=="codex" {
            db.execute_batch("SAVEPOINT codex_records")?;
            if metadata(db,root,&format!("{source}:0"),job).is_err() {
                job.check()?;
                db.execute_batch("ROLLBACK TO codex_records")?;
                summary.metadata_missing=true;
            }
            db.execute_batch("RELEASE codex_records")?;
        } else {
            providers::assign(db,tool,root,job)?;
        }
        let prefix=if tool=="codex" {String::new()} else {format!("{tool}|")};
        let count = db.execute("INSERT INTO measured
            SELECT identity,bytes,path,?4||coalesce(owner,?1),?2||':'||bucket,thread,family,0 FROM observed WHERE true
            ON CONFLICT(identity) DO UPDATE SET
                aliases=aliases+1,
                owner=CASE WHEN owner=excluded.owner THEN owner
                    WHEN (?4='' AND substr(owner,1,1)='{') OR (?4<>'' AND substr(owner,1,length(?4))=?4)
                    THEN ?4||?3 ELSE 'shared|'||?3 END,
                thread=CASE WHEN source=excluded.source AND thread IS excluded.thread THEN thread END,
                family=CASE WHEN source=excluded.source AND thread IS excluded.thread THEN family END
            WHERE bytes=excluded.bytes", params![Owner::Unmatched.encode()?,source,Owner::Shared.encode()?,prefix])?;
        // A link changing size mid-scan must not be interpreted as a removal.
        if count != db.query_row("SELECT count(*) FROM observed", [], |row|row.get::<_,usize>(0))? {
            summary.incomplete=true;
        }
    }
    summary.opencode_unavailable |= !opened && roots.iter().any(|(tool,_)|*tool=="opencode");
    Ok(())
}
