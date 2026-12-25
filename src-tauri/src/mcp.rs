//! Read-only, local stdio integration. No client-provided paths or discovery.
mod protocol;

use crate::{computer, disk_usage, exclusions::ExclusionStore, locations, monitor, saved_scan::SavedScanStore};
use protocol::{BUDGETS, MODELS, RESOURCES, UNUSED};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, io, path::{Path, PathBuf}};

const ACCESS: &str = "mcp-access.json";
const DISABLED: &str = "Access disabled. Review MCP access in Roomit’s AI control center.";
const UNAVAILABLE: &str = "Data unavailable. Review the scan, project and exclusions in Roomit.";

#[derive(Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Grants {
    #[serde(default)]
    budgets: bool,
    resources: bool,
    models: bool,
    project: Option<PathBuf>,
    #[serde(default)]
    identity: Option<String>,
}

fn read(directory: &Path) -> Result<Grants, &'static str> {
    match fs::read(directory.join(ACCESS)) {
        Ok(data) => serde_json::from_slice(&data).map_err(|_| "Invalid MCP settings. Access is disabled."),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Grants::default()),
        Err(_) => Err("Cannot read MCP settings. Access is disabled."),
    }
}

fn persist(directory: &Path, grants: &Grants) -> io::Result<()> {
    fs::create_dir_all(directory)?;
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    serde_json::to_writer(file.as_file_mut(), grants)?;
    file.as_file().sync_all()?;
    file.persist(directory.join(ACCESS))?;
    Ok(())
}

fn project_root(path: &Path, policy: &roomit_core::Exclusions) -> Result<PathBuf, &'static str> {
    let home = computer::user_home().ok_or(UNAVAILABLE)?;
    let root = locations::Policy { home: &home, excluded: policy }.resolve(path)
        .map_err(|_| "Choose a local project outside excluded folders, without links.")?;
    let file = root.join("package.json");
    if policy.contains(&file) || !fs::symlink_metadata(file).is_ok_and(|m| m.is_file() && !disk_usage::protected(&m)) {
        return Err("Choose a project containing an accessible package.json.");
    }
    Ok(root)
}

// A volume can be replaced at the same drive letter while a client is running.
fn folder_id(path: &Path) -> Result<String, &'static str> {
    #[cfg(windows)]
    let (volume, id) = {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
        };
        let handle = fs::OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path).map_err(|_| UNAVAILABLE)?;
        let info = winapi_util::file::information(&handle).map_err(|_| UNAVAILABLE)?;
        (info.volume_serial_number(), info.file_index())
    };
    #[cfg(unix)]
    let (volume, id) = {
        use std::os::unix::fs::MetadataExt;
        let info = fs::symlink_metadata(path).map_err(|_| UNAVAILABLE)?;
        (info.dev(), info.ino())
    };
    if id == 0 { return Err(UNAVAILABLE); }
    Ok(format!("{volume}:{id}"))
}

fn save(store: &ExclusionStore, mut update: Grants) -> Result<Grants, String> {
    let directory = store.directory();
    let previous = read(&directory)?;
    update.identity = None;
    if let Some(path) = &update.project {
        if previous.project == update.project {
            // Revoking other grants must work even when this volume is offline.
            update.identity = previous.identity;
        } else {
            let root = project_root(path, &crate::scan_policy(store)?)?;
            update.identity = Some(folder_id(&root)?);
            update.project = Some(root);
        }
    }
    persist(&directory, &update).map_err(|_| "Could not save access settings.")?;
    Ok(update)
}

#[tauri::command]
pub(crate) async fn mcp_settings(
    update: Option<Grants>, store: tauri::State<'_, ExclusionStore>,
) -> Result<Value, String> {
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let directory = store.directory();
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let grants = if let Some(update) = update {
            save(&store, update)?
        } else {
            read(&directory)?
        };
        Ok(json!({"grants":{"budgets":grants.budgets, "resources":grants.resources, "models":grants.models, "project":grants.project},
            "config":{"mcpServers":{"roomit":{"command":exe,"args":["--mcp"]}}}}))
    }).await.map_err(|e| e.to_string())?
}

fn sample() -> monitor::Snapshot {
    let mut sampler = monitor::Sampler::default();
    sampler.sample_with_devices(false);
    std::thread::sleep(std::time::Duration::from_millis(1050));
    sampler.sample_with_devices(false)
}

fn resources() -> Value {
    let sample = sample();
    let disks = computer::local_disks().ok().map(|disks| disks.into_iter().map(|disk| {
        json!({"totalBytes":disk.total_space,"availableBytes":disk.available_space})
    }).collect::<Vec<_>>());
    json!({"sampledAtMs":sample.sampled_at_ms, "cpuPercent":sample.cpu_percent,
        "memoryUsedBytes":sample.memory_used, "memoryTotalBytes":sample.memory_total,
        "aiGpuPercent":sample.gpu_ai.percent, "aiGpuStatus":sample.gpu_ai.status, "disks":disks})
}

fn formats(db: &Connection, policy: &roomit_core::Exclusions) -> rusqlite::Result<Value> {
    let mut query = db.prepare("SELECT bytes,path FROM model_files")?;
    let mut rows = query.query([])?;
    let mut groups = BTreeMap::<&str, (u64, u64)>::new();
    while let Some(row) = rows.next()? {
        let location: String = row.get(1)?;
        let path = Path::new(&location);
        if policy.contains(path) { continue; }
        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or_default();
        let kind = ["gguf", "safetensors", "onnx"].into_iter()
            .find(|s| s.eq_ignore_ascii_case(ext)).unwrap_or("blob");
        let group = groups.entry(kind).or_default();
        group.0 += 1;
        group.1 = group.1.saturating_add(row.get(0)?);
    }
    Ok(Value::Array(groups.into_iter().map(|(format, (files, bytes))| {
        json!({"format":format, "files":files, "logicalBytes":bytes.to_string()})
    }).collect()))
}

fn call(name: &str, store: &ExclusionStore, data: &Path) -> Result<Value, &'static str> {
    let directory = store.directory();
    let grants = read(&directory)?;
    let result = match name {
        RESOURCES if grants.resources => resources(),
        BUDGETS if grants.budgets => crate::budgets::shared(&directory, sample).map_err(|_| UNAVAILABLE)?,
        MODELS if grants.models => {
            let policy = crate::scan_policy(store).map_err(|_| UNAVAILABLE)?;
            let (report, index) = SavedScanStore::new(data.join("last-scan"))
                .load().map_err(|_| UNAVAILABLE)?.ok_or("Save a new scan in Roomit first.")?;
            if report.model_groups.is_none() { return Err("Run a new scan in Roomit first."); }
            let db = Connection::open_with_flags(&index.database, OpenFlags::SQLITE_OPEN_READ_ONLY)
                .map_err(|_| UNAVAILABLE)?;
            json!({"scannedAtMs":report.scanned_at_ms, "scope":report.report.scope,
                "partial":!report.report.total_size_complete || report.skipped_models > 0,
                "formats":formats(&db, &policy).map_err(|_| UNAVAILABLE)?})
        }
        UNUSED => {
            let path = grants.project.as_ref().ok_or(DISABLED)?;
            let policy = crate::scan_policy(store).map_err(|_| UNAVAILABLE)?;
            if project_root(path, &policy)? != *path || Some(folder_id(path)?) != grants.identity {
                return Err(UNAVAILABLE);
            }
            let mut report = crate::unused::analyze(path, &policy).map_err(|_| UNAVAILABLE)?;
            if Some(folder_id(path)?) != grants.identity { return Err(UNAVAILABLE); }
            let count = report.candidates.len();
            report.candidates.truncate(500);
            json!({"checked":report.checked, "files":report.files, "partial":report.partial,
                "skipped":report.skipped, "candidateCount":count, "candidates":report.candidates,
                "truncated":count > report.candidates.len(), "manualReviewRequired":true})
        }
        _ => return Err(DISABLED),
    };
    // Revocation also covers a request that was running when the user saved.
    if read(&directory)? != grants { return Err(DISABLED); }
    Ok(result)
}

pub(super) fn run() {
    let (Some(config), Some(data)) = (dirs::config_dir(), dirs::data_local_dir()) else { return; };
    let id = "dev.roomit.desktop";
    let store = ExclusionStore::new(config.join(id));
    let data = data.join(id);
    let _ = protocol::serve(io::stdin().lock(), io::stdout().lock(), |name| call(name, &store, &data));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previous_live_consent_does_not_grant_tool_access() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let store = ExclusionStore::new(root.to_owned());
        fs::write(root.join(ACCESS),r#"{"resources":true,"models":false,"project":null}"#).unwrap();
        assert_eq!(call(BUDGETS,&store,root),Err(DISABLED));
        save(&store,Grants { budgets:true, ..Default::default() }).unwrap();
        assert_eq!(call(RESOURCES,&store,root),Err(DISABLED));
        assert_eq!(call(BUDGETS,&store,root).unwrap()["mode"],"advisory");
        save(&store,Grants::default()).unwrap();
        assert_eq!(call(BUDGETS,&store,root),Err(DISABLED));
    }

    fn project_fixture() -> tempfile::TempDir {
        // macOS puts temporary files under /private, which real project grants must reject.
        #[cfg(target_os = "macos")]
        return tempfile::tempdir_in(computer::user_home().unwrap()).unwrap();
        #[cfg(not(target_os = "macos"))]
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn opt_in_and_revoke_without_restart() {
        let dir = project_fixture();
        let root = dir.path();
        let store = ExclusionStore::new(root.to_owned());
        for name in [MODELS, RESOURCES, UNUSED, BUDGETS] {
            assert_eq!(call(name, &store, root), Err(DISABLED));
        }
        let project = root.join("private-project");
        fs::create_dir(&project).unwrap();
        fs::write(project.join("package.json"), r#"{"dependencies":{"used":"1","forgotten":"2"}}"#).unwrap();
        fs::write(project.join("app.js"), "import 'used'; // confidential").unwrap();
        let project = dunce::canonicalize(project).unwrap();
        let grants = Grants { project:Some(project.clone()), ..Default::default() };
        save(&store, grants).unwrap();
        let output = call(UNUSED, &store, root).unwrap();
        assert_eq!(output["candidates"][0]["name"], "forgotten");
        assert!(!output.to_string().contains("private-project"));
        assert!(!output.to_string().contains("confidential"));
        assert_eq!(call(RESOURCES, &store, root), Err(DISABLED));
        store.change(vec![project.to_string_lossy().to_string()], None).unwrap();
        assert!(call(UNUSED, &store, root).is_err());
        persist(root, &Grants::default()).unwrap();
        assert_eq!(call(UNUSED, &store, root), Err(DISABLED));
        fs::write(root.join(ACCESS), "invalid").unwrap();
        assert!(call(RESOURCES, &store, root).is_err());
    }

    #[test]
    fn missing_drive_allows_revocation_and_replacement_is_not_shared() {
        let dir = project_fixture();
        let root = dunce::canonicalize(dir.path()).unwrap();
        let store = ExclusionStore::new(root.clone());
        let project = root.join("project");
        let create = || {
            fs::create_dir(&project).unwrap();
            fs::write(project.join("package.json"), "{}").unwrap();
        };
        create();
        let mut grants = save(&store, Grants {
            project:Some(project.clone()), models:true, ..Default::default()
        }).unwrap();
        fs::rename(&project, root.join("offline")).unwrap();
        grants.models = false;
        save(&store, grants).unwrap();
        assert_eq!(call(MODELS, &store, &root), Err(DISABLED));
        create();
        assert_eq!(call(UNUSED, &store, &root), Err(UNAVAILABLE));
    }

    #[test]
    fn summaries_hide_paths_and_respect_current_exclusions() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE model_files(bytes INTEGER, path TEXT)").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let private = dir.path().join("secret");
        for (parent, file) in [(dir.path(),"one.gguf"), (dir.path(),"two.GGUF"), (&private,"hidden.onnx")] {
            db.execute("INSERT INTO model_files VALUES(9,?1)", [parent.join(file).to_str().unwrap()]).unwrap();
        }
        let policy = roomit_core::Exclusions::new(&[private], false);
        assert_eq!(formats(&db, &policy).unwrap(), json!([{"format":"gguf","files":2,"logicalBytes":"18"}]));
    }
}
