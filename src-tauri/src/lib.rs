mod computer;
mod reveal;
mod size_index;
mod exclusions;
mod saved_scan;
mod watch;
mod ai;
mod locations;
mod disk_usage;
mod inventory;
mod monitor;
mod resource_history;
mod docker;
mod gpu;
mod updates;
mod development;
mod ide;
mod devices;
mod project_git;
mod dependency_inventory;
mod dependency_projects;
mod dependency_advisories;
mod workspaces;
mod worktrees;
mod storage;
mod growth;
mod sessions;
mod models;
mod model_inventory;
mod unused;
mod mcp;
mod budgets;
#[cfg(any(target_os="macos", test))]
#[cfg_attr(not(target_os="macos"),allow(dead_code))]
mod mac_probe;
mod token_usage;
mod codex_limits;
mod duplicate_packages;
mod archive;
#[derive(Default)]
struct ModelJobs(ScanRegistry);

use std::{
    path::PathBuf,
    sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}},
};
use tauri::{ipc::Channel, Manager};

#[derive(Default, Clone)]
struct ScanRegistry(Arc<Mutex<Option<ActiveScan>>>);
struct ActiveScan { id: String, cancel: Arc<AtomicBool> }
struct ScanLease { registry: ScanRegistry, id: String, cancel: Arc<AtomicBool> }

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct DesktopReport {
    #[serde(default)] model_groups: Option<Vec<models::ModelGroup>>,
    #[serde(default)] skipped_models: usize,
    #[serde(default)] growth: Option<growth::Growth>,
    #[serde(default)] breakdown: storage::Breakdown,
    #[serde(flatten)] report: roomit_core::InspectionReport,
    size_index_id: String,
    scanned_at_ms: u64,
    #[serde(default)] scan_duration_ms: Option<u64>,
    persistence_error: Option<String>,
    #[serde(default)] watch_policy: Option<watch::WatchPolicy>,
    #[serde(default)] ai_root_owners: std::collections::BTreeMap<PathBuf, String>,
    #[serde(default)] ai_tool_id: Option<String>,
    #[serde(default)] project_git: std::collections::BTreeMap<String, project_git::ProjectGit>,
}

impl ScanRegistry {
    fn begin(&self, id: String) -> Result<ScanLease, String> {
        if id.is_empty() || id.len() > 128 { return Err("Invalid scan ID.".into()); }
        let mut active = self.0.lock().map_err(|_| "Could not read scan state.")?;
        if active.is_some() { return Err("A scan is already running. Wait for it to finish or cancel it.".into()); }
        let cancel = Arc::new(AtomicBool::new(false));
        *active = Some(ActiveScan { id: id.clone(), cancel: cancel.clone() });
        Ok(ScanLease { registry: self.clone(), id, cancel })
    }
    fn cancel(&self, id: &str) -> Result<bool, String> {
        let active = self.0.lock().map_err(|_| "Could not read scan state.")?;
        if let Some(active) = active.as_ref().filter(|scan| scan.id == id) {
            active.cancel.store(true, Ordering::Relaxed);
            Ok(true)
        } else { Ok(false) }
    }
}
impl Drop for ScanLease {
    fn drop(&mut self) {
        if let Ok(mut active) = self.registry.0.lock() {
            if active.as_ref().is_some_and(|scan| scan.id == self.id) { *active = None; }
        }
    }
}

#[tauri::command]
async fn inspect_workspace(
    root: String,
    mode: String,
    ai_tool_id: Option<String>,
    scan_id: String,
    on_progress: Channel<roomit_core::ScanProgress>,
    state: tauri::State<'_, ScanRegistry>,
    indexes: tauri::State<'_, size_index::ResultIndexes>,
    queries: tauri::State<'_, size_index::QueryRegistry>,
    exclusions: tauri::State<'_, exclusions::ExclusionStore>,
    saved: tauri::State<'_, saved_scan::SavedScanStore>,
    history: tauri::State<'_, resource_history::Store>,
    watches: tauri::State<'_, watch::WatchRegistry>,
) -> Result<DesktopReport, String> {
    if !["folder", "computer", "disk", "ai"].contains(&mode.as_str()) { return Err("Invalid scan scope.".into()); }
    if mode != "ai" && ai_tool_id.is_some() { return Err("An AI tool can only be selected for an AI scan.".into()); }
    let ai_tool_name = ai::tool_name(ai_tool_id.as_deref())?;
    let lease = state.begin(scan_id)?;
    let scan_started = std::time::Instant::now();
    let scanned_at_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())?.as_millis() as u64;
    let saved = saved.inner().clone();
    // Snapshot persisted choices before starting. A read error blocks the scan;
    // silently scanning a folder the user excluded would violate their choice.
    let mut excluded_paths: Vec<PathBuf> = exclusions.paths()?.into_iter().map(PathBuf::from).collect();
    let config_dir = exclusions.directory();
    excluded_paths.push(config_dir.clone());
    excluded_paths.push(saved.directory.clone());
    let history_dir = history.directory().to_owned();
    excluded_paths.extend(exclusions::automatic_paths().0);
    queries.cancel_all()?;
    let indexes = indexes.inner().clone();
    let watches = watches.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _lease = lease; // Releases registry even on scan errors or worker panic.
        // Keep the previous snapshot available until the replacement succeeds.
        let mut writer = size_index::IndexWriter::new_in(&saved.directory).map_err(|e| format!("Could not create result directory: {e}"))?;
        writer.track_sessions = mode == "ai" && ai_tool_id.as_deref()
            .is_none_or(|id| matches!(id,"codex"|"claude-code"|"gemini"));
        let plan = if mode=="ai" {
            let home=computer::user_home().ok_or("Home folder unavailable.")?;
            let excluded=roomit_core::Exclusions::new(&excluded_paths,cfg!(target_os="macos"));
            locations::Plan::build(&locations::Policy{home:&home,excluded:&excluded},
                ai_tool_id.as_deref(),locations::load(&config_dir)?)?
        } else {locations::Plan::default()};
        let roots = if mode == "ai" { plan.owners.keys().cloned().collect() } else if mode == "folder" { vec![PathBuf::from(&root)] } else {
            let roots = computer::computer_roots()?;
            if mode == "disk" { vec![computer::selected_root(&root, &roots)?] } else { roots }
        };
        let mut scope_key = growth::scope(&mode, ai_tool_id.as_deref(), &roots, &excluded_paths);
        if mode=="folder" { scope_key=format!("unique-folder-v1:{scope_key}"); }
        if mode=="ai" {
            scope_key=serde_json::to_string(&("unique-ai-v1",scope_key,&plan.owners,&plan.blocked,&plan.unavailable))
                .map_err(|e|e.to_string())?;
        }
        // Internal writes must not invalidate comparisons or trigger stale scan warnings.
        excluded_paths.push(history_dir);
        excluded_paths.extend(writer.directories_to_exclude());
        let watch_policy = watch::WatchPolicy { excluded_paths: excluded_paths.clone(), app_bundles: cfg!(target_os = "macos"), system_attributes: cfg!(windows) };
        // Arm before traversal: a mutation during a scan can already invalidate
        // its measured rows. Failed scans drop this candidate, keeping the old watch.
        let mut monitoring = watch::WatchSession::start(_lease.id.clone(), roots.clone(), watch_policy.clone(), mode == "ai");
        let mut progress = |progress: &roomit_core::ScanProgress| {
                if progress.finished { return; } // Git inspection follows the filesystem walk.
                if on_progress.send(progress.clone()).is_err() {
                    _lease.cancel.store(true, Ordering::Relaxed);
                }
        };
        let mut report = if mode != "folder" {
            let mut options = roomit_core::ScanOptions::computer(computer::preferred_home(&roots));
            options.excluded_paths = excluded_paths;
            options.exclude_app_bundles = cfg!(target_os = "macos");
            options.exclude_system_attributes = cfg!(windows);
            let mut report = if mode=="ai" {
                let mut sink=locations::AiSink::new(&plan,&mut writer);
                roomit_core::scan_locations_with_sink(&roots, options, &_lease.cancel, &mut progress, &mut sink)
            } else {
                roomit_core::scan_locations_with_sink(&roots, options, &_lease.cancel, &mut progress, &mut writer)
            }
                .map_err(|error| error.to_string())?;
            if mode == "disk" { report.scope = "disk".into(); report.root = root; }
            if mode == "ai" { report.scope = "ai".into(); report.root = ai_tool_name.map(|name| format!("{name} data locations")).unwrap_or_else(|| "Known AI data locations".into()); }
            Ok(report)
        } else {
            let options = roomit_core::ScanOptions { max_entries: None, max_depth: None,
                excluded_paths, exclude_app_bundles: cfg!(target_os = "macos"),
                exclude_system_attributes: cfg!(windows), ..Default::default() };
            // Empty plan, same file identity accounting as AI scans.
            let mut sink=locations::AiSink::new(&plan,&mut writer);
            roomit_core::scan_workspace_with_sink(&PathBuf::from(root), options, &_lease.cancel, &mut progress, &mut sink)
        }.map_err(|error| error.to_string())?;
        let policy = roomit_core::Exclusions::new(&watch_policy.excluded_paths, watch_policy.app_bundles);
        let mut project_git = std::collections::BTreeMap::new();
        let mut last_progress = std::time::Instant::now();
        for project in &report.projects {
            if _lease.cancel.load(Ordering::Relaxed) { break; }
            if project_git.is_empty() || last_progress.elapsed().as_millis() >= 150 {
                progress(&roomit_core::ScanProgress {
                    current_path: project.path.clone(), stats: report.stats.clone(), finished: false,
                    root_index: roots.len(), root_count: roots.len(),
                });
                last_progress = std::time::Instant::now();
            }
            project_git.insert(project.path.clone(), project_git::inspect(std::path::Path::new(&project.path), &policy, &_lease.cancel));
        }
        if _lease.cancel.load(Ordering::Relaxed) { report.status = roomit_core::ScanStatus::Cancelled; }
        let id = _lease.id.clone();
        let category_roots=std::mem::take(&mut writer.category_roots);
        for (path, tool) in &category_roots {
            if let Some(root)=report.roots.iter().find(|r| path == std::path::Path::new(&r.path) && r.status == roomit_core::RootStatus::Completed) {
                let info=writer.breakdown.entry(tool.clone()).or_default();
                if root.size_complete {info.covered_roots.insert(path.clone());}
            }
        }
        for (tool,info) in &mut writer.breakdown {
            info.complete=report.status==roomit_core::ScanStatus::Completed &&
                !plan.unavailable.iter().any(|item| &item.tool_id == tool) &&
                category_roots.iter().filter(|(_,id)|id==tool).all(|(p,_)|info.covered_roots.contains(p));
        }
        let breakdown = std::mem::take(&mut writer.breakdown);
        let skipped_models = writer.skipped_models;
        let mut snapshot = writer.finish(id.clone())?;
        let model_groups = Some(models::groups(&snapshot).map_err(|e|e.to_string())?);
        plan.note_missing(&mut report);
        let mut ai_root_owners=plan.owners;
        for item in plan.unavailable {
            if let Some(name)=ai::tool_name(Some(&item.tool_id))? {ai_root_owners.insert(item.path,name);}
        }
        let mut report = DesktopReport { ai_root_owners, model_groups, skipped_models, growth: None, breakdown, report, size_index_id: id, scanned_at_ms, scan_duration_ms: None, persistence_error: None, watch_policy: Some(watch_policy), ai_tool_id, project_git };
        if _lease.cancel.load(Ordering::Relaxed) { report.report.status = roomit_core::ScanStatus::Cancelled; }
        let analysis = (report.report.status == roomit_core::ScanStatus::Completed)
            .then(|| sessions::Analysis {policy: &policy, cancel: _lease.cancel.clone()});
        if mode=="ai" && analysis.is_some() {
            let _ = on_progress.send(roomit_core::ScanProgress {
                current_path: String::new(), stats: report.report.stats.clone(), finished: false,
                root_index: roots.len(), root_count: roots.len(),
            });
        }
        let comparison = growth::compare(&saved, &snapshot, &report, &scope_key, analysis);
        // Never publish a half-written reference if cancellation interrupted a sort
        // or history migration. The previous generation remains available.
        if _lease.cancel.load(Ordering::Relaxed) && report.report.status == roomit_core::ScanStatus::Completed {
            return Err("Scan cancelled during analysis. Previous results preserved.".into());
        }
        let _ = on_progress.send(roomit_core::ScanProgress {
            current_path: String::new(), stats: report.report.stats.clone(), finished: true,
            root_index: roots.len(), root_count: roots.len(),
        });
        let comparison_failed = comparison.is_err();
        report.growth = Some(comparison.unwrap_or_else(|error|
            growth::Growth { note:format!("Comparison unavailable: {error}"), ..Default::default() }));
        report.scan_duration_ms = Some(scan_started.elapsed().as_millis() as u64);
        snapshot.slot = saved_scan::slot(&report);
        if comparison_failed {
            report.persistence_error = Some("Could not compare scans. Previous saved results preserved.".into());
        } else if let Err(error) = saved.save(&mut snapshot, &report) { report.persistence_error = Some(error); }
        indexes.publish(snapshot)?;
        if mode == "ai" { monitoring.storage_index = Some(indexes.get(&report.size_index_id)?); }
        watches.publish(monitoring)?;
        Ok(report)
    })
    .await
    .map_err(|error| format!("Scan task could not be completed: {error}"))?
}

#[tauri::command]
async fn computer_scan_roots() -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        computer::computer_roots().map(|roots| roots.into_iter().map(|path| path.to_string_lossy().into_owned()).collect())
    }).await.map_err(|error| format!("Could not load disks: {error}"))?
}

#[tauri::command]
async fn load_last_scan(slot: Option<String>, saved: tauri::State<'_, saved_scan::SavedScanStore>, indexes: tauri::State<'_, size_index::ResultIndexes>,
    history: tauri::State<'_, resource_history::Store>,
    scans: tauri::State<'_, ScanRegistry>, exclusions: tauri::State<'_, exclusions::ExclusionStore>, watches: tauri::State<'_, watch::WatchRegistry>) -> Result<Option<DesktopReport>, String> {
    let saved = saved.inner().clone(); let indexes = indexes.inner().clone(); let scans = scans.inner().clone();
    let exclusions = exclusions.inner().clone(); let watches = watches.inner().clone();
    let history_dir = history.directory().to_owned();
    tauri::async_runtime::spawn_blocking(move || {
        let active = scans.0.lock().map_err(|_| "Could not read scan state.")?;
        if active.is_some() { return Err("Saved results cannot be loaded while scanning.".into()); }
        let Some((report, snapshot)) = saved.load_slot(slot.as_deref())? else { return Ok(None) };
        // Restoring additional tabs must not displace the latest live watch.
        if slot.is_some() {
            indexes.publish(snapshot)?;
            return Ok(Some(report));
        }
        let mut policy = match &report.watch_policy { Some(policy) => policy.clone(), None => {
            let mut excluded_paths: Vec<PathBuf> = exclusions.paths()?.into_iter().map(PathBuf::from).collect();
            excluded_paths.extend(exclusions::automatic_paths().0); excluded_paths.push(exclusions.directory()); excluded_paths.push(saved.directory.clone());
            watch::WatchPolicy { excluded_paths, app_bundles: cfg!(target_os = "macos"), system_attributes: cfg!(windows) }
        } };
        if !policy.excluded_paths.contains(&history_dir) { policy.excluded_paths.push(history_dir); }
        let roots = report.report.roots.iter().filter(|r| !matches!(r.status, roomit_core::RootStatus::Excluded | roomit_core::RootStatus::NotScanned | roomit_core::RootStatus::Failed))
            .map(|r| PathBuf::from(&r.path)).collect();
        let ai_storage = report.report.scope == "ai";
        let mut monitoring = watch::WatchSession::start(report.size_index_id.clone(), roots, policy, ai_storage);
        indexes.publish(snapshot)?;
        if ai_storage { monitoring.storage_index = Some(indexes.get(&report.size_index_id)?); }
        watches.publish(monitoring)?;
        Ok(Some(report))
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn watch_status(index_id: String, watches: tauri::State<'_, watch::WatchRegistry>) -> Result<watch::WatchStatus, String> {
    let watches = watches.inner().clone();
    tauri::async_runtime::spawn_blocking(move || watches.status(&index_id)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn get_exclusions(store: tauri::State<'_, exclusions::ExclusionStore>) -> Result<exclusions::ExclusionView, String> {
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || exclusions::view(&store)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn change_exclusions(add: Vec<String>, remove: Option<String>, store: tauri::State<'_, exclusions::ExclusionStore>,
    scans: tauri::State<'_, ScanRegistry>) -> Result<Vec<String>, String> {
    // Keep edits and scan-start mutually exclusive; each report has one policy.
    let scans = scans.inner().clone(); let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let active = scans.0.lock().map_err(|_| "Could not read scan state.")?;
        if active.is_some() { return Err("Wait for the scan to finish before changing exclusions.".into()); }
        store.change(add, remove)
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn local_disks() -> Result<Vec<computer::LocalDisk>, String> {
    tauri::async_runtime::spawn_blocking(computer::local_disks).await
        .map_err(|error| format!("Could not load disks: {error}"))?
}

#[tauri::command]
fn cancel_scan(scan_id: String, state: tauri::State<'_, ScanRegistry>) -> Result<bool, String> {
    state.cancel(&scan_id)
}

#[tauri::command]
async fn reveal_path(path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || reveal::reveal(&path)).await
        .map_err(|error| format!("Could not reveal location: {error}"))?
}

#[tauri::command]
async fn query_size_entries(request: size_index::PageRequest,
    indexes: tauri::State<'_, size_index::ResultIndexes>, queries: tauri::State<'_, size_index::QueryRegistry>,
) -> Result<size_index::SizePage, String> {
    let index = indexes.get(&request.index_id)?;
    let lease = queries.begin(&request)?;
    tauri::async_runtime::spawn_blocking(move || {
        let _lease = lease;
        index.query(&request, _lease.cancel.clone())
    })
        .await.map_err(|error| format!("Result loading task failed: {error}"))?
}

#[tauri::command]
fn cancel_size_query(request_id: String, queries: tauri::State<'_, size_index::QueryRegistry>) -> Result<bool, String> {
    queries.cancel(&request_id)
}

#[tauri::command]
async fn map_children(index_id: String, path: String, indexes: tauri::State<'_, size_index::ResultIndexes>) -> Result<Vec<roomit_core::SizedEntry>, String> {
    let index = indexes.get(&index_id)?;
    tauri::async_runtime::spawn_blocking(move || index.map_children(&path)).await.map_err(|e| e.to_string())?
}
fn scan_policy(store: &exclusions::ExclusionStore) -> Result<roomit_core::Exclusions, String> {
    let mut paths: Vec<_> = store.paths()?.into_iter().map(PathBuf::from).collect();
    paths.extend(exclusions::automatic_paths().0);
    Ok(roomit_core::Exclusions::new(&paths, cfg!(target_os = "macos")))
}

fn dependency_folder(path: &std::path::Path, store: &exclusions::ExclusionStore) -> Result<(PathBuf, roomit_core::Exclusions), String> {
    let policy = scan_policy(store)?;
    let root = workspaces::local_path(path, &policy).filter(|p| p.is_dir())
        .ok_or("Choose an accessible local project folder outside your scan exclusions.")?;
    Ok((root, policy))
}

#[tauri::command]
async fn find_dependency_projects(path: PathBuf, store: tauri::State<'_, exclusions::ExclusionStore>) -> Result<dependency_projects::Projects, String> {
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (root, policy) = dependency_folder(&path, &store)?;
        dependency_projects::find(&root, &policy)
    }).await.map_err(|e| format!("Project search failed: {e}"))?
}

#[tauri::command]
async fn unused_dependencies(path: PathBuf, store: tauri::State<'_, exclusions::ExclusionStore>) -> Result<unused::Report, String> {
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let policy = scan_policy(&store)?;
        unused::analyze(&path, &policy)
    }).await.map_err(|e| format!("Dependency analysis failed: {e}"))?
}

#[tauri::command]
async fn check_project_dependencies(path: PathBuf, store: tauri::State<'_, exclusions::ExclusionStore>) -> Result<dependency_advisories::Report, String> {
    let store = store.inner().clone();
    let inventory = tauri::async_runtime::spawn_blocking(move || {
        let (root, _) = dependency_folder(&path, &store)?;
        dependency_inventory::inventory(&root)
    }).await.map_err(|e| format!("Dependency inventory failed: {e}"))??;
    dependency_advisories::check(inventory).await
}

#[tauri::command]
async fn discover_projects(store: tauri::State<'_, exclusions::ExclusionStore>, include_session_files: Option<bool>) -> Result<workspaces::Discovery,String> {
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut paths: Vec<_> = store.paths()?.into_iter().map(PathBuf::from).collect();
        paths.extend(exclusions::automatic_paths().0);
        let home = computer::user_home().ok_or("Home folder unavailable")?;
        Ok(workspaces::discover(roomit_core::Exclusions::new(&paths,cfg!(target_os="macos")), &home,
            include_session_files.unwrap_or(false)))
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
async fn discover_ai_tools() -> Result<inventory::Inventory, String> {
    tauri::async_runtime::spawn_blocking(inventory::discover).await.map_err(|e| e.to_string())?
}
#[tauri::command]
async fn resource_snapshot(state: tauri::State<'_, monitor::Monitor>, include_devices: Option<bool>,
    previous_sample_ms: Option<u64>,
    store: tauri::State<'_, exclusions::ExclusionStore>, history: tauri::State<'_, resource_history::Store>) -> Result<budgets::Live, String> {
    let state = state.inner().clone();
    let history = history.inner().clone();
    let store = store.inner().clone();
    let directory = store.directory();
    tauri::async_runtime::spawn_blocking(move || {
        let policy = history.project_policy(&store);
        let (sample, groups) = state.0.lock().map_err(|_| "Could not read live monitoring state.")?
            .sample_for_history(include_devices.unwrap_or(false), policy.as_deref());
        history.record_usage(&sample, &groups, previous_sample_ms);
        Ok(budgets::live(sample, &directory))
    }).await.map_err(|e| e.to_string())?
}
#[tauri::command]
async fn verify_models(index_id:String, bytes:String, request_id:String, on_progress:Channel<models::Progress>,
    indexes:tauri::State<'_,size_index::ResultIndexes>,jobs:tauri::State<'_,ModelJobs>, exclusions:tauri::State<'_,exclusions::ExclusionStore>)->Result<models::Verified,String>{
    let index=indexes.get(&index_id)?;
    let lease=jobs.0.begin(request_id)?;
    let exclusions=exclusions.inner().clone();
    tauri::async_runtime::spawn_blocking(move||{
        let mut paths:Vec<PathBuf>=exclusions.paths()?.into_iter().map(PathBuf::from).collect();
        paths.extend(exclusions::automatic_paths().0);
        let policy=roomit_core::Exclusions::new(&paths,cfg!(target_os="macos"));
        let _lease=lease;
        models::verify(&index,bytes.parse().map_err(|_|"Invalid model size.")?,&policy,&_lease.cancel,|p|on_progress.send(p).is_ok())
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
fn cancel_verification(request_id:String,jobs:tauri::State<'_,ModelJobs>)->Result<bool,String>{jobs.0.cancel(&request_id)}
pub fn run() {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--mcp")) {
        mcp::run();
        return;
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updates::Updates::default())
        .manage(ScanRegistry::default())
        .manage(ModelJobs::default())
        .manage(monitor::Monitor::default())
        .manage(size_index::ResultIndexes::default())
        .manage(size_index::QueryRegistry::default())
        .manage(watch::WatchRegistry::default())
        .manage(archive::ArchiveStore::default())
        .setup(|app| {
            app.manage(exclusions::ExclusionStore::new(app.path().app_config_dir()?));
            app.manage(resource_history::Store::new(app.path().app_local_data_dir()?));
            app.manage(saved_scan::SavedScanStore::new(app.path().app_local_data_dir()?.join("last-scan")));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![locations::ai_locations, devices::virtual_devices,
            devices::removal::preview_avd_removal, devices::removal::confirm_avd_removal,
            mcp::mcp_settings, budgets::resource_budgets, model_inventory::model_inventory, unused_dependencies,
            codex_limits::codex_limits, token_usage::token_usage, duplicate_packages::duplicate_packages,
            ide::ide_storage, docker::docker_stats, docker::docker_storage, docker::docker_inventory,
            worktrees::worktree_storage, resource_history::usage::ai_usage,
            sessions::agents::session_agents, sessions::family::session_families, resource_history::resource_history,
            verify_models, cancel_verification, inspect_workspace, cancel_scan, computer_scan_roots, local_disks, reveal_path, query_size_entries, cancel_size_query, get_exclusions, change_exclusions, load_last_scan, watch_status, discover_projects, find_dependency_projects, check_project_dependencies, dependency_advisories::open_dependency_source, discover_ai_tools, resource_snapshot, map_children, archive::personal_folders, archive::scan_archive, archive::archive_page, updates::check_for_update, updates::install_release, updates::download_latest_portable])
        .run(tauri::generate_context!())
        .expect("Roomit could not start");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permits_one_scan_and_only_its_owner_can_cancel() {
        let registry = ScanRegistry::default();
        let first = registry.begin("first".into()).unwrap();
        assert!(registry.begin("second".into()).is_err());
        assert!(!registry.cancel("second").unwrap());
        assert!(!first.cancel.load(Ordering::Relaxed));
        assert!(registry.cancel("first").unwrap());
        assert!(first.cancel.load(Ordering::Relaxed));
        drop(first);
        assert!(!registry.cancel("first").unwrap());
        assert!(registry.begin("second".into()).is_ok());
    }

    #[test]
    fn a_worker_panic_does_not_leave_the_scan_registry_locked() {
        let registry = ScanRegistry::default();
        let lease = registry.begin("panic".into()).unwrap();
        let worker = std::thread::spawn(move || {
            let _lease = lease;
            panic!("simulated worker panic");
        });
        assert!(worker.join().is_err());
        assert!(registry.begin("after-panic".into()).is_ok());
        assert!(registry.begin(String::new()).is_err());
    }
}
