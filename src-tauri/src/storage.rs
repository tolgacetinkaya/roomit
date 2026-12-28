use std::{collections::{BTreeMap, BTreeSet}, path::{Path, PathBuf}};
use roomit_core::{EntryKind, SizedEntry};
use serde::{Deserialize, Serialize};

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bucket {
    #[serde(with = "bytes")]
    pub bytes: u64,
    pub locations: BTreeSet<PathBuf>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rules: BTreeMap<String, u64>,
}

pub(crate) mod bytes {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(value: &u64, s: S) -> Result<S::Ok, S::Error> { s.serialize_str(&value.to_string()) }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
        String::deserialize(d)?.parse().map_err(serde::de::Error::custom)
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolStorage {
    #[serde(default)] pub complete: bool,
    #[serde(skip)] pub covered_roots: BTreeSet<PathBuf>,
    pub categories: BTreeMap<String, Bucket>,
    pub projects: BTreeMap<PathBuf, Bucket>,
}

pub type Breakdown = BTreeMap<String, ToolStorage>;

pub fn category_roots() -> Vec<(PathBuf, String)> {
    let Some(home) = crate::computer::user_home() else { return Vec::new() };
    crate::inventory::catalog().iter().filter(|t| matches!(t.id.as_str(), "codex" | "claude-code" | "gemini"))
        .flat_map(|tool| crate::inventory::data_candidates(tool, &home).into_iter()
            .filter_map(|p| dunce::canonicalize(p).ok()).map(|p| (p, tool.id.clone())))
        .collect()
}

fn classify(tool: &str, root: &Path, relative: &Path, path: &Path) -> (&'static str, &'static str) {
    let first = relative.iter().next().and_then(|p| p.to_str()).unwrap_or("");
    let file = relative.file_name().and_then(|p| p.to_str()).unwrap_or("");
    if session_file(tool, relative) {
        return ("chats", "sessions");
    }
    if matches!(tool, "codex" | "claude-code") && relative == Path::new("history.jsonl") {
        return ("chats", "history");
    }
    // Model weights can live inside cache folders. Prefer specific evidence.
    if crate::models::candidate(path) {
        return ("models", if path.extension().is_some() { "modelFile" } else { "modelBlob" });
    }
    if matches!((tool, relative.to_str()),
        ("codex", Some("config.toml")) |
        ("claude-code" | "gemini", Some("settings.json")) |
        ("opencode", Some("opencode.json" | "opencode.jsonc"))) {
        return ("settings", "settingsFile");
    }
    if tool == "codex" && relative == Path::new(file) && file.starts_with("logs_")
        && (file.ends_with(".sqlite") || file.ends_with(".sqlite-wal") || file.ends_with(".sqlite-shm")) {
        return ("logs", "logDatabase");
    }
    if file.ends_with(".log") { return ("logs", "logFile"); }
    if root.ends_with("Library/Logs/com.openai.codex") {
        return ("logs", "logRoot");
    }
    let in_folder = relative.iter().nth(1).is_some();
    if in_folder && matches!(first, "log" | "logs" | "Logs" | "debug") {
        return ("logs", "logFolder");
    }
    if in_folder && (matches!(first, "cache" | "caches" | ".cache" | "Cache" | "Caches" | "GPUCache" | "Code Cache")
        || relative.parent().is_some_and(|parent| parent.starts_with("plugins/cache"))) {
        return ("cache", "cacheFolder");
    }
    if root.ends_with("Library/Caches/Codex") || root.ends_with("Library/Caches/com.openai.chat")
        || root.ends_with(".cache/opencode") || root.ends_with(".cache/lm-studio") {
        return ("cache", "cacheRoot");
    }
    ("other", "unmatched")
}

pub(crate) fn session_file(tool: &str, relative: &Path) -> bool {
    let mut parts = relative.iter().filter_map(|p| p.to_str());
    let Some(first) = parts.next() else {return false};
    let Some(file) = relative.file_name().and_then(|p|p.to_str()) else {return false};
    match tool {
        "codex" => matches!(first,"sessions"|"archived_sessions") &&
            (file.ends_with(".jsonl") || file.ends_with(".jsonl.zst")),
        "claude-code" if first=="projects" && file.ends_with(".jsonl") =>
            parts.next().is_some() && matches!((parts.next(),parts.next(),parts.next(),parts.next()),
                (Some(_),None,None,None) | (Some(_),Some("subagents"),Some(_),None)),
        "gemini" if first=="tmp" => parts.next().is_some() && parts.next()==Some("chats") &&
            parts.next()==Some(file) && parts.next().is_none() && file.starts_with("session-") &&
            (file.ends_with(".json") || file.ends_with(".jsonl")),
        _ => false,
    }
}

/// Capture session identities separately from category totals.
pub fn record(data: &mut Breakdown, roots: &[(PathBuf, String)], entry: &SizedEntry) -> bool {
    let path = Path::new(&entry.path);
    for (root, tool) in roots {
        let Ok(relative) = path.strip_prefix(root) else { continue };
        let info = data.entry(tool.clone()).or_default();
        if entry.kind != EntryKind::File {
            if relative.as_os_str().is_empty() && entry.size_complete {info.covered_roots.insert(root.clone());}
            break;
        }
        let (category, rule) = classify(tool, root, relative, path);
        let bucket = info.categories.entry(category.into()).or_default();
        bucket.bytes += entry.logical_bytes;
        if let Some(count) = bucket.rules.get_mut(rule) {
            *count += 1;
        } else {
            bucket.rules.insert(rule.into(), 1);
        }
        // Reveal a stable top-level folder, even when it contains millions of files.
        let location = if matches!(rule, "unmatched" | "cacheRoot" | "logRoot")
            || (matches!(category, "models" | "logs") && relative.iter().nth(1).is_none()) {
            root.clone()
        } else if relative.starts_with("plugins/cache") { root.join("plugins/cache") }
        else { root.join(relative.iter().next().unwrap()) };
        bucket.locations.insert(location);
        if rule == "sessions" && tool == "claude-code" {
            let project: PathBuf = relative.iter().take(2).collect();
            info.projects.entry(root.join(project)).or_default().bytes += entry.logical_bytes;
        }
        return rule == "sessions";
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rules_only_use_names_and_session_layouts() {
        let blob = format!("models/blobs/sha256-{}", "a".repeat(64));
        for (tool, file, expected) in [
            ("ollama", blob.as_str(), ("models", "modelBlob")),
            ("ollama", "models/blobs/sha256-bad", ("other", "unmatched")),
            ("lmstudio", "Cache/a.GGUF", ("models", "modelFile")),
            ("codex", "archived_sessions/a.jsonl.zst", ("chats", "sessions")),
            ("gemini", "tmp/a/chats/session-b.json", ("chats", "sessions")),
            ("claude-code", "projects/a/b/subagents/c.jsonl", ("chats", "sessions")),
            ("codex", "history.jsonl", ("chats", "history")),
            ("codex", "auth.json", ("other", "unmatched")),
            ("codex", "config.toml", ("settings", "settingsFile")),
            ("codex", "project/config.toml", ("other", "unmatched")),
            ("gemini", "settings.json", ("settings", "settingsFile")),
            ("opencode", "opencode.jsonc", ("settings", "settingsFile")),
            ("opencode", "opencode.db", ("other", "unmatched")),
            ("cursor", "GPUCache/data", ("cache", "cacheFolder")),
            ("codex", "logs_2.sqlite-wal", ("logs", "logDatabase")),
        ] {
            assert_eq!(classify(tool, Path::new("/test"), Path::new(file), Path::new(file)), expected, "{file}");
        }
        for (folder, category) in [("Library/Caches/com.openai.chat", "cache"), ("Library/Logs/com.openai.codex", "logs")] {
            let root = Path::new(folder);
            assert_eq!(classify("codex", root, Path::new("data"), &root.join("data")).0, category);
        }
        let old: Bucket = serde_json::from_str(r#"{"bytes":"5","locations":[]}"#).unwrap();
        assert!(old.rules.is_empty());
    }
    #[test]
    fn classifies_by_location_and_counts_each_file_once() {
        let root = PathBuf::from("/test/.claude");
        let roots = vec![(root.clone(), "claude-code".into())];
        let mut data = Breakdown::new();
        for path in ["projects/demo/thread.jsonl", "projects/demo/tool-results/image.png", "debug/run.txt", "plugins/cache/file", "settings.json"] {
            record(&mut data, &roots, &SizedEntry { allocated_bytes: None,  path: root.join(path).to_string_lossy().into_owned(), kind: EntryKind::File, logical_bytes: 9, size_complete: true });
        }
        let info = &data["claude-code"];
        assert_eq!(info.categories["other"].bytes, 9);
        assert_eq!(info.categories["settings"].rules["settingsFile"], 1);
        assert_eq!(info.projects[&root.join("projects/demo")].bytes, 9);
        assert_eq!(info.categories.values().map(|v| v.bytes).sum::<u64>(), 45);
        assert_eq!(info.categories["chats"].rules["sessions"], 1);
    }
}
