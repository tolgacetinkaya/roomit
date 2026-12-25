//! Persistent opt-in locations are separate from exclusions and scan history.
use crate::{ai, computer, disk_usage, exclusions::ExclusionStore, saved_scan::SavedScanStore, ScanRegistry};
use roomit_core::Exclusions;
use serde::{Deserialize, Serialize};
use std::{collections::{BTreeMap, HashSet}, fs, io::{self,Write}, path::{Path, PathBuf}};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all="camelCase", deny_unknown_fields)]
pub(crate) struct Location {
    pub tool_id: String,
    pub path: PathBuf,
}

#[derive(Serialize)]
#[serde(rename_all="camelCase")]
pub(crate) struct View {
    #[serde(flatten)] location: Location,
    status: &'static str,
}

pub(crate) fn load(directory: &Path) -> Result<Vec<Location>, String> {
    let data = match fs::read(directory.join("ai-locations.json")) {
        Ok(data) => data,
        Err(e) if e.kind()==std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(format!("Could not read AI locations: {e}")),
    };
    let locations: Vec<Location> = serde_json::from_slice(&data)
        .map_err(|e|format!("Could not read AI locations. The settings file was preserved. {e}"))?;
    for entry in &locations {
        ai::tool_name(Some(&entry.tool_id))?;
    }
    Ok(locations)
}

fn persist(directory: &Path, entries: &[Location]) -> Result<(), String> {
    fs::create_dir_all(directory).map_err(|e| e.to_string())?;
    let mut temp = tempfile::NamedTempFile::new_in(directory).map_err(|e| e.to_string())?;
    serde_json::to_writer_pretty(temp.as_file_mut(), entries).map_err(|e| e.to_string())?;
    temp.flush().and_then(|_|temp.as_file().sync_all()).map_err(|e|e.to_string())?;
    temp.persist(directory.join("ai-locations.json")).map_err(|e|e.to_string())?;
    Ok(())
}

pub(crate) struct Policy<'a> {
    pub home: &'a Path,
    pub excluded: &'a Exclusions,
}

impl Policy<'_> {
    // Revalidate ancestors on every scan. A removable drive may be gone or
    // a previously selected directory may have become a redirection.
    pub(crate) fn resolve(&self, path: &Path) -> Result<PathBuf, &'static str> {
        if !path.is_absolute() || path.parent().is_none() || self.home.starts_with(path)
            || path.to_string_lossy().starts_with(r"\\") || path.to_string_lossy().starts_with("//")
            || path.starts_with("/Network") || path.components().any(|c| c==std::path::Component::ParentDir) {
            return Err("unsafe");
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            let drive: Vec<u16> = path.ancestors().last().unwrap().as_os_str().encode_wide().chain([0]).collect();
            // Only removable and fixed local drives.
            if !matches!(unsafe {windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(drive.as_ptr())}, 2|3) {
                return Err("unavailable");
            }
        }
        #[cfg(target_os="macos")]
        if path.starts_with("/Volumes") {
            let mount = path.ancestors().find(|p|p.parent()==Some(Path::new("/Volumes"))).ok_or("unsafe")?;
            if mount==path || !computer::computer_roots().is_ok_and(|volumes|volumes.contains(&mount.to_path_buf())) {
                return Err("unavailable");
            }
        }
        if self.excluded.contains(path) {return Err("excluded");}
        if !disk_usage::directory(path,self.excluded,&mut 0) {return Err("unavailable");}
        let resolved = dunce::canonicalize(path).map_err(|_|"unavailable")?;
        if self.excluded.contains(&resolved) {return Err("excluded");}
        if self.home.starts_with(&resolved) || resolved.parent().is_none() {return Err("unsafe");}
        fs::read_dir(&resolved).map_err(|_|"unavailable")?;
        Ok(resolved)
    }
}

fn edit(directory:&Path, policy:&Policy, tool:&str, add:Vec<PathBuf>, remove:Option<PathBuf>) -> Result<(),String> {
    let name = ai::tool_name(Some(tool))?.unwrap();
    let mut entries = load(directory)?;
    if let Some(path) = remove {
        // Removing a mapping must also work while its drive is disconnected.
        entries.retain(|e| e.tool_id!=tool || e.path!=path);
    }
    let known = ai::known_owners(policy.home,None);
    for path in add {
        let path = policy.resolve(&path).map_err(|reason|match reason {
            "excluded"=>"This folder is excluded. Check your exclusions first.",
            "unsafe"=>"Choose a local subfolder outside protected locations.",
            _=>"Choose an accessible local folder directly. Links and network drives are unsupported.",
        })?;
        if let Some(owner) = known.get(&path) {
            if owner==&name {return Err("This folder is already detected automatically.".into())}
            return Err(format!("This folder is already detected for {owner}."));
        }
        if let Some(existing) = entries.iter().find(|e|e.path==path) {
            if existing.tool_id==tool {continue}
            let owner = ai::tool_name(Some(&existing.tool_id))?.unwrap();
            return Err(format!("Already linked to {owner}. Unlink the folder before assigning it again."));
        }
        entries.push(Location{tool_id:tool.into(),path});
    }
    entries.sort_by(|a,b|a.path.cmp(&b.path));
    persist(directory,&entries)
}

#[tauri::command]
pub(crate) async fn ai_locations(
    tool_id: Option<String>, add: Vec<PathBuf>, remove: Option<PathBuf>,
    store:tauri::State<'_,ExclusionStore>, saved:tauri::State<'_,SavedScanStore>, scans:tauri::State<'_,ScanRegistry>,
) -> Result<Vec<View>,String> {
    let store=store.inner().clone();
    let saved=saved.directory.clone();
    let scans=scans.inner().clone();
    tauri::async_runtime::spawn_blocking(move||{
        let directory=store.directory();
        let home=computer::user_home().ok_or("Home folder unavailable.")?;
        let mut paths=crate::exclusions::automatic_paths().0;
        paths.extend([directory.clone(),saved]);
        let _lease=if tool_id.is_some() {Some(scans.begin("change-ai-locations".into())?)} else {None};
        paths.extend(store.paths()?.into_iter().map(PathBuf::from));
        let excluded=Exclusions::new(&paths,cfg!(target_os="macos"));
        let policy=Policy{home:&home,excluded:&excluded};
        if let Some(id)=tool_id {edit(&directory,&policy,&id,add,remove)?;}
        Ok(load(&directory)?.into_iter().map(|location|{
            let status=policy.resolve(&location.path).err().unwrap_or("ready");
            View{location,status}
        }).collect())
    }).await.map_err(|_|"Could not load AI locations.".to_string())?
}

#[derive(Default)]
pub(crate) struct Plan {
    pub owners: BTreeMap<PathBuf,String>,
    pub blocked: Vec<PathBuf>,
    pub unavailable: Vec<Location>,
}

impl Plan {
    pub fn build(policy:&Policy, tool:Option<&str>, saved:Vec<Location>) -> Result<Self,String> {
        ai::tool_name(tool)?;
        let mut owners=ai::primary_owners(policy.home,tool);
        if tool.is_some() && !saved.is_empty() {
            // A custom parent must not absorb another app's built-in root.
            for (path,name) in ai::primary_owners(policy.home,None) {
                owners.entry(path).or_insert(name);
            }
        }
        let mut plan=Self::default();
        let applies=|id:&str|tool.is_none_or(|selected|selected==id);
        for item in saved {
            let name=ai::tool_name(Some(&item.tool_id))?.unwrap();
            match policy.resolve(&item.path) {
                Ok(path) if path==item.path => {
                    owners.insert(path,name);
                }
                Err("excluded") => (),
                _ if applies(&item.tool_id) => plan.unavailable.push(item),
                _ => (),
            }
        }
        // Keep each ownership boundary. Collapse a descendant only when its
        // nearest registered ancestor already belongs to the same application.
        let selected=ai::tool_name(tool)?;
        for (path,name) in &owners {
            let parent=path.ancestors().skip(1).find_map(|p|owners.get(p));
            if parent==Some(name) {continue}
            if let Some(target)=&selected {
                if target!=name {
                    if parent==Some(target) {plan.blocked.push(path.clone());}
                    continue;
                }
            }
            plan.owners.insert(path.clone(),name.clone());
        }
        if plan.owners.is_empty() {
            return Err(if !plan.unavailable.is_empty() {
                "Saved AI folders are unavailable. Reconnect the drive or check Custom storage locations."
            } else {"No accessible AI data folders found. Check exclusions or add a custom storage location."}.into());
        }
        Ok(plan)
    }

    pub fn configure(&self, writer:&mut crate::size_index::IndexWriter) {
        let catalog=crate::inventory::catalog();
        writer.category_roots=self.owners.iter().filter_map(|(path,name)|{
            let tool=catalog.iter().find(|t|&t.name==name)?;
            Some((path.clone(),tool.id.clone()))
        }).collect();
        writer.category_roots.sort_by_key(|(p,_)|std::cmp::Reverse(p.components().count()));
    }

    pub fn note_missing(&self, report:&mut roomit_core::InspectionReport) {
        for entry in &self.unavailable {
            let message=format!("Custom AI folder unavailable: {}. Reconnect the drive and rescan.",entry.path.display());
            report.total_size_complete=false;
            report.stats.errors+=1;
            report.warnings.push(message.clone());
            report.roots.push(roomit_core::RootReport {
                path:roomit_core::display_path(&entry.path),status:roomit_core::RootStatus::Failed,
                size_complete:false,logical_bytes:0,error:Some(message),
            });
        }
    }
}

/// Filter before the core accumulates directory, category and index totals.
pub(crate) struct AiSink<'a> {
    writer:&'a mut crate::size_index::IndexWriter,
    boundaries:HashSet<PathBuf>,
    links:HashSet<(u64,u64)>,
}

impl<'a> AiSink<'a> {
    pub fn new(plan:&Plan, writer:&'a mut crate::size_index::IndexWriter) -> Self {
        plan.configure(writer);
        let boundaries=plan.owners.keys().chain(&plan.blocked).map(|p|p.canonicalize().unwrap_or_else(|_|p.clone())).collect();
        Self{writer,boundaries,links:HashSet::new()}
    }
}

impl roomit_core::SizeSink for AiSink<'_> {
    fn include(&mut self,path:&Path,meta:&fs::Metadata)->io::Result<bool>{
        if meta.is_dir() {return Ok(!self.boundaries.contains(path));}
        if !meta.is_file() {return Ok(true);}
        Ok(disk_usage::measure(path,meta,&mut self.links,false)?.is_some())
    }
    fn record(&mut self,entry:&roomit_core::SizedEntry)->io::Result<()> {
        self.writer.record(entry)
    }
}

#[cfg(test)]
mod tests;
