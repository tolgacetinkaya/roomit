//! Parallel processes contribute resources, but only one running interval
//! per scope. Aggregate GPU readings come directly from the sampled frame.
use super::{Bucket, Rollup, Sample, Store, ALL, MINUTE, UNAVAILABLE};
use crate::{exclusions, monitor::{attribution::Group, Snapshot}};
use roomit_core::Exclusions;
use rusqlite::{params, Connection, OptionalExtension, Result, Transaction};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

// Quarter hours align with current local midnight offsets, including UTC+05:45.
const SLOT: u64 = 15 * MINUTE;
const DAY: u64 = 24 * 60 * MINUTE;
const RETENTION: u64 = 31 * DAY;
const MONITOR: &str = "@monitor";
const UNASSIGNED: &str = "?";

pub(super) struct Policy {
    users: Vec<String>,
    refreshed: Instant,
    rules: Arc<Exclusions>,
}

impl Store {
    pub(crate) fn project_policy(&self, store: &exclusions::ExclusionStore) -> Option<Arc<Exclusions>> {
        // Honor changed user exclusions immediately. Enumerating installed
        // software and disks on every sample would dominate the live sampler.
        let users = store.paths().ok()?;
        let mut cache = self.policy.lock().ok()?;
        if let Some(policy) = cache.as_ref() {
            if users == policy.users && policy.refreshed.elapsed() < Duration::from_secs(600) {
                return Some(policy.rules.clone());
            }
        }
        let mut paths = exclusions::automatic_paths().0;
        paths.extend(users.iter().map(PathBuf::from));
        paths.push(store.directory());
        paths.push(self.directory().into());
        let rules = Arc::new(Exclusions::new(&paths, cfg!(target_os = "macos")));
        *cache = Some(Policy { users, refreshed: Instant::now(), rules: rules.clone() });
        Some(rules)
    }
}

fn slot(at: u64) -> u64 { at / SLOT * SLOT }

pub(super) fn init(db: &Connection) -> Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS usage_slots (
        start INTEGER NOT NULL, tool TEXT NOT NULL, project TEXT NOT NULL,
        label TEXT, last_ms INTEGER NOT NULL, elapsed INTEGER NOT NULL, stats TEXT NOT NULL,
        PRIMARY KEY(start,tool,project)
    ) WITHOUT ROWID;")
}

pub(super) fn prune(db: &Connection, now: u64) -> Result<()> {
    db.execute("DELETE FROM usage_slots WHERE start<=?1", [slot(now.saturating_sub(RETENTION))])?;
    db.execute("DELETE FROM usage_slots WHERE start>?1", [slot(now + MINUTE)])?;
    Ok(())
}

struct Tick<'a> {
    db: &'a Connection,
    now: u64,
    previous: Option<u64>,
}

impl Tick<'_> {
    fn add(&self, tool: &str, project: &str, label: Option<&str>, sample: Sample) -> Result<()> {
        let start = slot(self.now);
        let prior: Option<(u64, String)> = self.db.prepare_cached(
            "SELECT last_ms,stats FROM usage_slots WHERE start=?1 AND tool=?2 AND project=?3"
        )?.query_row(params![start, tool, project], |r| Ok((r.get(0)?,r.get(1)?))).optional()?;
        let mut elapsed = 0;
        if let Some(previous) = self.previous {
            if previous < start {
                // Split a continuous interval at the slot edge, including midnight.
                let continued = self.db.prepare_cached(
                    "UPDATE usage_slots SET elapsed=elapsed+?1
                     WHERE start=?2 AND tool=?3 AND project=?4 AND last_ms=?5"
                )?.execute(params![start-previous,slot(previous),tool,project,previous])?;
                if continued == 1 { elapsed = self.now - start; }
            } else if prior.as_ref().is_some_and(|(last,_)| *last == previous) {
                elapsed = self.now - previous;
            }
        }
        let mut stats = match prior {
            Some((_,json)) => decode(&json)?,
            None => Rollup::default(),
        };
        stats.push(sample);
        let json = serde_json::to_string(&stats).map_err(|_| rusqlite::Error::InvalidQuery)?;
        self.db.prepare_cached("INSERT INTO usage_slots VALUES(?1,?2,?3,?4,?5,?6,?7)
            ON CONFLICT(start,tool,project) DO UPDATE SET elapsed=elapsed+excluded.elapsed,
                last_ms=excluded.last_ms,stats=excluded.stats,label=excluded.label")?
            .execute(params![start,tool,project,label,self.now,elapsed,json])?;
        Ok(())
    }
}

fn decode(json: &str) -> Result<Rollup> {
    serde_json::from_str(json).map_err(|_| rusqlite::Error::InvalidQuery)
}

pub(super) fn record(db: &Transaction<'_>, snapshot: &Snapshot, groups: &[Group],
    samples: &BTreeMap<&str, Sample>, previous: Option<u64>) -> Result<()> {
    if snapshot.processes.is_empty() { return Ok(()); }
    let tick = Tick { db, now: snapshot.sampled_at_ms, previous };
    tick.add(MONITOR, ALL, None, Sample::default())?;
    if samples.len() == 1 { return Ok(()); }
    for (&tool, sample) in samples {
        tick.add(tool, ALL, None, sample.clone())?;
        if groups.is_empty() {
            // A missing policy or an unclassified frame cannot supply a project.
            tick.add(tool, UNASSIGNED, None, sample.clone())?;
        }
    }
    if groups.is_empty() { return Ok(()); }
    let processes: HashMap<_,_> = snapshot.processes.iter()
        .filter(|p| p.tool_id.is_some()).map(|p| (p.pid,p)).collect();
    for group in groups {
        let mut sample = Sample::default();
        for process in group.pids.iter().filter_map(|pid| processes.get(pid)) {
            sample.include(process);
        }
        sample.set_gpu(&group.gpu);
        let tool = group.tool.as_deref().unwrap_or(ALL);
        let project = group.project.as_ref();
        tick.add(tool, project.map_or(UNASSIGNED, |p| p.id.as_str()),
            project.map(|p| p.name.as_str()), sample)?;
    }
    Ok(())
}

#[derive(Default)]
struct Summary {
    label: Option<String>,
    days: Vec<Option<u64>>,
    last: u64,
    stats: Rollup,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    tool_id: Option<String>,
    project_id: Option<String>,
    project_name: Option<String>,
    running_ms: u64,
    daily_ms: Vec<Option<u64>>,
    last_seen_ms: u64,
    metrics: Bucket,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Report {
    monitored_ms: u64,
    samples: u64,
    total: Option<Row>,
    rows: Vec<Row>,
}

pub(super) fn query(db: &Connection, days: &[u64], now: u64) -> Result<Report> {
    if !matches!(days.len(), 1 | 7 | 30)
        || days.iter().any(|&t| t != slot(t) || t > now)
        || now - days[0] > RETENTION
        || now - days[days.len()-1] >= DAY + 2 * 60 * MINUTE
        || days.windows(2).any(|w| !(22*60*MINUTE..=26*60*MINUTE).contains(&w[1].saturating_sub(w[0]))) {
        return Err(rusqlite::Error::InvalidQuery);
    }
    let mut totals = BTreeMap::<(String,String),Summary>::new();
    let mut statement = db.prepare(
        "SELECT start,tool,project,label,last_ms,elapsed,stats FROM usage_slots
         WHERE start>=?1 AND start<=?2 ORDER BY start")?;
    let mut rows = statement.query(params![days[0],slot(now)])?;
    let mut day = 0;
    while let Some(row) = rows.next()? {
        let start: u64 = row.get(0)?;
        while day+1 < days.len() && start >= days[day+1] { day += 1; }
        let entry = totals.entry((row.get(1)?,row.get(2)?)).or_insert_with(|| Summary {
            days: vec![None; days.len()], ..Summary::default()
        });
        entry.label = row.get(3)?;
        entry.last = row.get(4)?;
        *entry.days[day].get_or_insert(0) += row.get::<_,u64>(5)?;
        entry.stats.merge(decode(&row.get::<_,String>(6)?)?);
    }
    let mut report = Report::default();
    for ((tool, project), summary) in totals {
        let running_ms = summary.days.iter().flatten().sum();
        if tool == MONITOR {
            report.monitored_ms = running_ms;
            report.samples = summary.stats.samples;
            continue;
        }
        let row = Row {
            tool_id: (!tool.is_empty()).then_some(tool),
            project_id: (!project.is_empty()).then_some(project),
            project_name: summary.label,
            running_ms,
            daily_ms: summary.days,
            last_seen_ms: summary.last,
            metrics: summary.stats.finish(),
        };
        if row.tool_id.is_none() && row.project_id.is_none() {
            report.total = Some(row);
        } else {
            report.rows.push(row);
        }
    }
    Ok(report)
}

#[tauri::command]
pub(crate) async fn ai_usage(days: Vec<u64>, history: tauri::State<'_,Store>) -> Result<Report,String> {
    let store = history.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
        let db = store.reader(now).map_err(String::from)?;
        query(&db, &days, now).map_err(|_| UNAVAILABLE.to_owned())
    }).await.map_err(|e| e.to_string())?
}
