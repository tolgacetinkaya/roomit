use crate::{computer, development, exclusions, workspaces, ScanRegistry};
use roomit_core::Exclusions;
use serde::Serialize;
use std::{
    collections::{BTreeSet, HashSet}, fs, io, path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering}, time::{Duration, Instant},
};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

const CODE: &str = "Visual Studio Code";
const STUDIO: &str = "Android Studio";
const XCODE: &str = "Xcode";
const SHARED: &str = "shared";

#[derive(Serialize)]
pub(crate) struct Report {
    folders: Vec<Folder>,
    projects: BTreeSet<(String, PathBuf)>,
    skipped: usize,
    duplicates: usize,
}

#[derive(Serialize)]
struct Folder {
    owner: &'static str,
    kind: &'static str,
    path: PathBuf,
    bytes: String,
    partial: bool,
}

struct Scan<'a> {
    policy: &'a Exclusions,
    cancel: &'a AtomicBool,
    roots: Vec<PathBuf>,
    links: HashSet<(u64, u64)>,
    report: Report,
}

fn protected(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & (0x400 | 4) != 0
    }
    #[cfg(not(windows))]
    { meta.is_symlink() }
}

// Only files with multiple names need a retained identity. Never read contents.
fn measure(path: &Path, meta: &fs::Metadata, links: &mut HashSet<(u64,u64)>) -> io::Result<Option<u64>> {
    #[cfg(windows)]
    let (size, count, volume, id) = {
        use std::os::windows::fs::OpenOptionsExt;
        let file = fs::OpenOptions::new().access_mode(0x80).custom_flags(0x00200000).open(path)?;
        let info = winapi_util::file::information(&file)?;
        if info.file_attributes() & (0x400 | 4) != 0 || info.file_size() != meta.len() {
            return Err(io::Error::other("File changed"));
        }
        (info.file_size(), info.number_of_links(), info.volume_serial_number(), info.file_index())
    };
    #[cfg(unix)]
    let (size, count, volume, id) = {
        use std::os::unix::fs::MetadataExt;
        let _ = path;
        (meta.len(), meta.nlink(), meta.dev(), meta.ino())
    };
    if count > 1 && id == 0 { return Err(io::Error::other("Missing file identity")); }
    Ok((count <= 1 || links.insert((volume, id))).then_some(size))
}

impl<'a> Scan<'a> {
    fn new(policy: &'a Exclusions, cancel: &'a AtomicBool) -> Self {
        Self {
            policy, cancel, roots: Vec::new(), links: HashSet::new(),
            report: Report { folders: vec![], projects: BTreeSet::new(), skipped: 0, duplicates: 0 },
        }
    }

    fn check(&self) -> Result<(), String> {
        if self.cancel.load(Ordering::Relaxed) { Err("Measurement cancelled.".into()) } else { Ok(()) }
    }

    // Skip missing optional locations. Reject redirections even in parent directories.
    fn directory(&mut self, path: &Path) -> bool {
        if !path.is_absolute() || path.parent().is_none() || self.policy.contains(path)
            || path.to_string_lossy().starts_with(r"\\") || path.to_string_lossy().starts_with("//") || path.starts_with("/Network")
            || path.components().any(|c| c == std::path::Component::ParentDir) { return false; }
        for parent in path.ancestors().take_while(|p| p.parent().is_some()).collect::<Vec<_>>().into_iter().rev() {
            match fs::symlink_metadata(parent) {
                Ok(meta) if meta.is_dir() && !protected(&meta) => (),
                Err(e) if e.kind() == io::ErrorKind::NotFound => return false,
                _ => { self.report.skipped += 1; return false; }
            }
        }
        true
    }

    fn add(&mut self, owner: &'static str, kind: &'static str, path: PathBuf) {
        if !self.directory(&path) { return; }
        let Some(path) = workspaces::local_path(&path, self.policy) else {
            self.report.skipped += 1; return;
        };
        if self.roots.iter().any(|p| path.starts_with(p)) { return; }
        self.roots.push(path.clone());
        self.report.folders.push(Folder {owner, kind, path, bytes: "0".into(), partial: false});
    }

    fn studio(&mut self, base: &Path, kind: &'static str) {
        let google = base.join("Google");
        if !self.directory(&google) { return; }
        let Ok(entries) = fs::read_dir(google) else { self.report.skipped += 1; return };
        for entry in entries {
            let Ok(entry) = entry else {self.report.skipped += 1; continue};
            let name = entry.file_name();
            let Some(version) = name.to_str().and_then(|s| s.strip_prefix("AndroidStudio")) else {continue};
            let version = version.strip_prefix("Preview").unwrap_or(version);
            if version.starts_with(|c: char| c.is_ascii_digit()) {
                self.add(STUDIO, kind, entry.path());
            }
        }
    }

    fn locations(&mut self, home: &Path, config: &Path, cache: &Path, mac: bool) {
        for (name, extensions) in [("Code", ".vscode"), ("Code - Insiders", ".vscode-insiders")] {
            self.add(CODE, "extensions", home.join(extensions).join("extensions"));
            for child in ["Cache", "CachedData", "Code Cache", "GPUCache", "CachedExtensionVSIXs", "CachedProfilesData", "Service Worker/CacheStorage"] {
                self.add(CODE, "cache", config.join(name).join(child));
            }
            self.add(CODE, "workspace", config.join(name).join("User/workspaceStorage"));
            self.add(CODE, "global", config.join(name).join("User/globalStorage"));
            self.add(CODE, "logs", config.join(name).join("logs"));
        }
        self.studio(config, "settings");
        self.studio(cache, "system");
        self.add(SHARED, "sdk", if mac { home.join("Library/Android/sdk") } else { cache.join("Android/Sdk") });
        self.add(SHARED, "gradle", home.join(".gradle/caches"));
        self.add(SHARED, "gradleDist", home.join(".gradle/wrapper/dists"));
        if mac {
            self.studio(&home.join("Library/Logs"), "logs");
            let xcode = home.join("Library/Developer/Xcode");
            for (child, kind) in [("DerivedData","derived"), ("Archives","archives"), ("iOS DeviceSupport","symbols"), ("UserData","user")] {
                self.add(XCODE, kind, xcode.join(child));
            }
            self.add(XCODE, "cache", cache.join("com.apple.dt.Xcode"));
        }
    }

    fn projects(&mut self) -> Result<(), String> {
        let mut system = System::new();
        system.refresh_processes_specifics(ProcessesToUpdate::All, true,
            ProcessRefreshKind::nothing().with_cwd(UpdateKind::Always).with_exe(UpdateKind::Always).without_tasks());
        for process in system.processes().values() {
            self.check()?;
            let (Some(cwd), Some(exe)) = (process.cwd(), process.exe().and_then(Path::to_str)) else {continue};
            let Some((_, owner)) = development::identity(&process.name().to_string_lossy(), exe) else {continue};
            if !matches!(owner.as_str(), CODE | STUDIO | XCODE) {continue}
            self.project(&owner, cwd);
        }
        Ok(())
    }

    fn project(&mut self, owner: &str, cwd: &Path) {
        let Some(path) = workspaces::project_folder(cwd, self.policy, false) else {return};
        if path.ends_with("resources/app") || path.ends_with("Resources/app") {return}
        if !self.report.projects.insert((owner.into(), path.clone())) {return}
        if owner == STUDIO && ["build.gradle", "build.gradle.kts", "settings.gradle", "settings.gradle.kts"]
            .iter().map(|f| path.join(f)).any(|p| !self.policy.contains(&p) && p.is_file()) {
            for child in ["build", "app/build"] {
                self.add(SHARED, "output", path.join(child));
            }
        }
    }

    fn run(mut self, mut progress: impl FnMut(u64)) -> Result<Report, String> {
        self.check()?;
        let mut visited = 0;
        let mut last = Instant::now();
        for index in 0..self.roots.len() {
            let before = self.report.skipped;
            let mut bytes = 0u64;
            let mut stack = vec![self.roots[index].clone()];
            while let Some(dir) = stack.pop() {
                self.check()?;
                if !fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir() && !protected(&m)) {
                    self.report.skipped += 1;
                    continue;
                }
                let Ok(entries) = fs::read_dir(dir) else { self.report.skipped += 1; continue };
                for entry in entries {
                    self.check()?;
                    visited += 1;
                    if visited % 128 == 0 && last.elapsed() >= Duration::from_millis(250) {
                        progress(visited);
                        last = Instant::now();
                    }
                    let Ok(entry) = entry else { self.report.skipped += 1; continue };
                    let path = entry.path();
                    if self.policy.contains(&path) {continue}
                    let Ok(meta) = entry.metadata() else { self.report.skipped += 1; continue };
                    if protected(&meta) { self.report.skipped += 1; continue; }
                    if meta.is_dir() {
                        // A more specific root may already own this subtree.
                        if !self.roots.contains(&path) { stack.push(path); }
                    } else if meta.is_file() {
                        match measure(&path, &meta, &mut self.links) {
                            Ok(Some(size)) => bytes = bytes.saturating_add(size),
                            Ok(None) => self.report.duplicates += 1,
                            Err(_) => self.report.skipped += 1,
                        }
                    }
                }
            }
            let row = &mut self.report.folders[index];
            row.bytes = bytes.to_string();
            row.partial = before != self.report.skipped;
        }
        self.check()?;
        Ok(self.report)
    }
}

#[tauri::command]
pub(crate) async fn ide_storage(
    scan_id: String, on_progress: tauri::ipc::Channel<u64>,
    state: tauri::State<'_, ScanRegistry>, store: tauri::State<'_, exclusions::ExclusionStore>,
) -> Result<Report, String> {
    let lease = state.begin(scan_id)?;
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let home = computer::user_home().ok_or("Home folder unavailable")?;
        let mut paths: Vec<PathBuf> = store.paths()?.into_iter().map(PathBuf::from).collect();
        paths.extend(exclusions::automatic_paths().0);
        let policy = Exclusions::new(&paths, cfg!(target_os="macos"));
        let mut scan = Scan::new(&policy, &lease.cancel);
        #[cfg(windows)]
        scan.locations(&home,
            &std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| home.join("AppData/Roaming")),
            &std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| home.join("AppData/Local")), false);
        #[cfg(target_os = "macos")]
        scan.locations(&home, &home.join("Library/Application Support"), &home.join("Library/Caches"), true);
        scan.projects()?;
        let result = scan.run(|count| { let _ = on_progress.send(count); });
        drop(lease);
        result
    }).await.map_err(|_| "Could not measure editor data.".to_owned())?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(root: &Path, relative: &str) -> PathBuf {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"data").unwrap();
        path
    }

    #[test]
    fn windows_layout_measures_only_known_folders_and_respects_exclusions() {
        let temp = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(temp.path()).unwrap();
        fixture(&root, "config/Code/Cache/blob");
        fixture(&root, ".vscode/extensions/plugin/file");
        fixture(&root, "config/Code/User/settings.json");
        fixture(&root, "cache/Google/AndroidStudioPreview2026.1/index");
        fixture(&root, "cache/Google/AndroidStudio-unrelated/file");
        fixture(&root, "config/Google/AndroidStudio2025.2/plugins/plugin");
        fixture(&root, "cache/Android/Sdk/platforms/data");
        fixture(&root, "cache/Android/Sdk/private/file");
        fixture(&root, ".gradle/caches/ignored");
        let policy = Exclusions::new(&[root.join("cache/Android/Sdk/private"),root.join(".gradle")], false);
        let cancel = AtomicBool::new(false);
        let mut scan = Scan::new(&policy, &cancel);
        scan.locations(&root, &root.join("config"), &root.join("cache"), false);
        let report = scan.run(|_|{}).unwrap();
        assert_eq!(report.folders.len(),5);
        assert_eq!(report.folders.iter().filter(|r| r.owner == CODE).count(),2);
        assert_eq!(report.folders.iter().filter(|r| r.owner == STUDIO).count(),2);
        assert!(report.folders.iter().all(|r| r.bytes == "4" && !r.partial));
    }

    #[test]
    fn mac_layout_separates_xcode_android_and_shared_data_without_simulators() {
        let temp = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(temp.path()).unwrap();
        for file in ["Library/Developer/Xcode/DerivedData/demo/build", "Library/Developer/Xcode/Archives/archive",
            "Library/Developer/CoreSimulator/Devices/data", "Library/Logs/Google/AndroidStudio2025.1/log",
            "Library/Application Support/Code/User/workspaceStorage/file", "Library/Android/sdk/tools/tool"] {
            fixture(&root,file);
        }
        let policy = Exclusions::new(&[], true);
        let cancel = AtomicBool::new(false);
        let mut scan = Scan::new(&policy, &cancel);
        scan.locations(&root, &root.join("Library/Application Support"), &root.join("Library/Caches"), true);
        let report = scan.run(|_|{}).unwrap();
        assert_eq!(report.folders.len(),5);
        assert_eq!(report.folders.iter().filter(|r| r.owner == XCODE).count(),2);
        assert_eq!(report.folders.iter().filter(|r| r.owner == SHARED).count(),1);
    }

    #[test]
    fn project_evidence_does_not_duplicate_build_outputs_or_claim_other_projects() {
        let temp = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(temp.path()).unwrap();
        fixture(&root, "demo/settings.gradle.kts");
        fixture(&root, "demo/app/build/classes/output");
        fixture(&root, "other/Package.swift");
        fixture(&root, "other/build/ignored");
        let policy = Exclusions::new(&[],false);
        let cancel = AtomicBool::new(false);
        let mut scan = Scan::new(&policy,&cancel);
        scan.project(STUDIO,&root.join("demo/app"));
        scan.project(STUDIO,&root.join("demo"));
        scan.project(XCODE,&root.join("other"));
        let report = scan.run(|_|{}).unwrap();
        assert_eq!(report.projects.len(),2);
        assert_eq!(report.folders.len(),1);
        assert_eq!(report.folders[0].owner,SHARED);
        assert_eq!(report.folders[0].bytes,"4");
    }

    #[test]
    fn aliases_and_nested_roots_count_once_and_cancellation_discards_results() {
        let temp = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(temp.path()).unwrap();
        let file = fixture(&root, "sdk/nested/file");
        fs::hard_link(file,root.join("sdk/link")).unwrap();
        let policy = Exclusions::new(&[],false);
        let cancel = AtomicBool::new(false);
        let mut scan = Scan::new(&policy,&cancel);
        scan.add(CODE,"cache",root.join("sdk/nested"));
        scan.add(SHARED,"sdk",root.join("sdk"));
        scan.add(STUDIO,"system",root.join("sdk"));
        let report = scan.run(|_|{}).unwrap();
        assert_eq!(report.folders.len(),2);
        assert_eq!(report.folders[0].bytes,"4");
        assert_eq!(report.folders[1].bytes,"0");
        assert_eq!(report.duplicates,1);
        cancel.store(true,Ordering::Relaxed);
        assert!(Scan::new(&policy,&cancel).run(|_|{}).is_err());
    }
}
