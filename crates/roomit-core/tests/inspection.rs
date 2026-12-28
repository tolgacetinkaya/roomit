use roomit_core::{Category, Disposition, EntryKind, ScanOptions, ScanStatus, inspect_workspace, scan_workspace};
use std::{fs, path::Path, sync::atomic::{AtomicBool, Ordering}, time::Duration};
use tempfile::tempdir;

fn file(root: &Path, relative: &str, bytes: usize) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![b'x'; bytes]).unwrap();
}

#[test]
fn sizes_nested_files_and_empty_directories_in_one_tree() {
    let fixture = tempdir().unwrap();
    file(fixture.path(), "a/one.txt", 7);
    file(fixture.path(), "a/b/two.txt", 11);
    file(fixture.path(), "zero.txt", 0);
    fs::create_dir(fixture.path().join("empty")).unwrap();
    let report = inspect_workspace(fixture.path()).unwrap();
    assert_eq!(report.scope, "recursive");
    assert_eq!(report.status, ScanStatus::Completed);
    assert!(report.total_size_complete);
    assert_eq!(report.stats.total_logical_bytes, 18);
    assert_eq!(report.stats.files_scanned, 3);
    assert_eq!(report.stats.directories_scanned, 4);
    let a = report.largest_entries.iter().find(|e| e.path.ends_with("a") && e.kind == EntryKind::Directory).unwrap();
    assert_eq!(a.logical_bytes, 18);
    let empty = report.largest_entries.iter().find(|e| e.path.ends_with("empty")).unwrap();
    assert_eq!(empty.logical_bytes, 0);
    assert_eq!(fs::read(fixture.path().join("a/one.txt")).unwrap(), vec![b'x'; 7]);
}

#[test]
fn requires_project_evidence_and_keeps_source_untouched() {
    let fixture = tempdir().unwrap();
    file(fixture.path(), "bin/output.dll", 12);
    file(fixture.path(), "source.cs", 9);
    assert!(inspect_workspace(fixture.path()).unwrap().findings.is_empty());
    file(fixture.path(), "App.csproj", 4);
    let report = inspect_workspace(fixture.path()).unwrap();
    assert_eq!(report.projects[0].ecosystems, [".NET"]);
    assert_eq!(report.findings.len(), 1);
    assert_eq!(report.findings[0].category, Category::BuildOutput);
    assert_eq!(report.findings[0].disposition, Disposition::ReviewRequired);
    assert_eq!(report.findings[0].logical_bytes, 12);
    assert_eq!(report.stats.total_logical_bytes, 25);
    assert_eq!(fs::read(fixture.path().join("source.cs")).unwrap(), vec![b'x'; 9]);
}

#[test]
fn discovers_nested_projects_in_multiple_ecosystems() {
    let fixture = tempdir().unwrap();
    for (marker, output) in [
        ("dotnet/App.csproj", "dotnet/obj/build.bin"),
        ("node/package.json", "node/node_modules/lib/index.js"),
        ("python/pyproject.toml", "python/src/__pycache__/file.pyc"),
        ("rust/Cargo.toml", "rust/target/debug/app"),
        ("java/build.gradle.kts", "java/build/classes/main.class"),
    ] { file(fixture.path(), marker, 1); file(fixture.path(), output, 20); }
    let report = inspect_workspace(fixture.path()).unwrap();
    assert_eq!(report.projects.len(), 5);
    assert_eq!(report.findings.len(), 5);
    assert_eq!(report.stats.total_logical_bytes, 105);
    assert_eq!(report.stats.recognized_logical_bytes, 100);
    assert!(report.findings.iter().all(|f| f.logical_bytes == 20 && f.size_complete));
}

#[test]
fn ai_directories_settings_and_models_remain_protected_and_are_not_double_counted() {
    let fixture = tempdir().unwrap();
    for (path, bytes) in [
        ("project/.codex/sessions/one.jsonl", 13),
        ("project/.claude/settings.json", 7),
        ("project/.cursor/rules/project.mdc", 11),
        ("project/.ollama/models/blobs/model", 23),
        ("project/AGENTS.md", 5),
        ("project/.env.local", 3),
        ("project/.github/copilot-instructions.md", 2),
    ] { file(fixture.path(), path, bytes); }
    let report = inspect_workspace(fixture.path()).unwrap();
    assert_eq!(report.stats.total_logical_bytes, 64);
    assert_eq!(report.stats.recognized_logical_bytes, 64);
    assert!(report.findings.iter().all(|f| f.disposition == Disposition::Protected));
    assert!(report.findings.iter().any(|f| f.category == Category::AiModels && f.logical_bytes == 23));
    assert!(report.findings.iter().any(|f| f.tool == "Codex" && f.logical_bytes == 13));
    assert!(report.findings.iter().any(|f| f.tool == "GitHub Copilot"));
    assert!(report.findings.iter().map(|f| f.logical_bytes).sum::<u64>() > 64);
    assert_eq!(fs::read(fixture.path().join("project/.codex/sessions/one.jsonl")).unwrap(), vec![b'x'; 13]);
}

#[test]
fn selected_ai_root_is_recognized_and_sized() {
    let fixture = tempdir().unwrap();
    file(fixture.path(), ".codex/sessions/data.jsonl", 19);
    let report = inspect_workspace(&fixture.path().join(".codex")).unwrap();
    assert_eq!(report.findings[0].tool, "Codex");
    assert_eq!(report.findings[0].logical_bytes, 19);
    assert_eq!(report.stats.recognized_logical_bytes, 19);
}

#[test]
fn dependencies_and_ai_internals_do_not_create_fake_projects() {
    let fixture = tempdir().unwrap();
    file(fixture.path(), "package.json", 1);
    file(fixture.path(), "node_modules/library/package.json", 2);
    file(fixture.path(), "node_modules/library/AGENTS.md", 3);
    file(fixture.path(), "node_modules/library/node_modules/inner/file", 4);
    file(fixture.path(), ".claude/example/package.json", 5);
    file(fixture.path(), ".claude/example/node_modules/file", 6);
    let report = inspect_workspace(fixture.path()).unwrap();
    assert_eq!(report.projects.len(), 1);
    assert_eq!(report.findings.len(), 2);
    assert_eq!(report.stats.total_logical_bytes, 21);
    assert_eq!(report.stats.recognized_logical_bytes, 20);
}

#[test]
fn a_directory_named_like_a_project_marker_is_not_evidence() {
    let fixture = tempdir().unwrap();
    fs::create_dir_all(fixture.path().join("package.json")).unwrap();
    file(fixture.path(), "node_modules/lib", 9);
    let report = inspect_workspace(fixture.path()).unwrap();
    assert!(report.projects.is_empty());
    assert!(report.findings.is_empty());
    assert_eq!(report.stats.total_logical_bytes, 9);
}

#[test]
fn detects_git_only_projects_and_worktree_markers_within_scan_scope() {
    let fixture = tempdir().unwrap();
    let root = fixture.path();
    file(root, "plain/.git/HEAD", 24);
    file(root, "plain/.git/objects/fake/package.json", 1);
    file(root, "plain/README.md", 2);
    file(root, "plain/node_modules/fake/.git/HEAD", 10);
    file(root, "worktree/README.md", 3);
    fs::write(root.join("worktree/.git"), "gitdir: ../plain/.git/worktrees/worktree\n").unwrap();
    fs::create_dir_all(root.join("empty-marker/.git")).unwrap();
    file(root, "excluded/.git/HEAD", 12);
    let options = ScanOptions { excluded_paths: vec![root.join("excluded/.git")], ..Default::default() };
    let report = scan_workspace(root, options, &AtomicBool::new(false), |_| {}).unwrap();
    let projects: Vec<_> = report.projects.iter().map(|p| {
        assert_eq!(p.ecosystems, ["Git"]);
        Path::new(&p.path).file_name().unwrap().to_str().unwrap()
    }).collect();
    assert_eq!(projects, ["plain", "worktree"]);
}

#[test]
fn file_activity_respects_project_boundaries_and_missing_source_evidence() {
    let fixture = tempdir().unwrap();
    let root = fixture.path();
    for (path, seconds) in [("package.json", 1_700_000_000), ("src/main.js", 1_701_000_000),
        ("node_modules/lib/index.js", 1_703_000_000), ("dist/output.js", 1_703_000_001),
        ("nested/package.json", 1_703_000_002), (".git/HEAD", 1_703_000_003)] {
        file(root, path, 1);
        let modified = std::time::UNIX_EPOCH + Duration::from_secs(seconds);
        fs::File::options().write(true).open(root.join(path)).unwrap().set_modified(modified).unwrap();
    }
    let scan = |excluded_paths| scan_workspace(root, ScanOptions { excluded_paths, ..Default::default() },
        &AtomicBool::new(false), |_| {}).unwrap();
    for exclusions in [vec![], vec![root.join("node_modules"), root.join("dist"), root.join(".git/HEAD")]] {
        let report = scan(exclusions);
        let project = &report.projects[0];
        assert_eq!(project.last_file_change_time, Some(1_701_000_000));
        assert!(project.file_activity_complete);
        assert_eq!(project.directory_created_time, fs::metadata(root).unwrap().created().ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()));
        assert_eq!(report.projects[1].last_file_change_time, Some(1_703_000_002));
    }
    let report = scan(vec![root.join("src")]);
    assert!(!report.projects[0].file_activity_complete);
    assert!(report.projects[1].file_activity_complete);
    let old: roomit_core::Project = serde_json::from_value(serde_json::json!({"path":"p","ecosystems":["Rust"]})).unwrap();
    assert!(!old.file_activity_complete);
    assert!(old.last_file_change_time.is_none() && old.directory_created_time.is_none());
}

#[test]
fn entries_limit_returns_explicit_partial_totals() {
    let fixture = tempdir().unwrap();
    for i in 0..10 { file(fixture.path(), &format!("{i}.txt"), 2); }
    let options = ScanOptions { max_entries: Some(3), ..Default::default() };
    let report = scan_workspace(fixture.path(), options, &AtomicBool::new(false), |_| {}).unwrap();
    assert_eq!(report.status, ScanStatus::Limited);
    assert!(!report.total_size_complete);
    assert_eq!(report.stats.entries_seen, 3);
    assert_eq!(report.stats.total_logical_bytes, 6);
    assert!(!report.warnings.is_empty());
}

#[test]
fn a_queued_directory_disappearing_does_not_abort_other_subtrees() {
    let fixture = tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    file(&root, "trigger.txt", 1);
    fs::create_dir(root.join("a-gone")).unwrap();
    file(&root, "b-stays/data", 7);
    let mut removed = false;
    let options = ScanOptions { progress_interval: Duration::ZERO, ..Default::default() };
    let report = scan_workspace(&root, options, &AtomicBool::new(false), |progress| {
        if progress.stats.files_scanned == 1 && progress.current_path.ends_with(root.file_name().unwrap().to_str().unwrap()) && !removed {
            fs::remove_dir(root.join("a-gone")).unwrap();
            removed = true;
        }
    }).unwrap();
    assert!(removed);
    assert_eq!(report.stats.read_errors.as_ref().unwrap().not_found, 1);
    assert_eq!(report.stats.errors, 1);
    assert_eq!(report.stats.total_logical_bytes, 8);
    assert!(!report.total_size_complete);
    assert!(report.largest_entries.iter().any(|entry| entry.path.ends_with("a-gone") && !entry.size_complete));
    assert!(report.largest_entries.iter().any(|entry| entry.path.ends_with("b-stays") && entry.logical_bytes == 7));
}

#[test]
fn depth_limit_marks_ancestor_sizes_partial_and_keeps_scanning_siblings() {
    let fixture = tempdir().unwrap();
    file(fixture.path(), "a/deep/file", 20);
    file(fixture.path(), "b/file", 7);
    let options = ScanOptions { max_depth: Some(1), ..Default::default() };
    let report = scan_workspace(fixture.path(), options, &AtomicBool::new(false), |_| {}).unwrap();
    assert_eq!(report.status, ScanStatus::Limited);
    assert!(!report.total_size_complete);
    assert_eq!(report.stats.total_logical_bytes, 7);
    assert!(report.largest_entries.iter().any(|e| e.path.ends_with("deep") && !e.size_complete));
    assert!(report.largest_entries.iter().any(|e| e.path.ends_with("b") && e.logical_bytes == 7 && e.size_complete));
}

#[test]
fn cancellation_returns_measured_bytes_and_a_final_progress_event() {
    let fixture = tempdir().unwrap();
    for i in 0..20 { file(fixture.path(), &format!("{i}.txt"), 3); }
    let cancel = AtomicBool::new(false);
    let mut events = Vec::new();
    let options = ScanOptions { progress_interval: Duration::ZERO, ..Default::default() };
    let report = scan_workspace(fixture.path(), options, &cancel, |progress| {
        events.push(progress.clone());
        if progress.stats.files_scanned >= 5 { cancel.store(true, Ordering::Relaxed); }
    }).unwrap();
    assert_eq!(report.status, ScanStatus::Cancelled);
    assert!(!report.total_size_complete);
    assert_eq!(report.stats.files_scanned, 5);
    assert_eq!(report.stats.total_logical_bytes, 15);
    assert!(!events[0].finished);
    assert!(events.last().unwrap().finished);
    assert_eq!(events.last().unwrap().stats.total_logical_bytes, 15);
}

#[test]
fn already_cancelled_scan_does_not_walk() {
    let fixture = tempdir().unwrap();
    file(fixture.path(), "file", 5);
    let report = scan_workspace(fixture.path(), ScanOptions::default(), &AtomicBool::new(true), |_| {}).unwrap();
    assert_eq!(report.status, ScanStatus::Cancelled);
    assert_eq!(report.stats.files_scanned, 0);
    assert_eq!(report.stats.directories_scanned, 0);
    assert!(!report.total_size_complete);
}

#[test]
fn capped_result_lists_do_not_change_scan_totals() {
    let fixture = tempdir().unwrap();
    for (name, size) in [(".env.a", 3), (".env.b", 5), (".env.c", 7)] { file(fixture.path(), name, size); }
    let options = ScanOptions { max_findings: 1, max_largest_entries: 2, ..Default::default() };
    let report = scan_workspace(fixture.path(), options, &AtomicBool::new(false), |_| {}).unwrap();
    assert_eq!(report.status, ScanStatus::Completed);
    assert!(report.total_size_complete);
    assert!(report.results_truncated);
    assert_eq!(report.stats.findings_found, 3);
    assert_eq!(report.findings.len(), 1);
    assert_eq!(report.stats.total_logical_bytes, 15);
    assert_eq!(report.stats.recognized_logical_bytes, 15);
    assert_eq!(report.largest_entries.len(), 2);
    assert_eq!(report.largest_entries[0].logical_bytes, 7);
    assert_eq!(report.largest_entries[1].logical_bytes, 5);
}

#[test]
fn hardlinks_count_logical_lengths_per_path_not_physical_space() {
    let fixture = tempdir().unwrap();
    file(fixture.path(), "one", 9);
    fs::hard_link(fixture.path().join("one"), fixture.path().join("two")).unwrap();
    let report = inspect_workspace(fixture.path()).unwrap();
    assert_eq!(report.stats.files_scanned, 2);
    assert_eq!(report.stats.total_logical_bytes, 18);
    let first = fixture.path().join("one");
    let disk = roomit_core::measure_file(&first, &fs::metadata(&first).unwrap(), &mut Default::default(), true)
        .unwrap().unwrap().1.unwrap();
    assert_eq!(report.stats.total_allocated_bytes, Some(disk));
    assert_eq!(report.roots[0].allocated_bytes, Some(disk));
}

#[test]
fn report_serialization_matches_the_frontend_contract() {
    let fixture = tempdir().unwrap();
    file(fixture.path(), "CLAUDE.md", 4);
    let value = serde_json::to_value(inspect_workspace(fixture.path()).unwrap()).unwrap();
    assert_eq!(value["scope"], "recursive");
    assert_eq!(value["status"], "completed");
    assert_eq!(value["totalSizeComplete"], true);
    assert_eq!(value["stats"]["totalLogicalBytes"], "4");
    assert_eq!(value["findings"][0]["logicalBytes"], "4");
    assert_eq!(value["findings"][0]["category"], "aiSettings");
    assert_eq!(value["findings"][0]["kind"], "file");
    assert_eq!(value["findings"][0]["sizeComplete"], true);
    assert!(value["largestEntries"].is_array());



}

#[test]
fn rejects_relative_missing_and_file_roots() {
    assert!(inspect_workspace(Path::new(".")).is_err());
    let fixture = tempdir().unwrap();
    file(fixture.path(), "file", 0);
    assert!(inspect_workspace(&fixture.path().join("file")).is_err());
    assert!(inspect_workspace(&fixture.path().join("missing")).is_err());
    let options = ScanOptions { max_entries: Some(0), ..Default::default() };
    assert!(scan_workspace(fixture.path(), options, &AtomicBool::new(false), |_| {}).is_err());
}

#[cfg(windows)]
#[test]
fn junctions_and_cycles_are_skipped_and_warnings_are_bounded() {
    use std::process::Command;
    let fixture = tempdir().unwrap();
    let outside = tempdir().unwrap();
    file(outside.path(), "private", 100);
    for name in ["a", "b", "loop"] {
        let target = if name == "loop" { fixture.path() } else { outside.path() };
        let output = Command::new("cmd").args(["/c", "mklink", "/J"])
            .arg(fixture.path().join(name)).arg(target).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    }
    let options = ScanOptions { max_warnings: 1, ..Default::default() };
    let report = scan_workspace(fixture.path(), options, &AtomicBool::new(false), |_| {}).unwrap();
    assert_eq!(report.stats.skipped_links, 3);
    assert_eq!(report.stats.total_logical_bytes, 0);
    assert_eq!(report.warnings.len(), 1);
    assert_eq!(report.warnings_omitted, 2);
    assert!(!report.total_size_complete);
    assert!(inspect_workspace(&fixture.path().join("a")).is_err());
    for name in ["a", "b", "loop"] { fs::remove_dir(fixture.path().join(name)).unwrap(); }
    assert!(outside.path().join("private").is_file());
}

#[cfg(unix)]
#[test]
fn symbolic_links_and_cycles_are_skipped_and_markers_are_not_followed() {
    use std::os::unix::fs::symlink;
    let fixture = tempdir().unwrap();
    let outside = tempdir().unwrap();
    file(outside.path(), "package.json", 100);
    symlink(outside.path().join("package.json"), fixture.path().join("package.json")).unwrap();
    symlink(fixture.path(), fixture.path().join("loop")).unwrap();
    symlink(outside.path(), fixture.path().join("outside")).unwrap();
    fs::create_dir(fixture.path().join("node_modules")).unwrap();
    let options = ScanOptions { max_warnings: 1, ..Default::default() };
    let report = scan_workspace(fixture.path(), options, &AtomicBool::new(false), |_| {}).unwrap();
    assert!(report.projects.is_empty());
    assert!(report.findings.is_empty());
    assert_eq!(report.stats.total_logical_bytes, 0);
    assert_eq!(report.stats.skipped_links, 3);
    assert_eq!(report.warnings_omitted, 2);
    assert!(!report.total_size_complete);
    assert!(inspect_workspace(&fixture.path().join("outside")).is_err());
}

#[test]
fn streaming_sink_receives_more_than_ten_thousand_files_without_retention() {
    let fixture = tempdir().unwrap();
    for index in 0..10_013 { file(fixture.path(), &format!("file-{index:05}"), 0); }
    let options = ScanOptions { max_entries: None, max_depth: None, max_largest_entries: 1, ..Default::default() };
    let mut received = 0;
    let mut sink = |entry: &roomit_core::SizedEntry| { if entry.kind == EntryKind::File { received += 1; } Ok(()) };
    let report = roomit_core::scan_workspace_with_sink(fixture.path(), options, &AtomicBool::new(false), |_| {}, &mut sink).unwrap();
    assert_eq!(received, 10_013);
    assert_eq!(report.stats.files_scanned, 10_013);
    assert_eq!(report.largest_entries.len(), 1);
    assert!(report.total_size_complete);
}

#[test]
fn streaming_sink_retains_measured_partial_results_on_cancel_and_reports_write_errors() {
    let fixture = tempdir().unwrap();
    for index in 0..20 { file(fixture.path(), &format!("nested/file-{index:02}"), 3); }
    let cancel = AtomicBool::new(false);
    let mut files = 0;
    let mut partial_directory = false;
    let mut sink = |entry: &roomit_core::SizedEntry| {
        if entry.kind == EntryKind::File { files += 1; if files == 2 { cancel.store(true, Ordering::Relaxed); } }
        else if !entry.size_complete { partial_directory = true; }
        Ok(())
    };
    let report = roomit_core::scan_workspace_with_sink(fixture.path(), ScanOptions::default(), &cancel, |_| {}, &mut sink).unwrap();
    assert_eq!(report.status, ScanStatus::Cancelled);
    assert_eq!(files, 2);
    assert!(partial_directory);
    assert_eq!(report.stats.total_logical_bytes, 6);
    let mut failing = |_: &roomit_core::SizedEntry| Err(std::io::Error::other("simulated result disk full"));
    let error = roomit_core::scan_workspace_with_sink(fixture.path(), ScanOptions::default(), &AtomicBool::new(false), |_| {}, &mut failing).unwrap_err();
    assert!(error.to_string().contains("result disk full"));
}

#[test]
fn app_owned_index_directory_is_excluded_without_hiding_user_results() {
    let fixture = tempdir().unwrap();
    file(fixture.path(), "user/important.bin", 7);
    file(fixture.path(), "roomit-index/results.sqlite", 11);
    let options = ScanOptions { excluded_paths: vec![fixture.path().join("roomit-index")], ..Default::default() };
    let mut paths = Vec::new();
    let mut sink = |entry: &roomit_core::SizedEntry| { paths.push(entry.path.clone()); Ok(()) };
    let report = roomit_core::scan_workspace_with_sink(fixture.path(), options, &AtomicBool::new(false), |_| {}, &mut sink).unwrap();
    assert_eq!(report.stats.files_scanned, 1);
    assert_eq!(report.stats.total_logical_bytes, 7);
    assert!(report.total_size_complete);
    assert!(paths.iter().all(|path| !path.contains("roomit-index")));
    assert_eq!(fs::read(fixture.path().join("roomit-index/results.sqlite")).unwrap().len(), 11);
}
#[test]
fn project_modules_have_independent_totals_even_if_findings_are_truncated() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    for (path, bytes) in [("package.json", 1), ("node_modules/a/node_modules/b", 8),
        ("web/package.json", 1), ("web/node_modules/lib", 12), ("empty/package.json", 1)] {
        file(root, path, bytes);
    }
    let scan = |excluded_paths| scan_workspace(root, ScanOptions {
        excluded_paths, ..Default::default()
    }, &AtomicBool::new(false), |_| {}).unwrap();
    let report = scan(vec![]);
    let size = |report: &roomit_core::InspectionReport, name: &str| {
        let size = report.projects.iter().find(|p| Path::new(&p.path).ends_with(name)).unwrap().node_modules.as_ref().unwrap();
        (size.logical_bytes, size.size_complete)
    };
    assert_eq!(size(&report, "web"), (12, true));
    assert_eq!(size(&report, "empty"), (0, true));
    assert_eq!(size(&report, root.file_name().unwrap().to_str().unwrap()), (8, true));
    assert_eq!(size(&scan(vec![root.join("web/node_modules")]), "web"), (0, false));
    assert_eq!(size(&scan(vec![root.join("web/node_modules/lib")]), "web"), (0, false));
    let limited = scan_workspace(root, ScanOptions { max_findings: 1, ..Default::default() },
        &AtomicBool::new(false), |_| {}).unwrap();
    assert!(limited.results_truncated);
    assert_eq!(limited.projects[0].node_modules.as_ref().unwrap().logical_bytes, 8);
}

#[test]
fn allocated_blocks_roll_up_from_files_to_findings_projects_and_roots() {
    let tmp = tempdir().unwrap();
    file(tmp.path(), "package.json", 0);
    let modules = tmp.path().join("node_modules");
    fs::create_dir(&modules).unwrap();
    let image = modules.join("sample.raw");
    let f = fs::File::create(&image).unwrap();
    f.set_len(1024 * 1024).unwrap();
    drop(f);
    let report = inspect_workspace(tmp.path()).unwrap();
    let allocated = report.stats.total_allocated_bytes.unwrap();
    assert_eq!(report.stats.allocation_unavailable, 0);
    assert_eq!(report.stats.total_logical_bytes, 1024 * 1024);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        assert_eq!(allocated, fs::metadata(&image).unwrap().blocks() * 512);
    }
    assert_eq!(report.roots[0].allocated_bytes, Some(allocated));
    let project = &report.projects[0];
    assert_eq!(project.node_modules.as_ref().unwrap().allocated_bytes, Some(allocated));
    assert_eq!(report.findings.iter().find(|f| f.path.ends_with("node_modules")).unwrap().allocated_bytes, Some(allocated));
    assert_eq!(report.largest_entries.iter().find(|e| e.path.ends_with("sample.raw")).unwrap().allocated_bytes, Some(allocated));
    let mut json = serde_json::to_value(report).unwrap();
    assert_eq!(json["stats"]["totalAllocatedBytes"], allocated.to_string());
    json["stats"].as_object_mut().unwrap().remove("totalAllocatedBytes");
    json["stats"].as_object_mut().unwrap().remove("readErrors");
    let old: roomit_core::InspectionReport = serde_json::from_value(json).unwrap();
    assert!(old.stats.total_allocated_bytes.is_none());
    assert!(old.stats.read_errors.is_none());
}

#[test]
fn read_error_counts_do_not_depend_on_log_samples() {
    use std::io::ErrorKind;
    let tmp = tempdir().unwrap();
    let roots: Vec<_> = (0..8).map(|i| tmp.path().join(format!("gone-{i}"))).collect();
    let options = ScanOptions { max_warnings: 1, ..Default::default() };
    let mut report = roomit_core::scan_locations(&roots, options, &AtomicBool::new(false), |_| {}).unwrap();
    assert_eq!(report.warnings.len(), 1);
    assert_eq!(report.warnings_omitted, 7);
    assert!(report.stats.total_allocated_bytes.is_none());
    for kind in [ErrorKind::PermissionDenied, ErrorKind::ResourceBusy, ErrorKind::Other] {
        report.stats.record_read_error(kind);
    }
    let counts = report.stats.read_errors.unwrap();
    assert_eq!((counts.not_found, counts.permission_denied, counts.unavailable, counts.other), (8, 1, 1, 1));
    assert_eq!(report.stats.errors, 11);
}

#[cfg(windows)]
#[test]
#[ignore = "Requires a Windows filesystem supporting sparse files"]
fn sparse_image_measures_allocated_extents_instead_of_virtual_capacity() {
    use std::io::{Seek, SeekFrom, Write};
    let tmp = tempdir().unwrap();
    let image = tmp.path().join("test.raw");
    fs::File::create(&image).unwrap();
    let fsutil = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/fsutil.exe");
    assert!(std::process::Command::new(fsutil).args(["sparse", "setflag"]).arg(&image).status().unwrap().success());
    let capacity = 1024 * 1024 * 1024;
    let mut handle = fs::File::options().write(true).open(&image).unwrap();
    handle.seek(SeekFrom::Start(capacity - 4096)).unwrap();
    handle.write_all(&[1; 4096]).unwrap();
    handle.sync_all().unwrap();
    drop(handle);
    let report = inspect_workspace(tmp.path()).unwrap();
    let allocated = report.stats.total_allocated_bytes.unwrap();
    println!("Sparse fixture: logical={capacity} allocated={allocated}");
    assert_eq!(report.stats.total_logical_bytes, capacity);
    assert!((4096..capacity).contains(&allocated));
    assert_eq!(report.largest_entries[0].allocated_bytes, Some(allocated));
}
