//! Explicit local usage review. Deserialize only usage counters and record IDs.
//! Session text, paths and message IDs never leave this module.
use crate::{disk_usage, exclusions::ExclusionStore, saved_scan::SavedScanStore, storage};
use roomit_core::Exclusions;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs, io::{self, BufRead, BufReader, Read, Seek, SeekFrom}, path::{Path, PathBuf},
};

const FILE_BUDGET: u64 = 128 * 1024 * 1024;
const CODEX_TAIL: u64 = 256 * 1024;
const LINE_LIMIT: u64 = 1024 * 1024;
const ID_LIMIT: usize = 100_000;
const SCAN_FIRST: &str = "Run Scan AI data for Codex or Claude Code first.";
const UNAVAILABLE: &str = "Could not read the saved AI session index. Try a new AI scan.";

#[derive(Deserialize)]
struct Record {
    #[serde(rename = "type")]
    kind: String,
    payload: Option<Event>,
    message: Option<Message>,
}

#[derive(Deserialize)]
struct Event {
    #[serde(rename = "type")]
    kind: String,
    info: Option<Info>,
}

#[derive(Deserialize)]
struct Info { total_token_usage: Option<Counters> }

#[derive(Deserialize)]
struct Message { id: String, usage: Option<Counters> }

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
}

#[derive(Default)]
struct Totals {
    report: Report,
    messages: HashMap<String, Usage>,
}

impl Totals {
    fn lines(&mut self, input: impl BufRead, codex: bool) -> io::Result<()> {
        let summary = if codex { &mut self.report.codex } else { &mut self.report.claude };
        let mut reader = input;
        let mut line = Vec::new();
        let mut latest = None;
        let mut found = false;
        loop {
            line.clear();
            let n = reader.by_ref().take(LINE_LIMIT).read_until(b'\n', &mut line)?;
            if n == 0 { break; }
            if n as u64 == LINE_LIMIT && !line.ends_with(b"\n") {
                reader.skip_until(b'\n')?;
                summary.partial = true;
                continue;
            }
            let needle: &[u8] = if codex { b"total_token_usage" } else { b"\"usage\"" };
            if !line.windows(needle.len()).any(|s| s == needle) { continue; }
            let Ok(record) = serde_json::from_slice::<Record>(&line) else {
                summary.partial = true;
                continue;
            };
            if codex && record.kind == "event_msg" {
                let Some(counts) = record.payload.filter(|p| p.kind == "token_count")
                    .and_then(|p| p.info?.total_token_usage) else { continue };
                // These are cumulative, including repeated token_count events.
                if let Some(usage) = Usage::from_counts(counts, true) {
                    latest = Some(usage);
                    found = true;
                } else { summary.partial = true; }
            } else if !codex && record.kind == "assistant" {
                let Some(msg) = record.message else { continue };
                let Some(counts) = msg.usage else { continue };
                if msg.id.is_empty() || msg.id.len() > 256
                    || (self.messages.len() >= ID_LIMIT && !self.messages.contains_key(&msg.id)) {
                    summary.partial = true;
                    continue;
                }
                if let Some(usage) = Usage::from_counts(counts, false) {
                    // Streaming assistant blocks often repeat a message ID.
                    self.messages.insert(msg.id, usage);
                    found = true;
                } else { summary.partial = true; }
            }
        }
        if let Some(usage) = latest { summary.usage.add(usage); }
        if found { summary.files += 1; } else { summary.skipped += 1; }
        Ok(())
    }

    fn finish(mut self) -> Report {
        for usage in self.messages.into_values() { self.report.claude.usage.add(usage); }
        self.report
    }
}

fn inspect(path: &Path, id: &str, policy: &Exclusions, budget: &mut u64, codex: bool, totals: &mut Totals) -> io::Result<()> {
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
    let limit = if codex { CODEX_TAIL } else { *budget };
    let bytes = actual.len().min(limit).min(*budget);
    *budget -= bytes;
    let start = actual.len() - bytes;
    if start > 0 {
        file.seek(SeekFrom::Start(start - 1))?;
        if !codex { totals.report.claude.partial = true; }
    }
    let mut reader = BufReader::new(file.take(bytes + u64::from(start > 0)));
    if start > 0 { reader.skip_until(b'\n')?; }
    totals.lines(reader, codex)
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

fn review(db: &Connection, policy: &Exclusions, owners: &BTreeMap<PathBuf,String>) -> rusqlite::Result<Report> {
    let roots = scan_roots(owners);
    let mut totals = Totals::default();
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
            || inspect(path, &identity, policy, remaining, codex, &mut totals).is_err() {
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
        let mut report = review(&db, &policy, &scan.ai_root_owners).map_err(|_| UNAVAILABLE)?;
        report.scanned_at_ms = scan.scanned_at_ms;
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
