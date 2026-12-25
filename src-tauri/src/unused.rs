//! Conservative, offline review of direct JavaScript dependencies.
use crate::disk_usage::{directory, protected};
use roomit_core::Exclusions;
use serde::Serialize;
use serde_json::Value;
use std::{collections::BTreeMap, fs, io::Read, path::Path};

const FILE_LIMIT: u64 = 2 * 1024 * 1024;
const TOTAL_LIMIT: u64 = 96 * 1024 * 1024;
const ENTRY_LIMIT: usize = 80_000;

#[derive(Serialize)]
pub(crate) struct Candidate {
    pub name: String,
    pub section: &'static str,
}

#[derive(Default, Serialize)]
pub(crate) struct Report {
    pub candidates: Vec<Candidate>,
    pub checked: usize,
    pub files: usize,
    pub skipped: usize,
    pub partial: bool,
}

type Pending = BTreeMap<String, &'static str>;

fn text(path: &Path, budget: &mut u64) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    let limit = FILE_LIMIT.min(*budget);
    if protected(&meta) || !meta.is_file() || meta.len() > limit { return None; }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x00200000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let file = options.open(path).ok()?;
    let opened = file.metadata().ok()?;
    if !opened.is_file() || protected(&opened) { return None; }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).ok()?;
    *budget = budget.saturating_sub(bytes.len() as u64);
    if bytes.len() as u64 > limit { return None; }
    String::from_utf8(bytes).ok()
}

fn eligible(name: &str, manifest: &Value) -> bool {
    // These packages can be loaded by convention or required by a consumer.
    !name.starts_with("@types/")
        && !name.contains("eslint-plugin")
        && !name.contains("eslint-config")
        && !name.contains("babel-plugin")
        && !name.contains("babel-preset")
        && !name.starts_with("@babel/")
        && !matches!(name, "typescript" | "react" | "react-dom" | "vue" | "svelte" | "sass" | "postcss" | "tslib")
        && manifest["peerDependencies"].get(name).is_none()
        && manifest["optionalDependencies"].get(name).is_none()
}

fn valid_name(name: &str) -> bool {
    let part = |s: &str| !s.is_empty() && !s.starts_with('.')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._~-".contains(&b));
    name.len() <= 214 && match name.strip_prefix('@') {
        Some(rest) => rest.split_once('/').is_some_and(|(scope, module)| part(scope) && part(module)),
        None => part(name),
    }
}

// Consider a complete module specifier or a subpath of an unscoped/scoped package.
fn reference(pending: &mut Pending, literal: &str) {
    let mut parts = literal.trim_start_matches('~').split('/');
    let first = parts.next().unwrap_or_default();
    if first.starts_with('@') {
        if let Some(second) = parts.next() {
            let specifier = literal.trim_start_matches('~');
            pending.remove(&specifier[..first.len() + 1 + second.len()]);
        }
    } else {
        pending.remove(first);
    }
}

fn commands(pending: &mut Pending, script: &str) {
    for token in script.split(|c: char| c.is_whitespace() || ";&|()=,\"'".contains(c)) {
        let command = token.strip_prefix("./node_modules/.bin/").unwrap_or(token);
        reference(pending, command);
        let package = match command {
            "tauri" => "@tauri-apps/cli",
            "ng" => "@angular/cli",
            "nest" => "@nestjs/cli",
            "vue-cli-service" => "@vue/cli-service",
            "playwright" => "@playwright/test",
            "svelte-kit" => "@sveltejs/kit",
            "biome" => "@biomejs/biome",
            _ => continue,
        };
        pending.remove(package);
    }
}

// Collect quoted specifiers in imports, re-exports, require, dynamic imports
// and plugin lists. Incidental matching strings suppress candidates by design.
fn references(pending: &mut Pending, source: &str) {
    let bytes = source.as_bytes();
    let mut i = 0;
    while i < bytes.len() && !pending.is_empty() {
        match bytes[i] {
            b'/' if bytes.get(i+1) == Some(&b'/') => {
                i += source[i..].find('\n').unwrap_or(bytes.len() - i);
            }
            b'/' if bytes.get(i+1) == Some(&b'*') => {
                i += 2;
                i += source[i..].find("*/").map_or(bytes.len() - i, |n| n+2);
            }
            quote @ (b'\'' | b'"' | b'`') => {
                i += 1;
                let start = i;
                while i < bytes.len() && bytes[i] != quote {
                    if bytes[i] == b'\n' && quote != b'`' { break; }
                    if bytes[i] == b'\\' { i += 1; }
                    i += 1;
                }
                if bytes.get(i) == Some(&quote) { reference(pending, &source[start..i]); }
                i += 1;
            }
            _ => i += 1,
        }
    }
}

fn manifest_references(pending: &mut Pending, manifest: &Value) {
    for (key, value) in manifest.as_object().into_iter().flatten() {
        match key.as_str() {
            "scripts" => {
                for command in value.as_object().into_iter().flatten().filter_map(|(_, v)| v.as_str()) {
                    commands(pending, command);
                }
            }
            "dependencies" | "devDependencies" | "name" | "version" | "description" | "overrides" | "resolutions" => {}
            _ => references(pending, &value.to_string()),
        }
    }
}

fn source_file(name: &str) -> bool {
    matches!(name.rsplit('.').next(), Some("js"|"ts"|"jsx"|"tsx"|"mjs"|"cjs"|"mts"|"cts"|"vue"|"svelte"|"astro"|"mdx"|"css"|"scss"|"sass"|"less"))
        || name.ends_with(".config.json") || name.starts_with("tsconfig.") && name.ends_with(".json")
        || matches!(name, ".eslintrc"|".eslintrc.json"|".babelrc"|".prettierrc"|"jsconfig.json"|".postcssrc")
}

pub(crate) fn analyze(root: &Path, policy: &Exclusions) -> Result<Report, String> {
    let file = root.join("package.json");
    if !directory(root, policy, &mut 0) || policy.contains(&file) {
        return Err("Choose a local project without links, outside your exclusions.".into());
    }
    let mut budget = TOTAL_LIMIT;
    let raw = text(&file, &mut budget).ok_or("Choose a readable package.json up to 2 MiB without links.")?;
    let manifest: Value = serde_json::from_str(raw.trim_start_matches('\u{feff}'))
        .ok().filter(Value::is_object).ok_or("Invalid package.json.")?;
    let mut report = Report::default();
    let mut pending = Pending::new();
    for section in ["dependencies", "devDependencies"] {
        let Some(entries) = manifest.get(section) else { continue; };
        for (name, spec) in entries.as_object().ok_or("Invalid dependency list in package.json.")? {
            if !valid_name(name) || !spec.is_string() { report.skipped += 1; continue; }
            if eligible(name, &manifest) {
                pending.entry(name.clone()).or_insert(section);
            }
        }
    }
    report.checked = pending.len();
    manifest_references(&mut pending, &manifest);

    let mut stack = vec![(root.to_owned(), 0)];
    let mut count = 0;
    'folders: while let Some((folder, depth)) = stack.pop() {
        if pending.is_empty() { break; }
        if depth > 40 || !directory(&folder, policy, &mut 0) { report.skipped += 1; continue; }
        let Ok(children) = fs::read_dir(folder) else { report.skipped += 1; continue; };
        for child in children {
            if pending.is_empty() { break 'folders; }
            if count >= ENTRY_LIMIT || budget == 0 { report.skipped += 1; break 'folders; }
            count += 1;
            let Ok(child) = child else { report.skipped += 1; continue; };
            let path = child.path();
            let name = child.file_name().to_string_lossy().to_ascii_lowercase();
            if matches!(name.as_str(), "node_modules" | ".git" | ".yarn" | ".pnpm-store" | "dist" | "build" | "target" | "coverage" | ".next" | ".nuxt" | ".cache" | "vendor" | "pods" | "venv" | ".venv" | ".turbo") || path == file { continue; }
            if policy.contains(&path) { report.skipped += 1; continue; }
            let Ok(meta) = child.metadata() else { report.skipped += 1; continue; };
            if protected(&meta) { report.skipped += 1; continue; }
            if meta.is_dir() {
                stack.push((path, depth+1));
            } else if source_file(&name) || name == "package.json" {
                let Some(source) = text(&path, &mut budget) else { report.skipped += 1; continue; };
                if name == "package.json" {
                    if let Ok(nested) = serde_json::from_str::<Value>(source.trim_start_matches('\u{feff}')) {
                        manifest_references(&mut pending, &nested);
                    } else { report.skipped += 1; }
                } else {
                    references(&mut pending, &source);
                    report.files += 1;
                }
            }
        }
    }
    report.partial = report.skipped > 0 || (report.files == 0 && !pending.is_empty());
    if report.files > 0 {
        report.candidates = pending.into_iter().map(|(name, section)| Candidate{name, section}).collect();
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> tempfile::TempDir {
        let repo = tempfile::tempdir().unwrap();
        fs::write(repo.path().join("package.json"),r#"{
          "dependencies":{"used":"1","@scope/n":"1","lazy":"1","common":"1","wrong":"1","unused":"1","implicit":"1","peer":"1"},
          "devDependencies":{"vite":"1","@tauri-apps/cli":"1","@types/node":"1","dev-unused":"1"},
          "scripts":{"build":"vite build && tauri build"},
          "peerDependencies":{"peer":"1"}
        }"#).unwrap();
        repo
    }

    #[test]
    fn detects_literals_and_excludes_implicit_packages_without_a_lockfile() {
        let repo = fixture();
        let canonical = dunce::canonicalize(repo.path()).unwrap();
        let root = canonical.as_path();
        fs::write(root.join("index.tsx"),r#"
          import type { X } from "used";
          export * from '@scope/n/foo';
          const x = import(`lazy`);
          const y = require("common/test");
          // import "wrong";
          /* require('unused') */
          import 'wrong-package';"#).unwrap();
        fs::write(root.join("vite.config.ts"),"export default { plugins: ['implicit'] }").unwrap();
        let report = analyze(root,&Exclusions::new(&[],false)).unwrap();
        assert_eq!(report.files,2);
        assert!(!report.partial);
        assert_eq!(report.candidates.iter().map(|c|c.name.as_str()).collect::<Vec<_>>(),["dev-unused","unused","wrong"]);
        assert_eq!(report.candidates[0].section,"devDependencies");
        let serialized = serde_json::to_string(&report).unwrap();
        assert!(!serialized.contains("wrong-package") && !serialized.contains("index.tsx"));
    }

    #[test]
    fn excluded_large_or_generated_files_do_not_count_as_evidence() {
        let repo = fixture();
        let canonical = dunce::canonicalize(repo.path()).unwrap();
        let root = canonical.as_path();
        for name in ["dist","node_modules","excluded"] {
            fs::create_dir(root.join(name)).unwrap();
            fs::write(root.join(name).join("index.js"),"import 'unused'").unwrap();
        }
        fs::File::create(root.join("huge.js")).unwrap().set_len(FILE_LIMIT+1).unwrap();
        let policy = Exclusions::new(&[root.join("excluded")],false);
        let empty = analyze(root,&policy).unwrap();
        assert!(empty.partial && empty.candidates.is_empty());
        fs::write(root.join("main.js"),"import 'used'").unwrap();
        let result = analyze(root,&policy).unwrap();
        assert!(result.partial && result.files == 1 && result.candidates.iter().any(|c|c.name=="unused"));
        assert!(analyze(root,&Exclusions::new(&[root.join("package.json")],false)).is_err());
    }
}
