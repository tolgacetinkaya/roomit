//! Explicit local review. Export aggregate counters with short project labels
//! and model identifiers. Never return transcripts, paths or message IDs.
use crate::{monitor::attribution::Project, sessions::cost::{Link, Projects}};
use crate::{disk_usage, exclusions::ExclusionStore, saved_scan::SavedScanStore, storage};
use chrono::{DateTime, Local, NaiveDate};
use roomit_core::Exclusions;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs, io::{self, BufRead, BufReader, Read, Seek, SeekFrom}, path::{Path, PathBuf},
};

const FILE_BUDGET: u64 = 128 * 1024 * 1024;
const MIN_CODEX_TAIL: u64 = 256 * 1024;
const MAX_CODEX_TAIL: u64 = 8 * 1024 * 1024;
const LINE_LIMIT: u64 = 1024 * 1024;
const ID_LIMIT: usize = 100_000;
const SCAN_FIRST: &str = "Run Scan AI data for Codex or Claude Code first.";
const UNAVAILABLE: &str = "Could not read the saved AI session index. Try a new AI scan.";

#[derive(Deserialize)]
struct Record {
    #[serde(default)]
    timestamp: serde_json::Value,
    #[serde(rename = "type")]
    kind: String,
    payload: Option<Event>,
    message: Option<Message>,
    cwd: Option<String>,
}

// Only a local calendar date leaves the reader. Bad timestamps must not
// discard measured counters or move them to the scan date.
fn local_day(timestamp: &serde_json::Value) -> Option<NaiveDate> {
    let at = DateTime::parse_from_rfc3339(timestamp.as_str()?).ok()?;
    Some(at.with_timezone(&Local).date_naive())
}

#[derive(Deserialize)]
struct Event {
    #[serde(default, rename = "type")]
    kind: String,
    info: Option<Info>,
    model: Option<String>,
    cwd: Option<String>,
}

#[derive(Deserialize)]
struct Info { total_token_usage: Option<Counters>, last_token_usage: Option<Counters> }

#[derive(Deserialize)]
struct Message { id: String, usage: Option<Counters>, model: Option<String> }

#[derive(Default, Deserialize)]
struct Counters {
    input_tokens: u64,
    output_tokens: u64,
    #[serde(default)]
    cached_input_tokens: u64,
    #[serde(default)]
    cache_read_input_tokens: u64,
    #[serde(default)]
    cache_creation_input_tokens: u64,
}

#[derive(Default, Clone, Copy, Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Usage { input: u64, output: u64, cache_read: u64, cache_write: u64 }

impl Usage {
    fn from_counts(c: Counters, codex: bool) -> Option<Self> {
        let (input, cache_read, cache_write) = if codex {
            // Codex includes cache hits in the reported input count.
            (c.input_tokens.checked_sub(c.cached_input_tokens)?, c.cached_input_tokens, 0)
        } else {
            (c.input_tokens, c.cache_read_input_tokens, c.cache_creation_input_tokens)
        };
        let output = c.output_tokens;
        [input, output, cache_read, cache_write].iter().all(|n| *n <= 10_000_000_000)
            .then_some(Self { input, output, cache_read, cache_write })
    }

    fn add(&mut self, other: Usage) {
        self.input = self.input.saturating_add(other.input);
        self.output = self.output.saturating_add(other.output);
        self.cache_read = self.cache_read.saturating_add(other.cache_read);
        self.cache_write = self.cache_write.saturating_add(other.cache_write);
    }

    fn minus(self, other: Self) -> Option<Self> {
        Some(Self {
            input: self.input.checked_sub(other.input)?,
            output: self.output.checked_sub(other.output)?,
            cache_read: self.cache_read.checked_sub(other.cache_read)?,
            cache_write: self.cache_write.checked_sub(other.cache_write)?,
        })
    }
}

#[derive(Default, Serialize)]
struct Summary {
    files: usize,
    skipped: usize,
    partial: bool,
    usage: Usage,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Report {
    scanned_at_ms: u64,
    codex: Summary,
    claude: Summary,
    rows: Vec<TokenRow>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TokenRow {
    day: Option<NaiveDate>,
    tool_id: &'static str,
    project_id: Option<String>,
    project_name: Option<String>,
    model: Option<String>,
    usage: Usage,
}

type Key = (&'static str, Option<Project>, Option<String>, Option<NaiveDate>);

#[derive(Default)]
struct Totals {
    report: Report,
    messages: HashMap<String, (Key, Usage)>,
    groups: BTreeMap<Key, Usage>,
}

fn model_id(value: Option<String>) -> Option<String> {
    value.filter(|v| v.len() <= 128 && !v.contains("..") && !v.contains(":/")
        && v.split('/').count() <= 2 && v.split('/').all(|part|
            part.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
            && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b))))
}

#[derive(Default)]
struct CodexTurns {
    model: Option<String>,
    latest: Option<Usage>,
    by_turn: BTreeMap<(Option<String>, Option<NaiveDate>), Usage>,
    uncertain: bool,
}

impl CodexTurns {
    fn add(&mut self, model: Option<String>, day: Option<NaiveDate>, amount: Usage) {
        if amount != Usage::default() {
            self.by_turn.entry((model, day)).or_default().add(amount);
        }
    }

    fn observe(&mut self, info: Info, day: Option<NaiveDate>, clipped: bool, summary: &mut Summary) {
        let Some(total) = info.total_token_usage.and_then(|n| Usage::from_counts(n, true)) else {
            summary.partial = true;
            self.uncertain = true;
            return;
        };
        let before = self.latest.replace(total);
        let Some(delta) = total.minus(before.unwrap_or_default()) else {
            // A reset makes earlier model shares unreliable. Keep only the
            // newest cumulative total, as in the original tool summary.
            self.by_turn.clear();
            self.add(None, None, total);
            summary.partial = true;
            return;
        };
        if delta == Usage::default() { return; }
        let has_last = info.last_token_usage.is_some();
        let last = info.last_token_usage.and_then(|n| Usage::from_counts(n,true));
        let unknown_prefix = (before.is_none() && clipped) || self.uncertain;
        self.uncertain = false;
        // A tail read can start with months of cumulative usage. Never
        // charge that prefix to the model named by the first visible turn.
        match last {
            Some(current) if delta.minus(current).is_some() => {
                self.add(None, None, delta.minus(current).unwrap_or_default());
                self.add(self.model.clone(), day, current);
            }
            None if !has_last && !unknown_prefix => self.add(self.model.clone(), day, delta),
            _ => self.add(None, None, delta),
        }
    }
}

impl Totals {
    #[cfg(test)]
    fn lines(&mut self, input: impl BufRead, codex: bool) -> io::Result<()> {
        self.read_records(input, codex, false, None, |_| None)
    }

    fn read_records(&mut self, mut reader: impl BufRead, codex: bool, clipped: bool,
        project: Option<Project>, mut fallback: impl FnMut(&str) -> Option<Project>) -> io::Result<()> {
        let summary = if codex { &mut self.report.codex } else { &mut self.report.claude };
        let mut line = Vec::new();
        let mut turns = CodexTurns::default();
        let mut session_project = project.clone();
        let mut conflicting = false;
        let mut found = false;
        loop {
            line.clear();
            let n = reader.by_ref().take(LINE_LIMIT).read_until(b'\n', &mut line)?;
            if n == 0 { break; }
            if n as u64 == LINE_LIMIT && !line.ends_with(b"\n") {
                reader.skip_until(b'\n')?;
                summary.partial = true;
                turns.model = None;
                turns.uncertain = true;
                continue;
            }
            let header = &line[..line.len().min(512)];
            let has = |needle: &[u8]| header.windows(needle.len()).any(|s| s == needle);
            if codex {
                if !has(b"turn_context") && !has(b"session_meta") && !has(b"token_count") { continue; }
            } else if !std::str::from_utf8(&line).is_ok_and(|s| s.contains("\"usage\"")) { continue; }
            let Ok(record) = serde_json::from_slice::<Record>(&line) else {
                summary.partial = true;
                turns.model = None;
                turns.uncertain = true;
                continue;
            };
            if codex {
                let Some(event) = record.payload else { continue };
                if matches!(record.kind.as_str(), "turn_context" | "session_meta") {
                    if record.kind == "turn_context" { turns.model = model_id(event.model); }
                    // Only a complete log with session metadata can supply
                    // fallback ownership for cumulative counters.
                    if project.is_none() && !clipped && !conflicting {
                        if let Some(cwd) = event.cwd.as_deref() {
                            let candidate = fallback(cwd);
                            if record.kind == "session_meta" && session_project.is_none() {
                                session_project = candidate;
                            } else if candidate != session_project {
                                conflicting = true;
                                session_project = None;
                            }
                        }
                    }
                } else if record.kind == "event_msg" && event.kind == "token_count" {
                    if let Some(info) = event.info {
                        turns.observe(info, local_day(&record.timestamp), clipped, summary);
                    }
                }
            } else if record.kind == "assistant" {
                let Some(msg) = record.message else { continue };
                let Some(counts) = msg.usage else { continue };
                if msg.id.is_empty() || msg.id.len() > 256
                    || (self.messages.len() >= ID_LIMIT && !self.messages.contains_key(&msg.id)) {
                    summary.partial = true;
                    continue;
                }
                if let Some(mut usage) = Usage::from_counts(counts, false) {
                    let owner = project.clone().or_else(|| record.cwd.as_deref().and_then(&mut fallback));
                    let mut key = ("claude-code", owner, model_id(msg.model), local_day(&record.timestamp));
                    if let Some((prior,previous)) = self.messages.get(&msg.id) {
                        if prior.1 != key.1 { key.1 = None; }
                        if prior.2 != key.2 { key.2 = None; }
                        if prior.3 != key.3 { key.3 = None; }
                        // A second file can contain an earlier streamed copy.
                        if usage.minus(*previous).is_none() {
                            if previous.minus(usage).is_none() { summary.partial = true; }
                            usage = *previous;
                        }
                    }
                    self.messages.insert(msg.id, (key, usage));
                    found = true;
                } else { summary.partial = true; }
            }
        }
        if let Some(usage) = turns.latest {
            summary.usage.add(usage);
            for ((model, day), amount) in turns.by_turn {
                self.groups.entry(("codex", session_project.clone(), model, day)).or_default().add(amount);
            }
            found = true;
        }
        if found { summary.files += 1; } else { summary.skipped += 1; }
        Ok(())
    }

    fn finish(mut self) -> Report {
        for (key,usage) in self.messages.into_values() {
            self.report.claude.usage.add(usage);
            self.groups.entry(key).or_default().add(usage);
        }
        for ((tool_id, project, model, day), usage) in self.groups {
            self.report.rows.push(TokenRow {
                tool_id, day,
                project_id: project.as_ref().map(|p|p.id.clone()),
                project_name: project.map(|p|p.name),
                model, usage,
            });
        }
        self.report
    }
}

fn inspect(path: &Path, id: &str, policy: &Exclusions, budget: &mut u64,
    tool: &str, codex_tail: u64, totals: &mut Totals, projects: &mut Projects<'_>) -> io::Result<()> {
    let codex = tool == "codex";
    let invalid = || io::Error::other("Skipped session");
    if *budget == 0 || path.extension().is_none_or(|s| s != "jsonl") || policy.contains(path)
        || !disk_usage::directory(path.parent().ok_or_else(invalid)?, policy, &mut 0) {
        return Err(invalid());
    }
    let meta = fs::symlink_metadata(path)?;
    if disk_usage::protected(&meta) || !meta.is_file() { return Err(invalid()); }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)] {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x00200000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let mut file = options.open(path)?;
    let actual = file.metadata()?;
    if disk_usage::protected(&actual) || !actual.is_file() { return Err(invalid()); }
    #[cfg(windows)]
    let actual_id = {
        let info = winapi_util::file::information(&file)?;
        format!("{}:{}", info.volume_serial_number(), info.file_index())
    };
    #[cfg(unix)]
    let actual_id = {
        use std::os::unix::fs::MetadataExt;
        format!("{}:{}", actual.dev(), actual.ino())
    };
    if actual_id != id { return Err(invalid()); }
    let limit = if codex { codex_tail } else { *budget };
    let bytes = actual.len().min(limit).min(*budget);
    *budget -= bytes;
    let start = actual.len() - bytes;
    if start > 0 {
        file.seek(SeekFrom::Start(start - 1))?;
        if codex { totals.report.codex.partial = true; }
        else { totals.report.claude.partial = true; }
    }
    let mut reader = BufReader::new(file.take(bytes + u64::from(start > 0)));
    if start > 0 { reader.skip_until(b'\n')?; }
    // Never replace a shared, excluded or conflicting owner with a guess.
    let (project, fallback) = match projects.lookup(id, tool) {
        Some(Link::Indexed(project)) => (Some(project), false),
        Some(Link::CheckDirectory) => (None, true),
        None => (None, false),
    };
    totals.read_records(reader, codex, start > 0, project, |cwd| {
        if fallback { projects.from_cwd(cwd) } else { None }
    })
}

fn scan_roots(owners: &BTreeMap<PathBuf,String>) -> BTreeMap<PathBuf,String> {
    if owners.is_empty() { return storage::category_roots().into_iter().collect(); }
    let catalog = crate::inventory::catalog();
    owners.iter().map(|(path,name)| {
        let id = catalog.iter().find(|t| &t.name == name).map(|t| t.id.clone()).unwrap_or_default();
        (path.clone(), id)
    }).collect()
}

fn source<'a>(path: &Path, roots: &'a BTreeMap<PathBuf,String>) -> Option<&'a str> {
    // A nested mapping must stop the outer tool from claiming the file.
    let (root,id) = path.ancestors().find_map(|p| roots.get_key_value(p))?;
    (matches!(id.as_str(), "codex" | "claude-code") &&
        storage::session_file(id, path.strip_prefix(root).ok()?)).then_some(id)
}

fn review(db: &Connection, policy: &Exclusions, owners: &BTreeMap<PathBuf,String>, scanned_at_ms: u64) -> rusqlite::Result<Report> {
    let roots = scan_roots(owners);
    let mut totals = Totals::default();
    totals.report.scanned_at_ms = scanned_at_ms;
    let mut projects = Projects::new(db,scanned_at_ms,policy);
    // Give smaller indexes more turn context without reducing the original
    // per-file coverage for large ones or raising the total byte budget.
    let files: u64 = db.query_row("SELECT count(*) FROM session_ids", [], |r| r.get(0))?;
    let codex_tail = (FILE_BUDGET / files.max(1)).clamp(MIN_CODEX_TAIL, MAX_CODEX_TAIL);
    let mut seen = BTreeSet::new();
    let mut budget = [FILE_BUDGET; 2];
    let mut statement = db.prepare("SELECT path, identity FROM session_ids ORDER BY path DESC")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let location: String = row.get(0)?;
        let path = Path::new(&location);
        let Some(tool) = source(path, &roots) else { continue };
        let codex = tool == "codex";
        let remaining = &mut budget[usize::from(codex)];
        let identity: String = row.get(1)?;
        if seen.contains(&identity) { continue; }
        if *remaining == 0 || seen.len() >= ID_LIMIT
            || inspect(path, &identity, policy, remaining, tool, codex_tail, &mut totals, &mut projects).is_err() {
            let summary = if codex { &mut totals.report.codex } else { &mut totals.report.claude };
            summary.skipped += 1;
        } else {
            seen.insert(identity);
        }
    }
    Ok(totals.finish())
}

#[tauri::command]
pub(crate) async fn token_usage(
    saved: tauri::State<'_, SavedScanStore>,
    store: tauri::State<'_, ExclusionStore>,
) -> Result<Report, String> {
    let (saved, store) = (saved.inner().clone(), store.inner().clone());
    tauri::async_runtime::spawn_blocking(move || {
        let (scan, index) = saved.load().map_err(|_| UNAVAILABLE)?.ok_or(SCAN_FIRST)?;
        if scan.report.scope != "ai" || scan.ai_tool_id.as_deref().is_some_and(|id| !matches!(id, "codex" | "claude-code")) {
            return Err(SCAN_FIRST.to_owned());
        }
        let policy = crate::scan_policy(&store)?;
        let db = Connection::open_with_flags(index.database.as_path(), OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| UNAVAILABLE)?;
        let mut report = review(&db, &policy, &scan.ai_root_owners,scan.scanned_at_ms).map_err(|_| UNAVAILABLE)?;
        if !scan.report.total_size_complete {
            report.claude.partial = true;
            report.codex.partial = true;
        }
        Ok(report)
    }).await.map_err(|_| UNAVAILABLE)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Reads explicitly selected local sessions. Set ROOMIT_COST_LOGS to a JSON list of paths."]
    fn local_cost_review() {
        let home=crate::computer::user_home().unwrap();
        let config=dirs::config_dir().unwrap().join("dev.roomit.desktop");
        let policy=crate::scan_policy(&ExclusionStore::new(config)).unwrap();
        let logs:Vec<PathBuf>=serde_json::from_str(&std::env::var("ROOMIT_COST_LOGS").unwrap()).unwrap();
        let owners=BTreeMap::from([(home.join(".codex"),"Codex".into()),(home.join(".claude"),"Claude Code".into())]);
        let roots=scan_roots(&owners);
        let db=Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE session_ids(path TEXT PRIMARY KEY,identity TEXT);
            CREATE TABLE entries(kind INTEGER,sort_key TEXT,path TEXT,complete INTEGER,parent_key TEXT)").unwrap();
        for file in logs {
            if source(&file,&roots).is_none() || policy.contains(&file)
                || file.components().any(|part|part==std::path::Component::ParentDir)
                || !disk_usage::directory(file.parent().unwrap(),&policy,&mut 0) {continue;}
            let Ok(meta)=fs::symlink_metadata(&file) else {continue};
            if !meta.is_file() || disk_usage::protected(&meta) {continue;}
            let Ok(id)=crate::models::file_identity(&file,meta.len()) else {continue};
            db.execute("INSERT INTO session_ids VALUES(?1,?2)",rusqlite::params![file.to_str(),id]).unwrap();
            db.execute("INSERT INTO entries VALUES(0,?1,?2,1,?3)",rusqlite::params![
                (u64::MAX-meta.len()).to_string(),file.to_str(),
                crate::size_index::map_key(file.parent().unwrap().to_str().unwrap())]).unwrap();
        }
        let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
        let fallback=review(&db,&policy,&owners,now).unwrap();
        let sources:Vec<_>=roots.iter().map(|(path,id)|(id.as_str(),path.as_path())).collect();
        crate::sessions::cost::index_sample(&db,&policy,&sources,now).unwrap();
        let mut report=review(&db,&policy,&owners,now).unwrap();
        assert_eq!(report.codex.usage,fallback.codex.usage);
        assert_eq!(report.claude.usage,fallback.claude.usage);
        assert!(!report.rows.is_empty(),"No supported local token records");
        let mut projects=BTreeMap::new();
        let mut models=BTreeMap::new();
        for row in &mut report.rows {
            if let Some(id)=&row.project_id {
                let next=projects.len()+1;
                let number=projects.entry(id.clone()).or_insert(next);
                row.project_name=Some(format!("Project {number}"));
                row.project_id=Some(format!("project-{number}"));
            }
            if let Some(model)=&row.model {
                let next=models.len()+1;
                row.model=Some(format!("Model {}",models.entry(model.clone()).or_insert(next)));
            }
        }
        for (tool,summary) in [("codex",&report.codex),("claude-code",&report.claude)] {
            let mut sum=Usage::default();
            for row in report.rows.iter().filter(|r| r.tool_id==tool) { sum.add(row.usage); }
            assert_eq!(sum,summary.usage);
        }
        println!("LOCAL_COST_REPORT {}",serde_json::to_string(&report).unwrap());
    }

    #[test]
    fn codex_dates_only_the_current_turn_when_the_prefix_is_unobserved() {
        let mut turns = CodexTurns::default();
        let mut summary = Summary::default();
        let day = NaiveDate::from_ymd_opt(2026, 10, 1).unwrap();
        let sample = |input_tokens| Some(Counters { input_tokens, ..Counters::default() });
        turns.observe(Info {
            total_token_usage: sample(100),
            last_token_usage: sample(10),
        }, Some(day), true, &mut summary);
        for _ in 0..2 {
            turns.observe(Info {
                total_token_usage: sample(105),
                last_token_usage: sample(5),
            }, day.succ_opt(), true, &mut summary);
        }
        assert_eq!(turns.by_turn[&(None, None)].input, 90);
        assert_eq!(turns.by_turn[&(None, Some(day))].input, 10);
        assert_eq!(turns.by_turn[&(None, day.succ_opt())].input, 5);
    }

    #[test]
    fn conflicting_claude_days_retain_one_undated_count() {
        let mut data = Totals::default();
        for stamp in ["2026-02-01T10:00:00Z", "2026-02-04T10:00:00Z"] {
            let line = serde_json::json!({"type":"assistant","timestamp":stamp,
                "message":{"id":"one","usage":{"input_tokens":3,"output_tokens":5}}});
            data.lines(line.to_string().as_bytes(),false).unwrap();
        }
        let report = data.finish();
        assert_eq!(report.rows.len(), 1);
        assert_eq!(report.rows[0].day, None);
        assert_eq!(report.rows[0].usage.output, 5);
        let day = |s: &str| local_day(&serde_json::json!(s));
        assert!(day("2026-02-01T01:00:00+03:00").is_some());
        assert_eq!(day("2026-02-01T01:00:00+03:00"), day("2026-01-31T22:00:00Z"));
        assert_eq!(day("invalid"), None);
    }

    #[test]
    fn codex_turns_preserve_unknown_prefix_and_split_models() {
        let mut data = Totals::default();
        let records = br#"{"type":"turn_context","payload":{"model":"first","cwd":"repo"}}
{"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":100,"output_tokens":12},"last_token_usage":{"input_tokens":15,"output_tokens":2}}}}
{"type":"turn_context","payload":{"model":"second"}}
{"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":110,"output_tokens":13}}}}
"#;
        data.read_records(records.as_slice(), true, true, None, |_| panic!("clipped log")).unwrap();
        let report = data.finish();
        assert_eq!(report.rows.len(), 3);
        let counts = |model| report.rows.iter().find(|r| r.model.as_deref()==model).unwrap().usage.input;
        assert_eq!((counts(None),counts(Some("first")),counts(Some("second"))),(85,15,10));
    }

    #[test]
    fn earlier_claude_copy_does_not_erase_final_counts_or_expose_paths() {
        let mut data = Totals::default();
        for output in [9, 2] {
            let line = serde_json::json!({"type":"assistant","message":{"id":"same",
                "model":"C:/Users/private","usage":{"input_tokens":3,"output_tokens":output}}});
            data.lines(line.to_string().as_bytes(),false).unwrap();
        }
        let report = data.finish();
        assert_eq!(report.claude.usage.output,9);
        assert_eq!(report.rows[0].model,None);
        assert!(model_id(Some("vendor/model-1".into())).is_some());
    }

    #[test]
    fn custom_roots_honor_nested_boundaries() {
        let roots = scan_roots(&BTreeMap::from([
            ("custom".into(),"Codex".into()),
            ("custom/sessions/private".into(),"Ollama".into()),
            ("elsewhere".into(),"Claude Code".into()),
        ]));
        assert_eq!(source(Path::new("custom/sessions/a.jsonl"), &roots),Some("codex"));
        assert_eq!(source(Path::new("custom/sessions/private/b.jsonl"), &roots),None);
        assert_eq!(source(Path::new("elsewhere/projects/app/c.jsonl"), &roots),Some("claude-code"));
    }

    #[test]
    fn codex_uses_last_cumulative_count_and_splits_cache_hits() {
        let mut data = Totals::default();
        data.lines(br#"{"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":2,"output_tokens":1}}}}
{"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":50,"cached_input_tokens":20,"output_tokens":9}}}}
{"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":50,"cached_input_tokens":20,"output_tokens":9}}}}
"#.as_slice(), true).unwrap();
        let report = data.finish();
        assert_eq!(report.codex.usage, Usage {input:30, output:9, cache_read:20, cache_write:0});
        assert_eq!(report.codex.files, 1);
    }

    #[test]
    fn claude_streaming_repeats_do_not_duplicate_or_export_content() {
        let mut data = Totals::default();
        let row = br#"{"type":"assistant","message":{"id":"hidden","content":"private","usage":{"input_tokens":3,"output_tokens":5,"cache_read_input_tokens":7,"cache_creation_input_tokens":11}}}"#;
        for _ in 0..2 { data.lines(row.as_slice(), false).unwrap(); }
        let report = data.finish();
        assert_eq!(report.claude.usage, Usage {input:3, output:5, cache_read:7, cache_write:11});
        let result = serde_json::to_string(&report).unwrap();
        assert!(!result.contains("private") && !result.contains("hidden"));
    }

    #[test]
    fn invalid_counts_do_not_look_like_free_usage() {
        let mut data = Totals::default();
        data.lines(br#"{"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":2,"cached_input_tokens":5,"output_tokens":0}}}}"#.as_slice(), true).unwrap();
        let report = data.finish();
        assert!(report.codex.partial);
        assert_eq!(report.codex.files, 0);
    }
}
