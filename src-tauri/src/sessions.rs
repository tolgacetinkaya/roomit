//! Compare session files from the scan index without opening transcripts.
//! Per-file evidence lives on disk. Only project totals and the active family
//! enter the summary loop, independent of the number of files in a project.
use crate::{DesktopReport, size_index::{IndexSnapshot, map_key}, workspaces};
use roomit_core::{Exclusions, RootStatus, ScanStatus};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path, sync::{Arc, atomic::{AtomicBool, Ordering}}};

pub(crate) mod agents;
pub(crate) mod cost;
pub(crate) mod family;
mod history;
mod index;
mod providers;

pub(crate) struct Analysis<'a> {
    pub policy: &'a Exclusions,
    pub cancel: Arc<AtomicBool>,
}

impl Analysis<'_> {
    fn check(&self) -> rusqlite::Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(rusqlite::Error::InvalidQuery);
        }
        Ok(())
    }

    fn interruptible(&self, db: &Connection) {
        let flag = self.cancel.clone();
        db.progress_handler(4000, Some(move || flag.load(Ordering::Relaxed)));
    }
}

fn parse_bytes(value: String) -> rusqlite::Result<u64> {
    value.parse().map_err(|_| rusqlite::Error::InvalidQuery)
}

#[derive(Clone, Default, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all="camelCase", tag="kind", content="project")]
enum Owner {
    Project(String),
    Shared,
    #[default] Unmatched,
    Reclassified,
}

impl Owner {
    fn encode(&self) -> rusqlite::Result<String> {
        serde_json::to_string(self).map_err(|_| rusqlite::Error::InvalidQuery)
    }

    fn decode(value: &str) -> rusqlite::Result<Self> {
        serde_json::from_str(value).map_err(|_| rusqlite::Error::InvalidQuery)
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all="camelCase")]
pub(crate) struct Insights {
    #[serde(default)] opencode_unavailable: bool,
    previous_ms: Option<u64>,
    incomplete: bool,
    metadata_missing: bool,
    aliases: usize,
    reclassified: usize,
    files: usize,
    bytes: String,
    added: String,
    removed: String,
    groups: Vec<Group>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all="camelCase")]
struct Group {
    #[serde(default="default_tool")] tool: String,
    owner: Owner,
    bytes: String,
    delta: String,
    count: usize,
    largest_path: Option<String>,
    #[serde(default)] page: usize,
    #[serde(default)] families: usize,
}

fn default_tool() -> String { "codex".into() }

// Older references stored bare owner JSON. Keep that representation for Codex.
fn unpack(key: &str) -> rusqlite::Result<(String,Owner)> {
    let (tool,raw) = if key.starts_with('{') { ("codex",key) }
        else {key.split_once('|').ok_or(rusqlite::Error::InvalidQuery)?};
    Ok((tool.into(),Owner::decode(raw)?))
}

#[derive(Default)]
struct Totals {
    bytes: u64,
    delta: i128,
    count: usize,
    largest: Option<(u64, String)>,
    families: usize,
}

fn summarize(db: &Connection, previous: Option<(i64,u64)>, mut summary: Insights)
    -> rusqlite::Result<Insights> {
    db.execute_batch("CREATE TEMP TABLE ranked(owner TEXT,delta TEXT,bytes TEXT,data TEXT)")?;
    let slot = previous.map(|(slot,_)|slot);
    summary.previous_ms = previous.map(|(_,time)|time);
    let mut totals: BTreeMap<String,Totals> = BTreeMap::new();
    let mut active: Option<family::Aggregate> = None;
    let (mut added,mut removed,mut bytes) = (0u64,0u64,0u64);
    let mut stmt = db.prepare("SELECT m.owner,m.path,m.bytes,m.aliases,m.thread,
            CASE WHEN m.family IS NOT NULL THEN m.source END AS namespace,
            coalesce(m.family,m.identity) AS family_id, old.bytes,old.owner
        FROM measured m LEFT JOIN session_bytes old ON old.slot=?1 AND old.identity=m.identity
        ORDER BY m.owner,namespace,family_id,m.thread,m.identity")?;
    let mut rows = stmt.query([slot])?;
    while let Some(row) = rows.next()? {
        let encoded: String = row.get(0)?;
        let path: String = row.get(1)?;
        let size = parse_bytes(row.get(2)?)?;
        bytes = bytes.checked_add(size).ok_or(rusqlite::Error::InvalidQuery)?;
        summary.files += 1;
        summary.aliases += row.get::<_,usize>(3)?;
        let key = (encoded,row.get(5)?,row.get(6)?);
        let before = row.get::<_,Option<String>>(7)?.map(parse_bytes).transpose()?.unwrap_or_default();
        let same = row.get::<_,Option<String>>(8)?.is_none_or(|old|old==key.0);
        let delta = i128::from(size)-i128::from(before);
        let group = totals.entry(key.0.clone()).or_default();
        group.bytes += size;
        group.count += 1;
        if active.as_ref().is_none_or(|current|current.key!=key) {
            if let Some(done) = active.take() { done.finish(db)?; }
            active = Some(family::Aggregate::new(key.clone(),summary.files));
            group.families += 1;
        }
        if group.largest.as_ref().is_none_or(|(n,_)|*n<size) {
            group.largest = Some((size,path.clone()));
        }
        if let Some(current) = &mut active {
            current.add(db,row.get(4)?,path,size,(slot.is_some() && same).then_some(delta))?;
        }
        if slot.is_some() {
            added += size.saturating_sub(before);
            removed += before.saturating_sub(size);
            if same { group.delta += delta; }
            else {
                summary.reclassified += 1;
                if delta!=0 {
                    let tool=unpack(&key.0)?.0;
                    totals.entry(format!("{tool}|{}",Owner::Reclassified.encode()?)).or_default().delta+=delta;
                }
            }
        }
    }
    if let Some(done) = active { done.finish(db)?; }
    let mut missing = db.prepare("SELECT bytes,owner FROM session_bytes old WHERE slot=?1
        AND NOT EXISTS (SELECT 1 FROM measured WHERE identity=old.identity)")?;
    let mut rows = missing.query([slot])?;
    while let Some(row) = rows.next()? {
        let size = parse_bytes(row.get(0)?)?;
        removed = removed.checked_add(size).ok_or(rusqlite::Error::InvalidQuery)?;
        let owner = row.get::<_,String>(1)?;
        totals.entry(owner).or_default().delta -= i128::from(size);
    }
    summary.bytes=bytes.to_string();
    summary.added=added.to_string();
    summary.removed=removed.to_string();
    let mut counts=db.prepare("SELECT owner,count(*) FROM db_sessions GROUP BY owner")?;
    let mut rows=counts.query([])?;
    while let Some(row)=rows.next()? {
        totals.entry(row.get(0)?).or_default().families=row.get(1)?;
    }
    db.execute_batch("INSERT INTO ranked(owner,bytes,data)
        SELECT owner,'',json_object('thread',thread,'parentMeasured',json('true'),
            'descendants',0,'count',1,'bytes','0','delta',NULL,'largestPath',path)
        FROM db_sessions ORDER BY updated DESC,thread")?;
    let mut groups:Vec<_>=totals.into_iter().collect();
    groups.sort_by(|(_,a),(_,b)|b.delta.cmp(&a.delta).then(b.bytes.cmp(&a.bytes)));
    family::save(db,&groups)?;
    agents::save(db)?;
    summary.groups=groups.into_iter().enumerate().map(|(page,(key,g))|{
        let (tool,owner)=unpack(&key)?;
        Ok(Group{tool,owner,bytes:g.bytes.to_string(),
        delta:g.delta.to_string(),count:g.count,largest_path:g.largest.map(|(_,path)|path),
        page,families:g.families})
    }).collect::<rusqlite::Result<_>>()?;
    Ok(summary)
}

pub(crate) fn compare(db: &Connection, prior: Option<&IndexSnapshot>, scope: &str,
    report: &DesktopReport, job: Option<Analysis>) -> rusqlite::Result<Option<Insights>> {
    if let Some(job) = job.as_ref() {
        job.check()?;
        job.interruptible(db);
    }
    history::restore(db, prior, job.as_ref())?;
    let Some(job) = job.filter(|_| report.report.status==ScanStatus::Completed && report.report.scope=="ai")
        else { return Ok(None) };
    let mut roots = Vec::new();
    let mut summary = Insights::default();
    for root in &report.report.roots {
        if root.status==RootStatus::Excluded {continue}
        let path = Path::new(&root.path);
        let tool = match report.ai_root_owners.get(path).map(String::as_str) {
            Some("Codex") => "codex",
            Some("Claude Code") => "claude-code",
            Some("Gemini CLI") => "gemini",
            Some("OpenCode") => "opencode",
            None => { summary.incomplete=true; continue; }
            _ => continue,
        };
        if root.status!=RootStatus::Completed || !path.is_dir() {
            if tool=="opencode" {summary.opencode_unavailable=true;}
            else {summary.incomplete=true;}
        } else {
            roots.push((tool,path));
        }
    }
    if roots.is_empty() && !summary.opencode_unavailable && !summary.incomplete {return Ok(None)}
    let has_files=roots.iter().any(|(id,_)|*id!="opencode");
    // A pre-upgrade all-tools snapshot only covered Codex.
    let scope=if report.ai_tool_id.as_deref()==Some("codex") {scope.to_owned()} else {format!("multi:{scope}")};
    index::collect(db,&roots,&job,&mut summary)?;
    let save=has_files && !summary.incomplete;
    let previous=if save {history::previous(db,&scope)?} else {None};
    let result = summarize(db,previous,summary)?;
    job.check()?;
    if save {history::replace(db,&scope,report.scanned_at_ms)?;}
    job.check()?;
    Ok(Some(result))
}

#[cfg(test)]
mod tests;
