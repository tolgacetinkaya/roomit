//! Local, minute-resolution statistics for samples requested by the desktop UI.
//! Usage summaries add project labels and opaque IDs, never full paths or commands.
pub(crate) mod usage;
use crate::{gpu, inventory, monitor::{ProcessRow, Snapshot}};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const MINUTE: u64 = 60_000;
const RETENTION: u64 = 8 * 24 * 60 * MINUTE;
const ALL: &str = "";
const UNAVAILABLE: &str = "Resource history is unavailable on this device.";
static TOOLS: LazyLock<Vec<String>> = LazyLock::new(|| {
    inventory::catalog().into_iter().map(|tool| tool.id).collect()
});

#[derive(Clone, Default)]
struct Value {
    total: Option<f64>,
    partial: bool,
}

impl Value {
    fn add(&mut self, value: Option<f64>) {
        match value.filter(|n| n.is_finite() && *n >= 0.) {
            Some(n) => *self.total.get_or_insert(0.) += n,
            None => self.partial = true,
        }
    }
}

#[derive(Clone, Default)]
struct Sample {
    cpu: Value,
    ram: Value,
    gpu: Value,
    download: Value,
    upload: Value,
}

impl Sample {
    fn include(&mut self, process: &ProcessRow) {
        self.cpu.add(process.cpu_percent.map(f64::from));
        self.ram.add(process.memory_bytes.as_deref().and_then(|v| v.parse::<u64>().ok()).map(|n| n as f64));
        let tcp = process.tcp.as_ref();
        if tcp.is_some_and(|row| row.connections == 0) { return; }
        let measured = tcp.filter(|row| row.measured > 0);
        self.download.add(measured.and_then(|r| r.received_per_second));
        self.upload.add(measured.and_then(|r| r.sent_per_second));
        if tcp.is_some_and(|r| r.measured < r.connections) {
            self.download.partial = true;
            self.upload.partial = true;
        }
    }

    fn set_gpu(&mut self, reading: &gpu::Reading) {
        // Adding per-process GPU peaks would mix engines and devices.
        if matches!(reading.status, gpu::Status::Measured | gpu::Status::Partial) {
            self.gpu.add(reading.percent.filter(|p| *p <= 100.));
            self.gpu.partial = reading.status == gpu::Status::Partial;
        }
    }
}

fn aggregate(snapshot: &Snapshot) -> BTreeMap<&str, Sample> {
    let mut tools = BTreeMap::<&str, Sample>::new();
    let mut all = Sample::default();
    for p in &snapshot.processes {
        if let Some(id) = p.tool_id.as_deref().filter(|id| TOOLS.iter().any(|t| t == id)) {
            all.include(p);
            tools.entry(id).or_default().include(p);
        }
    }
    if tools.is_empty() && !snapshot.processes.is_empty() {
        all.cpu.add(Some(0.));
        all.ram.add(Some(0.));
    } else if !tools.is_empty() {
        all.set_gpu(&snapshot.gpu_ai);
        for tool in &snapshot.gpu_tools {
            if let Some(sample) = tools.get_mut(tool.tool_id.as_str()) {
                sample.set_gpu(&tool.reading);
            }
        }
    }
    tools.insert(ALL, all);
    tools
}

#[derive(Default, Clone, Copy, Serialize, Deserialize)]
struct Metric {
    sum: f64,
    peak: f64,
    count: u64,
    partial: bool,
}

impl Metric {
    fn merge(&mut self, other: Self) {
        self.sum += other.sum;
        self.peak = self.peak.max(other.peak);
        self.count += other.count;
        self.partial |= other.partial;
    }

    fn finish(self, samples: u64) -> Option<Stat> {
        (self.count > 0).then(|| Stat {
            average: self.sum / self.count as f64,
            peak: self.peak,
            count: self.count,
            partial: self.partial || self.count < samples,
        })
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
struct Rollup {
    samples: u64,
    metrics: [Metric; 5],
}

impl Rollup {
    fn push(&mut self, mut sample: Sample) {
        sample.cpu.total = sample.cpu.total.map(|v| v.min(100.));
        self.samples += 1;
        let values = [sample.cpu, sample.ram, sample.gpu, sample.download, sample.upload];
        for (metric, value) in self.metrics.iter_mut().zip(values) {
            if let Some(n) = value.total {
                metric.merge(Metric { sum:n, peak:n, count:1, partial:value.partial });
            }
        }
    }

    fn merge(&mut self, other: Rollup) {
        self.samples += other.samples;
        for (dst, src) in self.metrics.iter_mut().zip(other.metrics) { dst.merge(src); }
    }

    fn finish(self) -> Bucket {
        let [cpu, ram, gpu, download, upload] = self.metrics.map(|m| m.finish(self.samples));
        Bucket { samples:self.samples, cpu, ram, gpu, download, upload }
    }
}

#[derive(Serialize)]
struct Stat {
    average: f64,
    peak: f64,
    count: u64,
    partial: bool,
}

#[derive(Serialize)]
struct Bucket {
    samples: u64,
    cpu: Option<Stat>,
    ram: Option<Stat>,
    gpu: Option<Stat>,
    download: Option<Stat>,
    upload: Option<Stat>,
}

#[derive(Serialize)]
#[serde(rename_all="camelCase")]
pub(crate) struct History {
    tool_ids: Vec<String>,
    buckets: Vec<Bucket>,
}

fn open(path: &Path) -> rusqlite::Result<Connection> {
    let db = Connection::open(path)?;
    db.busy_timeout(Duration::from_millis(25))?;
    db.execute_batch("PRAGMA trusted_schema=OFF;
        PRAGMA journal_mode=WAL;
        PRAGMA synchronous=NORMAL;
        PRAGMA wal_autocheckpoint=128;
        CREATE TABLE IF NOT EXISTS minutes (
            tool TEXT NOT NULL, minute INTEGER NOT NULL, last_ms INTEGER NOT NULL,
            data TEXT NOT NULL, PRIMARY KEY(tool,minute)
        ) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS expiry ON minutes(minute);")?;
    usage::init(&db)?;
    Ok(db)
}

fn minute(ms: u64) -> u64 { ms / MINUTE * MINUTE }

fn write(db: &mut Connection, snapshot: &Snapshot, groups: &[crate::monitor::attribution::Group],
    previous_ms: Option<u64>) -> rusqlite::Result<()> {
    let at = snapshot.sampled_at_ms;
    let start = minute(at);
    let tx = db.transaction()?;
    // The sampler may return a cached observation even after a view switch.
    let last: u64 = tx.query_row("SELECT last_ms FROM minutes WHERE tool=?1
        ORDER BY minute DESC LIMIT 1", [ALL], |r| r.get(0)).optional()?.unwrap_or(0);
    if at <= last { return Ok(()); }
    let samples = aggregate(snapshot);
    let previous = previous_ms.filter(|&t| t == last && at - t <= 6_000);
    usage::record(&tx, snapshot, groups, &samples, previous)?;
    for (id, sample) in samples {
        let prior: Option<String> = tx.prepare_cached(
            "SELECT data FROM minutes WHERE tool=?1 AND minute=?2"
        )?.query_row(params![id, start], |r| r.get(0)).optional()?;
        let mut rollup: Rollup = prior.as_deref().map(serde_json::from_str).transpose()
            .map_err(|_| rusqlite::Error::InvalidQuery)?.unwrap_or_default();
        rollup.push(sample);
        let data = serde_json::to_string(&rollup).map_err(|_| rusqlite::Error::InvalidQuery)?;
        tx.prepare_cached("INSERT INTO minutes VALUES (?1,?2,?3,?4)
            ON CONFLICT(tool,minute) DO UPDATE SET last_ms=excluded.last_ms, data=excluded.data")?
            .execute(params![id, start, at, data])?;
    }
    tx.commit()
}

fn query(db: &Connection, id: Option<&str>, bounds: &[u64], now: u64) -> rusqlite::Result<History> {
    if !(2..=61).contains(&bounds.len()) || bounds.iter().any(|t| t % MINUTE != 0)
        || bounds.windows(2).any(|w| w[0] >= w[1])
        || bounds[bounds.len()-1] - bounds[0] > RETENTION
        || id.is_some_and(|id| !TOOLS.iter().any(|t| t == id)) {
        return Err(rusqlite::Error::InvalidQuery);
    }
    let cutoff = minute(now).saturating_sub(RETENTION);
    let mut tool_ids = vec![];
    let mut exists = db.prepare("SELECT 1 FROM minutes WHERE tool=?1 AND minute>?2 LIMIT 1")?;
    for tool in TOOLS.iter() {
        if exists.exists(params![tool,cutoff])? { tool_ids.push(tool.clone()); }
    }
    let mut result = vec![Rollup::default();bounds.len()-1];
    let mut stmt = db.prepare("SELECT minute,data FROM minutes WHERE tool=?1
        AND minute>=?2 AND minute<?3 AND minute>?4 ORDER BY minute")?;
    let mut rows = stmt.query(params![id.unwrap_or(ALL),bounds[0],bounds[bounds.len()-1],cutoff])?;
    let mut slot = 0;
    while let Some(row) = rows.next()? {
        let time: u64 = row.get(0)?;
        while time >= bounds[slot+1] { slot += 1; }
        let data: String = row.get(1)?;
        result[slot].merge(serde_json::from_str(&data).map_err(|_|rusqlite::Error::InvalidQuery)?);
    }
    Ok(History { tool_ids, buckets: result.into_iter().map(Rollup::finish).collect() })
}

#[derive(Default)]
struct Writer {
    db: Option<Connection>,
    failed: bool,
    pruned: u64,
}

#[derive(Clone)]
pub(crate) struct Store {
    path: PathBuf,
    writer: Arc<Mutex<Writer>>,
    policy: Arc<Mutex<Option<usage::Policy>>>,
}

impl Store {
    pub fn new(directory: PathBuf) -> Self {
        Self { path: directory.join("resource-history").join("minutes.sqlite3"),
            writer: Arc::default(), policy: Arc::default() }
    }

    pub fn directory(&self) -> &Path {
        self.path.parent().expect("History always has a dedicated directory")
    }

    fn connection<'a>(&self, writer: &'a mut Writer, now: u64) -> Result<&'a mut Connection, &'static str> {
        if writer.db.is_none() {
            std::fs::create_dir_all(self.directory()).map_err(|_| UNAVAILABLE)?;
            writer.db = Some(open(&self.path).map_err(|_| UNAVAILABLE)?);
        }
        let db = writer.db.as_mut().ok_or(UNAVAILABLE)?;
        let cutoff = minute(now).saturating_sub(RETENTION);
        if cutoff != writer.pruned {
            db.execute("DELETE FROM minutes WHERE minute<=?1", [cutoff]).map_err(|_| UNAVAILABLE)?;
            // A corrected system clock must not leave a future last_ms blocking
            // new samples. Allow one minute for late or out-of-order reads.
            db.execute("DELETE FROM minutes WHERE minute>?1", [minute(now) + MINUTE]).map_err(|_| UNAVAILABLE)?;
            usage::prune(db, now).map_err(|_| UNAVAILABLE)?;
            writer.pruned = cutoff;
        }
        Ok(db)
    }

    #[cfg(test)]
    fn record(&self, sample: &Snapshot) {
        self.record_usage(sample, &[], None);
    }

    // Called inside the live sampler's blocking task, after dropping the sampler lock.
    pub fn record_usage(&self, sample: &Snapshot, groups: &[crate::monitor::attribution::Group],
        previous_ms: Option<u64>) {
        let Ok(mut writer) = self.writer.lock() else { return; };
        let result = self.connection(&mut writer, sample.sampled_at_ms)
            .and_then(|db| write(db, sample, groups, previous_ms).map_err(|_| UNAVAILABLE));
        writer.failed = result.is_err();
    }

    fn reader(&self, now: u64) -> Result<Connection, &'static str> {
        {
            let mut writer = self.writer.lock().map_err(|_| UNAVAILABLE)?;
            if writer.failed { return Err(UNAVAILABLE); }
            self.connection(&mut writer, now)?;
        }
        // A week of history must not hold the sampling lock.
        Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| UNAVAILABLE)
    }

    fn read(&self, tool: Option<&str>, bounds: &[u64], now: u64) -> Result<History, &'static str> {
        let mut db = self.reader(now)?;
        let tx = db.transaction().map_err(|_| UNAVAILABLE)?;
        query(&tx, tool, bounds, now).map_err(|_| UNAVAILABLE)
    }
}

#[tauri::command]
pub(crate) async fn resource_history(
    tool_id: Option<String>, boundaries: Vec<u64>, history: tauri::State<'_,Store>
) -> Result<History,String> {
    let store = history.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
        store.read(tool_id.as_deref(), &boundaries, now).map_err(String::from)
    }).await.map_err(|e|e.to_string())?
}

#[cfg(test)]
mod tests;
