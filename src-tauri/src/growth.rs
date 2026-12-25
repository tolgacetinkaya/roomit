use crate::{DesktopReport, saved_scan::SavedScanStore, size_index::IndexSnapshot};
use roomit_core::{RootStatus, ScanStatus};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::{Path, PathBuf}};

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Growth {
    #[serde(default)]
    pub timeline: Vec<ScanPoint>,
    pub previous_ms: Option<u64>,
    // Only the scan total is additive. Folder and category rows may overlap.
    #[serde(default)]
    pub net_bytes: Option<String>,
    #[serde(default)]
    pub ai_roots: Option<Vec<RootComparison>>,
    #[serde(default)]
    pub sessions: Option<crate::sessions::Insights>,
    pub changes: Vec<Change>,
    pub note: String,
}
#[derive(Serialize, Deserialize)]
pub struct Change { pub label: String, pub location: String, pub delta: String }

#[derive(Serialize, Deserialize)]
pub struct RootComparison {
    tool: String,
    path: String,
    before: String,
    after: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanPoint {
    at_ms: u64,
    bytes: String,
    #[serde(default)]
    tools: BTreeMap<String, String>,
}

const DAY_MS: u64 = 86_400_000;

// Only complete snapshots may change the trend. The first and latest observations
// per UTC day keep repeated manual scans useful without storing a full index.
fn remember(points: &mut Vec<ScanPoint>, time: u64, summary: &Summary) {
    let Some(total) = summary.total.filter(|_| summary.complete) else { return };
    let mut tools = BTreeMap::<String, u64>::new();
    if summary.category_version == 1 {
        for (key, item) in &summary.items {
            if !item.complete { continue; }
            if let Some((id, _)) = key.strip_prefix("tool:").and_then(|s| s.split_once(':')) {
                let sum = tools.entry(id.to_owned()).or_default();
                *sum = sum.saturating_add(item.bytes);
            }
        }
    }
    let point = ScanPoint { at_ms: time, bytes: total.to_string(),
        tools: tools.into_iter().map(|(key, bytes)| (key, bytes.to_string())).collect() };
    points.retain(|p| p.at_ms != time);
    points.push(point);
    points.sort_by_key(|p| p.at_ms);
    let day = time / DAY_MS;
    let first = points.partition_point(|p| p.at_ms / DAY_MS < day);
    let end = points.partition_point(|p| p.at_ms / DAY_MS <= day);
    if end > first + 2 { points.drain(first + 1..end - 1); }
    let newest = points.last().unwrap().at_ms;
    points.retain(|p| p.at_ms >= newest.saturating_sub(90 * DAY_MS));
}

#[derive(Serialize, Deserialize)]
struct Item { label: String, location: String, bytes: u64, complete: bool }
#[derive(Default, Serialize, Deserialize)]
struct Summary {
    complete: bool,
    #[serde(default)] category_version: u8,
    #[serde(default)] total: Option<u64>,
    items: BTreeMap<String, Item>,
}

fn path_key(path: &Path) -> String {
    let path = path.to_string_lossy();
    if cfg!(windows) { path.replace('/', "\\").to_lowercase() } else { path.into_owned() }
}
pub fn scope(mode: &str, tool: Option<&str>, roots: &[PathBuf], exclusions: &[PathBuf]) -> String {
    let keys = |paths: &[PathBuf]| {
        let mut all: Vec<_> = paths.iter().map(|p| path_key(p)).collect();
        all.sort(); all.dedup(); all
    };
    serde_json::to_string(&(1,mode,tool,keys(roots),keys(exclusions))).expect("plain scope")
}
impl Summary {
    fn add(&mut self, kind: &str, path: &str, label: &str, bytes: u64, complete: bool) {
        self.items.insert(format!("{kind}|{}",path_key(Path::new(path))), Item {
            location:path.into(), label:label.into(), bytes, complete,
        });
    }
    fn collect(report: &DesktopReport, db: &Connection) -> rusqlite::Result<Self> {
        let mut data = Self {
            category_version: 1,
            complete: report.report.total_size_complete && !report.report.results_truncated &&
                report.report.roots.iter().all(|r| matches!(r.status,RootStatus::Completed|RootStatus::Excluded) && r.size_complete),
            total: Some(report.report.stats.total_logical_bytes),
            ..Default::default()
        };
        let mut children = db.prepare("SELECT path,sort_key,complete FROM entries WHERE parent_key=?1 AND kind=1")?;
        for root in &report.report.roots {
            if root.status != RootStatus::Completed { continue; }
            data.add("root",&root.path,"Scan location",root.logical_bytes,root.size_complete);
            let mut rows=children.query([crate::size_index::map_key(&root.path)])?;
            while let Some(row)=rows.next()? {
                let path:String=row.get(0)?;
                let key:String=row.get(1)?;
                let bytes=u64::MAX-key.parse::<u64>().map_err(|_|rusqlite::Error::InvalidQuery)?;
                data.add("directory",&path,"Folder",bytes,row.get(2)?);
            }
        }
        for project in &report.report.projects {
            if let Some(size)=&project.node_modules {
                let path=Path::new(&project.path).join("node_modules");
                data.add("dependencies",&path.to_string_lossy(),"Project dependencies",size.logical_bytes,size.size_complete);
            }
        }
        let catalog = crate::inventory::catalog();
        for (tool,info) in &report.breakdown {
            let name = catalog.iter().find(|entry| &entry.id == tool)
                .map(|entry| entry.name.as_str()).unwrap_or(tool);
            for (category,bucket) in &info.categories {
                data.items.insert(format!("tool:{tool}:{category}"),Item {
                    location:bucket.locations.iter().next().map(|p|p.to_string_lossy().into_owned()).unwrap_or_default(),
                    label:format!("{name} · {category}"),bytes:bucket.bytes,complete:info.complete,
                });
            }
        }
        Ok(data)
    }
}
// AI scans partition nested locations and hard links before summing roots.
// Folder, dependency and category rows overlap those roots and cannot be added.
fn compare_roots(previous: &Summary, current: &Summary, owners: &BTreeMap<PathBuf, String>)
    -> Option<Vec<RootComparison>> {
    if !previous.complete || !current.complete || owners.is_empty() { return None; }
    let mut rows = Vec::new();
    let (mut before, mut after) = (0u64, 0u64);
    for (path, tool) in owners {
        let key = format!("root|{}", path_key(path));
        let (old, new) = match (previous.items.get(&key), current.items.get(&key)) {
            // An excluded root stays registered but has no measurements in either scan.
            (None, None) => continue,
            (Some(old), Some(new)) => (old, new),
            _ => return None,
        };
        if !old.complete || !new.complete { return None; }
        before = before.checked_add(old.bytes)?;
        after = after.checked_add(new.bytes)?;
        rows.push(RootComparison {
            tool: tool.clone(), path: new.location.clone(),
            before: old.bytes.to_string(), after: new.bytes.to_string(),
        });
    }
    (!rows.is_empty() && Some(before) == previous.total && Some(after) == current.total).then_some(rows)
}

fn difference(previous:&Summary, current:&Summary)->Vec<Change>{
    // Changing classification rules must not look like files growing or shrinking.
    let comparable = |key: &str| !key.starts_with("tool:") || previous.category_version == current.category_version;
    let mut changes=Vec::new();
    for (key,item) in &current.items {
        if !item.complete || !comparable(key) {continue;}
        let before=match previous.items.get(key) {
            Some(old) if old.complete=>old.bytes,
            None if previous.complete=>0,
            _=>continue,
        };
        if item.bytes!=before {changes.push((item, i128::from(item.bytes)-i128::from(before)));}
    }
    if current.complete {
        for (key,item) in &previous.items {
            if comparable(key) && item.complete && item.bytes>0 && !current.items.contains_key(key) {changes.push((item,-i128::from(item.bytes)));}
        }
    }
    changes.sort_by(|(a,x),(b,y)|y.cmp(x).then_with(||a.location.cmp(&b.location)));
    changes.into_iter().map(|(item,delta)| Change {label:item.label.clone(),location:item.location.clone(),delta:delta.to_string()}).collect()
}

// History travels with the result generation. Only publishing the new current.json
// makes the new baseline visible; interrupted saves leave the old one intact.
pub fn compare(saved:&SavedScanStore, index:&IndexSnapshot, report:&DesktopReport, scope:&str,
               analysis: Option<crate::sessions::Analysis<'_>>)->Result<Growth,String>{
    let previous=saved.load()?.map(|(_,s)|s);
    let run=||->rusqlite::Result<Growth>{
        let mut db=Connection::open(&index.database)?;
        db.execute_batch("PRAGMA temp_store=FILE; PRAGMA cache_size=-4096;
            PRAGMA temp.cache_size=-4096; PRAGMA mmap_size=0;")?;
        let tx=db.transaction()?;
        tx.execute_batch("CREATE TABLE baseline(scope TEXT PRIMARY KEY, at_ms INTEGER NOT NULL, data TEXT NOT NULL, timeline TEXT NOT NULL)")?;
        if let Some(old)=previous.as_ref(){
            let prior=Connection::open_with_flags(&old.database,OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            if prior.table_exists(None,"baseline")? {
                let modern: bool = prior.query_row(
                    "SELECT EXISTS(SELECT 1 FROM pragma_table_info('baseline') WHERE name='timeline')", [], |r| r.get(0))?;
                let mut records=prior.prepare(if modern {
                    "SELECT scope,at_ms,data,timeline FROM baseline ORDER BY at_ms DESC LIMIT 8"
                } else {
                    "SELECT scope,at_ms,data,'[]' FROM baseline ORDER BY at_ms DESC LIMIT 8"
                })?;
                let mut rows=records.query([])?;
                while let Some(row)=rows.next()? {
                    tx.execute("INSERT INTO baseline VALUES (?1,?2,?3,?4)",params![row.get::<_,String>(0)?,row.get::<_,u64>(1)?,row.get::<_,String>(2)?,row.get::<_,String>(3)?])?;
                }
            }
        }
        let mut output=Growth::default();
        let history:Option<String>=tx.query_row("SELECT timeline FROM baseline WHERE scope=?1",[scope],|r|r.get(0)).optional()?;
        if let Some(json) = history {
            output.timeline = serde_json::from_str(&json).map_err(|_|rusqlite::Error::InvalidQuery)?;
        }
        if report.report.status==ScanStatus::Completed {
            let current=Summary::collect(report,&tx)?;
            let prior:Option<(u64,String)>=tx.query_row("SELECT at_ms,data FROM baseline WHERE scope=?1",[scope],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
            let mut replace = true;
            if let Some((at,json))=prior{
                let old:Summary=serde_json::from_str(&json).map_err(|_|rusqlite::Error::InvalidQuery)?;
                if output.timeline.is_empty() { remember(&mut output.timeline, at, &old); }
                output.previous_ms=Some(at);
                output.changes=difference(&old,&current);
                if current.complete && old.complete {
                    if report.report.scope == "ai" && at < report.scanned_at_ms {
                        output.ai_roots = compare_roots(&old, &current, &report.ai_root_owners);
                    }
                    output.net_bytes = current.total.zip(old.total)
                        .map(|(now, before)| (i128::from(now) - i128::from(before)).to_string());
                } else {
                    // Keep a single comparison date across all rows. A partial scan
                    // can display observed changes, but must not replace the reference.
                    replace = current.complete;
                    output.note = if replace {
                        "Previous scan incomplete. Only comparable items are shown. This scan starts a complete reference."
                    } else {
                        "Partial coverage. Only comparable items are shown. The previous reference was kept."
                    }.into();
                }
            } else if current.complete {
                output.note="Baseline saved. Scan the same locations with the same exclusions to compare.".into();
            } else {
                output.note="Partial coverage. Only complete items can be compared on the next scan.".into();
            }
            if replace {
                remember(&mut output.timeline, report.scanned_at_ms, &current);
                let history = serde_json::to_string(&output.timeline).map_err(|_|rusqlite::Error::InvalidQuery)?;
                tx.execute("INSERT OR REPLACE INTO baseline VALUES (?1,?2,?3,?4)",params![scope,report.scanned_at_ms,serde_json::to_string(&current).map_err(|_|rusqlite::Error::InvalidQuery)?, history])?;
            }
            tx.execute("DELETE FROM baseline WHERE scope NOT IN (SELECT scope FROM baseline ORDER BY at_ms DESC LIMIT 8)",[])?;
        }else{output.note="Finish a scan to compare changes. The previous baseline is preserved.".into();}
        output.sessions = crate::sessions::compare(&tx, previous.as_ref(), scope, report, analysis)?;
        tx.commit()?;
        Ok(output)
    };
    run().map_err(|e|e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn comparable_ai_roots_exclude_overlapping_evidence_and_require_full_coverage() {
        let owners = BTreeMap::from([
            (PathBuf::from("ai"), "Codex".into()),
            (PathBuf::from("ai/models"), "Ollama".into()),
            (PathBuf::from("excluded"), "Claude Code".into()),
        ]);
        let sample = |n| {
            let mut s = Summary { complete: true, total: Some(n + 10), ..Default::default() };
            s.add("root","ai","Scan location",n,true);
            s.add("root","ai/models","Scan location",10,true);
            s.add("directory","ai/log","Folder",n,true);
            s
        };
        let old = sample(0);
        let mut new = sample(9_007_199_254_740_993);
        let rows = compare_roots(&old,&new,&owners).unwrap();
        assert_eq!(rows.len(),2);
        assert_eq!(rows[0].before,"0");
        assert_eq!(rows[0].after,"9007199254740993");
        new.total = Some(9);
        assert!(compare_roots(&old,&new,&owners).is_none());
        new = sample(0);
        new.items.remove("root|ai");
        assert!(compare_roots(&old,&new,&owners).is_none());
        new = sample(0);
        new.complete = false;
        assert!(compare_roots(&old,&new,&owners).is_none());
    }
    #[test]
    fn daily_history_has_exact_totals_and_only_complete_tool_measurements() {
        let mut current = Summary { complete:true, category_version:1, total:Some(u64::MAX), ..Default::default() };
        current.add("tool:codex:cache", "secret", "private", 7, true);
        current.add("tool:codex:logs", "secret", "private", 8, true);
        current.add("tool:other:logs", "secret", "private", 2, false);
        let mut points = vec![];
        for at in [1,2,3,DAY_MS,DAY_MS+1,DAY_MS+2] { remember(&mut points, at, &current); }
        current.complete = false;
        remember(&mut points, DAY_MS+3, &current);
        assert_eq!(points.iter().map(|p|p.at_ms).collect::<Vec<_>>(), vec![1,3,DAY_MS,DAY_MS+2]);
        assert_eq!(points[0].bytes, u64::MAX.to_string());
        assert_eq!(points[0].tools.get("codex").unwrap(), "15");
        assert_eq!(points[0].tools.len(), 1);
        let json = serde_json::to_string(&points).unwrap();
        assert!(!json.contains("secret") && !json.contains("private"));
        current.complete = true;
        remember(&mut points, 91 * DAY_MS, &current);
        assert_eq!(points.len(), 3);
        assert_eq!(points[0].at_ms, DAY_MS);
    }
    #[test]
    fn new_rules_skip_old_category_deltas_but_keep_folder_history() {
        let mut before: Summary = serde_json::from_str(r#"{"complete":true,"items":{}}"#).unwrap();
        before.add("tool:codex:other", "data", "Other", 40, true);
        before.add("folder", "data", "Folder", 40, true);
        let mut after = Summary { complete:true, category_version:1, ..Default::default() };
        after.add("tool:codex:models", "data", "Models", 50, true);
        after.add("folder", "data", "Folder", 50, true);
        let delta = difference(&before,&after);
        assert_eq!(delta.len(), 1);
        assert_eq!((&*delta[0].label,&*delta[0].delta), ("Folder","10"));
        before.category_version = 1;
        assert_eq!(difference(&before,&after).len(),3);
    }
    #[test]
    fn missing_or_incomplete_measurements_are_not_shrinkage() {
        let mut before=Summary{complete:true,..Default::default()};
        before.add("folder","a","A",10,true);
        before.add("folder","b","B",20,true);
        let mut after=Summary::default();
        after.add("folder","b","B",1,false);
        assert!(difference(&before,&after).is_empty());
        after.complete=true;
        let delta=difference(&before,&after);
        assert_eq!(delta.len(),1); assert_eq!(delta[0].delta,"-10");
    }
}
