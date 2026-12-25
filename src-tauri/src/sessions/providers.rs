//! Session metadata only. Never open a transcript or select a message body.
use super::{Analysis, Owner, family, index, workspaces};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, io::Read, path::{Path,PathBuf}};

fn metadata(path:&Path, job:&Analysis, limit:u64)->Option<Vec<u8>> {
    if workspaces::local_path(path,job.policy).as_deref()!=Some(path) {return None}
    let info=std::fs::symlink_metadata(path).ok()?;
    if !info.is_file() || info.len()>limit {return None}
    let mut buf=Vec::new();
    std::fs::File::open(path).ok()?.take(limit+1).read_to_end(&mut buf).ok()?;
    (buf.len() as u64<=limit).then_some(buf)
}

fn project(db:&Connection, path:&str, job:&Analysis)->rusqlite::Result<Option<String>> {
    if let Some(value)=db.prepare_cached("SELECT owner FROM projects WHERE cwd=?1")?
        .query_row([path],|r|r.get(0)).optional()? {return Ok(value)}
    let home=crate::computer::user_home();
    let owner=workspaces::project_folder(Path::new(path),job.policy,true)
        .filter(|p|Some(p)!=home.as_ref())
        .map(|p|Owner::Project(roomit_core::display_path(&p)).encode()).transpose()?;
    db.prepare_cached("INSERT INTO projects VALUES(?1,?2)")?.execute(params![path,owner])?;
    Ok(owner)
}

pub(super) fn opencode(db:&Connection, path:&Path, job:&Analysis)->rusqlite::Result<()> {
    let source=index::open_source(path,job)?;
    let identity=crate::models::file_identity(path,std::fs::metadata(path)
        .map_err(|_|rusqlite::Error::InvalidQuery)?.len()).map_err(|_|rusqlite::Error::InvalidQuery)?;
    let mut query=source.prepare("SELECT id,directory,time_updated FROM session")
        .or_else(|_|source.prepare("SELECT id,directory,0 FROM session"))?;
    let mut rows=query.query([])?;
    let mut save=db.prepare("INSERT OR IGNORE INTO db_sessions VALUES(?1,?2,?3,?4,?5)")?;
    while let Some(row)=rows.next()? {
        job.check()?;
        let id:String=row.get(0)?;
        let directory=row.get::<_,Option<String>>(1)?.unwrap_or_default();
        let owner=project(db,&directory,job)?.unwrap_or(Owner::Unmatched.encode()?);
        save.execute(params![identity,id,format!("opencode|{owner}"),path.to_string_lossy(),row.get::<_,Option<i64>>(2)?])?;
    }
    Ok(())
}

#[derive(Default,Deserialize)]
#[serde(rename_all="camelCase")]
struct ClaudeIndex {
    original_path: Option<String>,
    #[serde(default)] entries: Vec<ClaudeEntry>,
}
#[derive(Deserialize)]
#[serde(rename_all="camelCase")]
struct ClaudeEntry {
    session_id: Option<String>,
    project_path: Option<String>,
}
#[derive(Deserialize,Default)]
struct Registry {projects:BTreeMap<String,String>}

// Never decode a lossy folder name into a guessed path. Match against observed
// working directories and discard collisions between different project roots.
fn bucket_name(value:&str)->String {
    let key:String=value.chars().map(|c|if c.is_ascii_alphanumeric(){c}else{'-'}).collect();
    if cfg!(windows) {key.to_ascii_lowercase()} else {key}
}

fn candidates(db:&Connection,job:&Analysis,claude:bool)->rusqlite::Result<()> {
    db.execute_batch("CREATE TEMP TABLE IF NOT EXISTS known(bucket TEXT PRIMARY KEY,owner TEXT) WITHOUT ROWID;
        DELETE FROM known;")?;
    let mut query=db.prepare("SELECT cwd,owner FROM projects WHERE owner IS NOT NULL")?;
    let mut rows=query.query([])?;
    let mut insert=db.prepare("INSERT INTO known VALUES(?1,?2) ON CONFLICT(bucket) DO UPDATE
        SET owner=CASE WHEN owner=excluded.owner THEN owner END")?;
    while let Some(row)=rows.next()? {
        job.check()?;
        let path=row.get::<_,String>(0)?;
        let owner=row.get::<_,String>(1)?;
        let path=roomit_core::display_path(Path::new(&path));
        let key=if claude {bucket_name(&path)} else {format!("{:x}",Sha256::digest(path.as_bytes()))};
        insert.execute(params![key,owner])?;
    }
    Ok(())
}

#[derive(Default)]
struct Folder {
    path:PathBuf,
    fallback:Option<String>,
    by_session:BTreeMap<String,Option<String>>,
}

fn claude_folder(db:&Connection,path:&Path,job:&Analysis)->rusqlite::Result<Folder> {
    let index=metadata(&path.join("sessions-index.json"),job,8*1024*1024)
        .and_then(|v|serde_json::from_slice::<ClaudeIndex>(&v).ok()).unwrap_or_default();
    let bucket=path.file_name().unwrap_or_default().to_string_lossy();
    let fallback=if let Some(cwd)=index.original_path { project(db,&cwd,job)? }
        else {db.prepare_cached("SELECT owner FROM known WHERE bucket=?1")?
            .query_row([bucket_name(&bucket)],|row|row.get(0)).optional()?.flatten()};
    let mut folder=Folder{path:path.into(),fallback,..Default::default()};
    for entry in index.entries {
        job.check()?;
        if let (Some(id),Some(cwd))=(entry.session_id,entry.project_path) {
            let value=project(db,&cwd,job)?;
            folder.by_session.entry(id).and_modify(|old|if *old!=value {*old=None}).or_insert(value);
        }
    }
    Ok(folder)
}

pub(super) fn assign(db:&Connection,tool:&str,root:&Path,job:&Analysis)->rusqlite::Result<()> {
    let claude=tool=="claude-code";
    let mut registry=BTreeMap::new();
    candidates(db,job,claude)?;
    if !claude && let Some(records)=metadata(&root.join("projects.json"),job,8*1024*1024)
        .and_then(|v|serde_json::from_slice::<Registry>(&v).ok()) {
        for (path,id) in records.projects {
            registry.entry(id).and_modify(|v|*v=None).or_insert(Some(path));
        }
    }
    let mut folder=Folder::default();
    let mut bucket=0u64;
    let mut query=db.prepare("SELECT key,path FROM observed ORDER BY key")?;
    let mut rows=query.query([])?;
    let mut update=db.prepare("UPDATE observed SET owner=?2,thread=?3,family=?4,bucket=?5 WHERE key=?1")?;
    while let Some(row)=rows.next()? {
        job.check()?;
        let path=PathBuf::from(row.get::<_,String>(1)?);
        let mut parts=path.strip_prefix(root).map_err(|_|rusqlite::Error::InvalidQuery)?.iter().skip(1);
        let name=parts.next().ok_or(rusqlite::Error::InvalidQuery)?;
        let dir=root.join(if claude {"projects"} else {"tmp"}).join(name);
        if folder.path!=dir {
            bucket+=1;
            if claude {folder=claude_folder(db,&dir,job)?;}
            else {
                let marker=metadata(&dir.join(".project_root"),job,32768)
                    .and_then(|v|String::from_utf8(v).ok()).map(|v|v.trim().to_owned());
                let id=name.to_string_lossy();
                let fallback=match (marker,registry.get(id.as_ref())) {
                    (_,Some(None))=>None,
                    (Some(a),Some(Some(b))) if super::map_key(&a)!=super::map_key(b)=>None,
                    (Some(path),_)=>project(db,&path,job)?,
                    (_,Some(Some(path)))=>project(db,path,job)?,
                    _=>db.prepare_cached("SELECT owner FROM known WHERE bucket=?1")?
                        .query_row([id],|row|row.get(0)).optional()?.flatten()
                };
                folder=Folder{path:dir,fallback,..Default::default()};
            }
        }
        // Only Claude's layout proves a parent relationship. Gemini files with
        // identical stems can be independent records in different formats.
        let thread=path.file_stem().and_then(|s|s.to_str()).filter(|s|claude && family::valid(s));
        let nested=claude && parts.clone().count()==3;
        let parent=if nested {
            parts.next().and_then(|s|s.to_str()).filter(|s|family::valid(s))
        } else {thread};
        let owner=parent.and_then(|id|folder.by_session.get(id)).unwrap_or(&folder.fallback);
        // An invalid child ID or a self-link must not be counted as the parent.
        let family=parent.filter(|id| !nested || thread.is_some_and(|child|child!=*id));
        update.execute(params![row.get::<_,String>(0)?,owner,thread,family,bucket])?;
    }
    Ok(())
}
