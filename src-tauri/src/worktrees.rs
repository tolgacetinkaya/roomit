//! On-demand linked checkout inventory. Git records membership, not the creator.
use crate::{computer, disk_usage, exclusions, inventory, locations::Policy, saved_scan::SavedScanStore, workspaces, ScanRegistry};
use roomit_core::Exclusions;
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs, io::Read, path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering}, time::{Duration, Instant},
};

#[derive(Default, Serialize)]
pub(crate) struct Report {
    rows: Vec<Row>,
    skipped: usize,
    duplicates: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    project: PathBuf,
    path: PathBuf,
    tool: Option<&'static str>,
    used_by: BTreeSet<String>,
    duplicate_links: usize,
    bytes: String,
    allocated: Option<String>,
    partial: bool,
}

struct Scan<'a> {
    policy: Policy<'a>,
    cancel: &'a AtomicBool,
    managed: Vec<(PathBuf, &'static str)>,
    projects: BTreeSet<PathBuf>,
    usage: BTreeMap<PathBuf, BTreeSet<String>>,
    roots: BTreeMap<PathBuf, PathBuf>,
    report: Report,
}

// Resolve relative Git pointers without traversing a path before policy checks.
fn pointer(base: &Path, value: &str) -> Option<PathBuf> {
    let target = Path::new(value);
    let mut path = if target.is_absolute() { PathBuf::new() } else { base.to_owned() };
    for part in target.components() {
        match part {
            Component::ParentDir => { if !path.pop() { return None; } }
            Component::CurDir => (),
            _ => path.push(part),
        }
    }
    path.is_absolute().then_some(path)
}

impl<'a> Scan<'a> {
    fn new(policy: Policy<'a>, cancel: &'a AtomicBool) -> Self {
        Self {
            policy, cancel, managed: Vec::new(), projects: BTreeSet::new(),
            usage: BTreeMap::new(), roots: BTreeMap::new(), report: Report::default(),
        }
    }

    fn check(&self) -> Result<(), String> {
        if self.cancel.load(Ordering::Relaxed) { Err("Measurement cancelled.".into()) } else { Ok(()) }
    }

    // Read only small Git pointer files in already validated directories.
    fn reference(&self, directory: &Path, name: &str) -> Option<String> {
        let path = directory.join(name);
        if self.policy.excluded.contains(&path) { return None; }
        let meta = fs::symlink_metadata(&path).ok()?;
        if !meta.is_file() || disk_usage::protected(&meta) || meta.len() > 32768 { return None; }
        let mut value = String::new();
        fs::File::open(path).ok()?.take(32769).read_to_string(&mut value).ok()?;
        let line = value.trim_end_matches(['\r','\n']);
        if line.len()>32768 || line.is_empty() || line.contains(['\r','\n','\0']) { return None; }
        Some(line.into())
    }

    fn admin_for(&self, path: &Path) -> Option<PathBuf> {
        let file = self.reference(path, ".git")?;
        let admin = pointer(path, file.strip_prefix("gitdir: ")?)?;
        if !admin.parent()?.ends_with(".git/worktrees") { return None; }
        self.policy.resolve(&admin).ok()
    }

    // Require both pointers and the common directory to agree. A submodule,
    // orphaned registration or arbitrary .git file is not a linked worktree.
    fn checkout(&self, admin: &Path) -> Option<PathBuf> {
        let common = admin.parent()?.parent()?;
        let declared = pointer(admin, &self.reference(admin, "commondir")?)?;
        if declared != common || self.reference(admin, "HEAD").is_none() { return None; }
        let marker = pointer(admin, &self.reference(admin, "gitdir")?)?;
        if marker.file_name()? != ".git" { return None; }
        let path = self.policy.resolve(marker.parent()?).ok()?;
        if path.starts_with(common) || common.starts_with(&path) || self.admin_for(&path)? != admin { return None; }
        Some(path)
    }

    // A project can be a package several levels below the checkout.
    fn seed(&mut self, path: &Path, tools: BTreeSet<String>) {
        let Ok(path) = self.policy.resolve(path) else { return };
        for dir in path.ancestors().take_while(|p| p.parent().is_some()) {
            let marker = dir.join(".git");
            if self.policy.excluded.contains(&marker) { return; }
            let Ok(meta) = fs::symlink_metadata(&marker) else { continue };
            if disk_usage::protected(&meta) { return; }
            if meta.is_dir() {
                self.projects.insert(dir.to_owned());
            } else if meta.is_file() {
                let Some(admin) = self.admin_for(dir) else { return };
                if self.checkout(&admin).as_deref()!=Some(dir) { return; }
                if let Some(project) = admin.ancestors().nth(3) {
                    self.projects.insert(project.to_owned());
                    self.usage.entry(dir.to_owned()).or_default().extend(tools);
                }
            }
            return;
        }
    }

    fn managed_locations(&mut self) -> Result<(),String> {
        let home = self.policy.home;
        let mut locations = vec![
            (home.join(".codex/worktrees"), "Codex"),
            (home.join(".cursor/worktrees"), "Cursor"),
            (home.join(".local/share/opencode/worktree"), "OpenCode"),
        ];
        if let Some(dir) = std::env::var_os("CODEX_HOME").filter(|_| computer::user_home().as_deref()==Some(home)) {
            locations.push((PathBuf::from(dir).join("worktrees"), "Codex"));
        }
        for (base, name) in locations {
            let Ok(base) = self.policy.resolve(&base) else {continue};
            if self.managed.iter().any(|(p,t)| p==&base && *t==name) {continue;}
            self.managed.push((base.clone(),name));
            // Look for <root>/<checkout> and <root>/<id>/<checkout> only.
            let mut pending = vec![base.clone()];
            while let Some(folder) = pending.pop() {
                let Ok(entries) = fs::read_dir(&folder) else {self.report.skipped+=1;continue};
                for item in entries {
                    self.check()?;
                    let Ok(item) = item else {self.report.skipped+=1;continue};
                    let path = item.path();
                    if self.policy.excluded.contains(&path) || !item.metadata().is_ok_and(|m|m.is_dir()&&!disk_usage::protected(&m)) {continue;}
                    let marker = path.join(".git");
                    if self.policy.excluded.contains(&marker) {continue;}
                    if fs::symlink_metadata(marker).is_ok() {
                        self.seed(&path,BTreeSet::new());
                    } else if folder==base {
                        pending.push(path);
                    }
                }
            }
        }
        Ok(())
    }

    fn registrations(&mut self) -> Result<(),String> {
        for project in &self.projects {
            self.check()?;
            let git = project.join(".git");
            let Ok(folder)=self.policy.resolve(&git.join("worktrees")) else {continue};
            if self.reference(&git,"HEAD").is_none() {self.report.skipped+=1;continue;}
            let Ok(entries)=fs::read_dir(folder) else {self.report.skipped+=1;continue};
            for entry in entries {
                self.check()?;
                let checkout=entry.ok().and_then(|e| self.policy.resolve(&e.path()).ok())
                    .and_then(|admin|self.checkout(&admin));
                if let Some(path)=checkout {
                    self.roots.insert(path,project.clone());
                } else {
                    self.report.skipped+=1;
                }
            }
        }
        Ok(())
    }

    fn owner(&self, project:&Path, root:&Path) -> Option<&'static str> {
        if root.parent()==Some(project.join(".claude/worktrees").as_path()) {
            return Some("Claude Code");
        }
        // Never inherit the outer checkout's owner for a nested manual worktree.
        if root.ancestors().skip(1).any(|dir|self.roots.contains_key(dir)) {
            return None;
        }
        let mut matches = self.managed.iter()
            .filter(|(base,_)|root.strip_prefix(base).is_ok_and(|p| matches!(p.components().count(),1|2)))
            .map(|(_,name)|*name)
            .collect::<BTreeSet<_>>();
        if matches.len()==1 {matches.pop_first()} else {None}
    }
    fn measure(mut self, mut progress:impl FnMut(u64))->Result<Report,String>{
        self.registrations()?;
        let mut links=HashSet::new();
        let mut visited=0u64;
        let mut last=Instant::now();
        for (root,project) in &self.roots {
            self.check()?;
            let mut bytes=0u64;
            let mut allocated=Some(0u64);
            let before=self.report.skipped;
            let previous_duplicates=self.report.duplicates;
            let mut pending=vec![root.to_owned()];
            #[cfg(unix)]
            let device=fs::symlink_metadata(root).ok().map(|m|std::os::unix::fs::MetadataExt::dev(&m));
            while let Some(dir)=pending.pop() {
                self.check()?;
                if !fs::symlink_metadata(&dir).is_ok_and(|m|m.is_dir()&&!disk_usage::protected(&m)) {
                    self.report.skipped+=1;
                    continue;
                }
                let Ok(entries)=fs::read_dir(dir) else {self.report.skipped+=1;continue};
                for item in entries {
                    self.check()?;
                    visited+=1;
                    if visited%128==0 && last.elapsed()>=Duration::from_millis(200) {
                        progress(visited);
                        last=Instant::now();
                    }
                    let Ok(item)=item else {self.report.skipped+=1;continue};
                    let path=item.path();
                    if item.file_name()==".git" || self.policy.excluded.contains(&path) {continue;}
                    let Ok(meta)=item.metadata() else {self.report.skipped+=1;continue};
                    if disk_usage::protected(&meta) {self.report.skipped+=1;continue;}
                    #[cfg(unix)]
                    if Some(std::os::unix::fs::MetadataExt::dev(&meta))!=device {self.report.skipped+=1;continue;}
                    if meta.is_dir() {
                        if !self.roots.contains_key(&path) {pending.push(path);}
                    } else if meta.is_file() {
                        match disk_usage::measure(&path,&meta,&mut links,true) {
                            Ok(Some((logical,blocks)))=>{
                                bytes=bytes.checked_add(logical).ok_or("Worktree size overflow.")?;
                                allocated=allocated.zip(blocks).and_then(|(sum,n)|sum.checked_add(n));
                            }
                            Ok(None)=>self.report.duplicates+=1,
                            Err(_)=>self.report.skipped+=1,
                        }
                    }
                }
            }
            self.report.rows.push(Row{
                project:project.clone(),path:root.clone(),tool:self.owner(project,root),
                used_by:self.usage.remove(root).unwrap_or_default(),
                duplicate_links:self.report.duplicates-previous_duplicates,
                bytes:bytes.to_string(),allocated:allocated.map(|n|n.to_string()),partial:self.report.skipped!=before,
            });
        }
        self.check()?;
        Ok(self.report)
    }
}

#[tauri::command]
pub(crate) async fn worktree_storage(
    scan_id:String, on_progress:tauri::ipc::Channel<u64>,
    state:tauri::State<'_,ScanRegistry>, store:tauri::State<'_,exclusions::ExclusionStore>,
    saved:tauri::State<'_,SavedScanStore>,
)->Result<Report,String>{
    let lease=state.begin(scan_id)?;
    let store=store.inner().clone();
    let saved=saved.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let home=computer::user_home().ok_or("Home folder unavailable.")?;
        let mut paths:Vec<PathBuf>=store.paths()?.into_iter().map(PathBuf::from).collect();
        paths.extend(exclusions::automatic_paths().0);
        let exclusions=Exclusions::new(&paths,cfg!(target_os="macos"));
        let mut scan=Scan::new(Policy{home:&home,excluded:&exclusions},&lease.cancel);
        scan.managed_locations()?;
        scan.check()?;
        if let Some((last,_))=saved.load()? {
            for project in last.report.projects {
                scan.check()?;
                scan.seed(Path::new(&project.path),BTreeSet::new());
            }
        }
        let discovery=workspaces::discover(Exclusions::new(&paths,cfg!(target_os="macos")),&home,false);
        scan.report.skipped+=discovery.warnings.len();
        let names:BTreeSet<_>=inventory::catalog().into_iter().map(|t|t.name).collect();
        for workspace in discovery.projects {
            scan.check()?;
            let tools=workspace.running.into_iter().chain(workspace.recent).filter(|t|names.contains(t)).collect();
            scan.seed(&workspace.path,tools);
        }
        scan.measure(|count|{let _=on_progress.send(count);})
    }).await.map_err(|_|"Could not inspect linked worktrees.".to_owned())?
}

#[cfg(test)]
mod tests;
