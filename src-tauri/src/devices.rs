//! Passive local inventory. Never invoke adb, simctl or a device launcher.
pub(crate) mod live;
pub(crate) mod removal;
use crate::{computer, disk_usage::{directory, measure, protected}, exclusions, workspaces, ScanRegistry};
use roomit_core::Exclusions;
use serde::Serialize;
use sha2::{Digest,Sha256};
use std::{
    collections::{HashMap,HashSet}, fs, io::Read, path::{Component,Path,PathBuf},
    sync::atomic::{AtomicBool, Ordering}, time::{Duration,Instant},
};

fn key(platform: &str, id: &str) -> String {
    format!("{platform}:{:x}",Sha256::digest(id.as_bytes()))
}

fn udid(id: &str) -> bool {
    id.len()==36 && id.bytes().enumerate().all(|(i,c)| {
        if matches!(i,8|13|18|23) { c==b'-' } else { c.is_ascii_hexdigit() }
    })
}

#[derive(Serialize)]
#[serde(rename_all="camelCase")]
struct Device {
    id: String,
    avd_id: Option<String>,
    descriptor: Option<PathBuf>,
    platform: &'static str,
    name: String,
    runtime: String,
    path: PathBuf,
    capacity: Option<String>,
    booted: Option<bool>,
    disk: Option<Usage>,
}

#[derive(Serialize)]
struct Image {
    name: String,
    path: Option<PathBuf>,
    disk: Option<Usage>,
}

#[derive(Serialize)]
struct AvdLocation {
    path: PathBuf,
    status: &'static str,
}

#[derive(Default,Serialize)]
pub(crate) struct Inventory {
    #[serde(skip)]
    descriptor_dirs: HashSet<PathBuf>,
    devices: Vec<Device>,
    images: Vec<Image>,
    skipped: usize,
    duplicates: usize,
    locations: Vec<AvdLocation>,
}

#[derive(Serialize,Default)]
#[serde(rename_all="camelCase")]
struct Usage {
    logical: String,
    allocated: Option<String>,
    snapshots: String,
    partial: bool,
}

struct Reader<'a> {
    policy: &'a Exclusions,
    cancel: &'a AtomicBool,
    roots: HashSet<PathBuf>,
    links: HashSet<(u64,u64)>,
    report: Inventory,
}

fn values(data: &[u8]) -> HashMap<&str,&str> {
    std::str::from_utf8(data).unwrap_or("").lines().filter_map(|s| {
        let (k,v) = s.trim_start_matches('\u{feff}').split_once('=')?;
        Some((k.trim(),v.trim()))
    }).collect()
}

fn partition(value: &str) -> Option<String> {
    let raw = value.trim().to_ascii_uppercase();
    let raw = raw.trim_end_matches('B');
    let (number,factor) = match raw.as_bytes().last()? {
        b'G' => (&raw[..raw.len()-1],1 << 30),
        b'M' => (&raw[..raw.len()-1],1 << 20),
        b'K' => (&raw[..raw.len()-1],1 << 10),
        _ => (raw,1),
    };
    number.parse::<u64>().ok()?.checked_mul(factor).map(|v|v.to_string())
}

fn image_relative(value: &str) -> Option<PathBuf> {
    let path=PathBuf::from(value.replace('\\',"/"));
    if !path.starts_with("system-images") || path.components().count()!=4 ||
        !path.components().all(|c| matches!(c,Component::Normal(_))) {return None}
    Some(path)
}

impl<'a> Reader<'a> {
    fn new(policy: &'a Exclusions, cancel: &'a AtomicBool) -> Self {
        Self {policy,cancel,roots:HashSet::new(),links:HashSet::new(),report:Inventory::default()}
    }
    fn check(&self) -> Result<(),String> {
        if self.cancel.load(Ordering::Relaxed) {Err("Device measurement cancelled.".into())} else {Ok(())}
    }

    fn folder(&mut self, path: &Path) -> Option<PathBuf> {
        if !directory(path,self.policy,&mut self.report.skipped) {return None}
        workspaces::local_path(path,self.policy)
    }

    fn metadata(&self, path: &Path) -> Option<Vec<u8>> {
        let limit=1024*1024;
        if self.policy.contains(path) {return None}
        let meta=fs::symlink_metadata(path).ok()?;
        if protected(&meta) || !meta.is_file() || meta.len()>limit {return None}
        let mut data=Vec::new();
        fs::File::open(path).ok()?.take(limit+1).read_to_end(&mut data).ok()?;
        (data.len() as u64<=limit).then_some(data)
    }

    fn children(&mut self, path: &Path) -> Vec<PathBuf> {
        let Some(path)=self.folder(path) else {return vec![]};
        let Ok(entries)=fs::read_dir(path) else {self.report.skipped+=1;return vec![]};
        let mut result=Vec::new();
        for entry in entries {
            if self.cancel.load(Ordering::Relaxed) {break}
            match entry {
                Ok(e) if !self.policy.contains(&e.path()) => result.push(e.path()),
                Err(_) => self.report.skipped+=1,
                _ => (),
            }
        }
        result.sort();
        result
    }

    fn android(&mut self, avds: &[PathBuf], sdks: &[PathBuf], selected:&[PathBuf], home:&Path) -> Result<(),String> {
        let mut configs=HashSet::new();
        let mut requested=HashSet::new();
        let policy=crate::locations::Policy{home,excluded:self.policy};
        let mut bases:Vec<_>=avds.iter().map(|p|(p.clone(),None)).collect();
        // Inspect only explicit folders and the conventional project-local child.
        // Re-check exclusions, mount availability and links on every refresh.
        for path in selected {
            self.check()?;
            let index=self.report.locations.len();
            let status=match policy.resolve(path) {
                Ok(root)=>{
                    let nested=policy.resolve(&root.join(".local/avd")).unwrap_or(root);
                    bases.push((nested,Some(index)));
                    "empty"
                }
                Err(reason)=>reason,
            };
            self.report.locations.push(AvdLocation{path:path.clone(),status});
        }
        for (base,custom) in bases {
            for file in self.children(&base) {
                self.check()?;
                if file.extension().is_none_or(|e| e!="ini") {continue}
                if !configs.insert(file.clone()) {
                    if let Some(idx)=custom {self.report.locations[idx].status="duplicate";}
                    continue;
                }
                let Some(id)=file.file_stem().and_then(|v|v.to_str()) else {continue};
                let Some(bytes)=self.metadata(&file) else {self.report.skipped+=1;continue};
                if let Some(dir)=file.parent(){self.report.descriptor_dirs.insert(dir.to_owned());}
                let index=values(&bytes);
                let path=index.get("path").map(PathBuf::from).unwrap_or_else(||file.with_extension("avd"));
                let moved=custom.is_some() && path!=file.with_extension("avd");
                if moved && !index.contains_key("target") {continue}
                if path.extension().is_none_or(|e|e!="avd") || !path.is_absolute() {
                    self.report.skipped+=1;continue;
                }
                let Ok(path)=policy.resolve(&path) else {self.report.skipped+=1;continue};
                let Some(bytes)=self.metadata(&path.join("config.ini")) else {self.report.skipped+=1;continue};
                let config=values(&bytes);
                if config.is_empty() {self.report.skipped+=1;continue}
                // A moved registration must be an AVD, not an arbitrary project's INI redirect.
                if moved && (!config.iter().any(|(k,v)|matches!(k.to_ascii_lowercase().as_str(),"avdid"|"avd.id") && *v==id)
                    || config.get("image.sysdir.1").and_then(|s|image_relative(s)).is_none()) {
                    self.report.skipped+=1;continue;
                }
                if !self.roots.insert(path.clone()) {continue}
                let name=["avd.ini.displayname","avd.name"].iter()
                    .filter_map(|k|config.get(k).copied())
                    .find(|s|!s.is_empty() && *s!="<build>").unwrap_or(id);
                if let Some(idx)=custom {self.report.locations[idx].status="ready";}
                let image=config.get("image.sysdir.1").and_then(|v|image_relative(v));
                let runtime=image.as_ref().map(|p|image_label(p)).unwrap_or_else(||index.get("target").copied().unwrap_or("").to_owned());
                if let Some(image)=image {requested.insert(image);}
                self.report.devices.push(Device {
                    id:key("android",id),platform:"Android",name:name.into(),runtime,path,
                    avd_id:Some(id.to_owned()),descriptor:Some(file),
                    capacity:config.get("disk.dataPartition.size").and_then(|v|partition(v)),
                    booted:None,disk:None,
                });
            }
        }
        for sdk in sdks {
            let base=sdk.join("system-images");
            for api in self.children(&base) {
                if !api.file_name().unwrap_or_default().to_string_lossy().starts_with("android-") {continue}
                for flavor in self.children(&api) {
                    for arch in self.children(&flavor) {
                        self.check()?;
                        if !fs::symlink_metadata(&arch).is_ok_and(|m|m.is_dir()&&!protected(&m)) {continue}
                        let Some(path)=self.folder(&arch) else {continue};
                        let Some(relative)=path.ancestors().nth(4).and_then(|root|path.strip_prefix(root).ok()) else {continue};
                        requested.remove(relative);
                        if self.roots.insert(path.clone()) {
                            self.report.images.push(Image{name:image_label(relative),path:Some(path),disk:None});
                        }
                    }
                }
            }
        }
        for image in requested {
            self.report.images.push(Image{name:image_label(&image),path:None,disk:None});
        }
        Ok(())
    }

    #[cfg(any(target_os="macos",test))]
    fn apple(&mut self, base: &Path) -> Result<(),String> {
        let mut runtimes=HashSet::new();
        for path in self.children(&base.join("Devices")) {
            self.check()?;
            let Some(id)=path.file_name().and_then(|v|v.to_str()).filter(|v|udid(v)) else {continue};
            let Some(folder)=self.folder(&path) else {continue};
            let info=self.metadata(&folder.join("device.plist")).and_then(|data|
                plist::Value::from_reader(std::io::Cursor::new(data)).ok());
            let Some(info)=info.as_ref().and_then(|v|v.as_dictionary()) else {self.report.skipped+=1;continue};
            let text=|k:&str|info.get(k).and_then(|v|v.as_string());
            if text("UDID").is_some_and(|v|!v.eq_ignore_ascii_case(id)) {self.report.skipped+=1;continue}
            let Some(name)=text("name") else {self.report.skipped+=1;continue};
            if !self.roots.insert(folder.clone()){continue}
            let runtime=text("runtime").unwrap_or("").trim_start_matches("com.apple.CoreSimulator.SimRuntime.").to_owned();
            if !runtime.is_empty(){runtimes.insert(runtime.clone());}
            let state=info.get("state").and_then(|v|v.as_unsigned_integer());
            self.report.devices.push(Device {
                id:key("apple",&id.to_ascii_uppercase()),platform:"Apple",name:name.into(),runtime,path:folder,
                avd_id:None,descriptor:None,
                capacity:None,booted:match state {Some(3)=>Some(true),Some(1)=>Some(false),_=>None},disk:None,
            });
        }
        // Inspect only user-owned runtimes. Mounted system runtime volumes are outside scope.
        for path in self.children(&base.join("Profiles/Runtimes")) {
            if path.extension().is_none_or(|e|e!="simruntime"){continue}
            let Some(path)=self.folder(&path) else {continue};
            let Some(contents)=self.folder(&path.join("Contents")) else {continue};
            let Some(plist)=self.metadata(&contents.join("Info.plist"))
                .and_then(|v|plist::Value::from_reader(std::io::Cursor::new(v)).ok()) else {continue};
            let Some(id)=plist.as_dictionary().and_then(|d|d.get("CFBundleIdentifier")).and_then(|v|v.as_string()) else {continue};
            let name=id.trim_start_matches("com.apple.CoreSimulator.SimRuntime.").to_string();
            runtimes.remove(&name);
            if self.roots.insert(path.clone()){
                self.report.images.push(Image{name,path:Some(path),disk:None});
            }
        }
        for name in runtimes {
            self.report.images.push(Image{name,path:None,disk:None});
        }
        Ok(())
    }

    fn scan(mut self, disk:bool, mut progress:impl FnMut(u64)) -> Result<Inventory,String> {
        self.check()?;
        self.report.images.sort_by(|a,b|a.name.cmp(&b.name));
        if !disk {return Ok(self.report)}
        let mut last=Instant::now();
        let mut visited=0;
        // Give shared images first claim on hard links also found inside an AVD.
        let roots=self.report.images.iter().map(|i|i.path.clone())
            .chain(self.report.devices.iter().map(|d|Some(d.path.clone()))).collect::<Vec<_>>();
        for (index,root) in roots.into_iter().enumerate(){
            let Some(root)=root else {continue};
            let before=self.report.skipped;
            let mut logical=0u64;
            let mut allocated=Some(0u64);
            let mut snapshots=0u64;
            let mut partial=false;
            let mut stack=vec![root.clone()];
            while let Some(dir)=stack.pop(){
                self.check()?;
                if !fs::symlink_metadata(&dir).is_ok_and(|m|m.is_dir()&&!protected(&m)){
                    self.report.skipped+=1;continue;
                }
                let Ok(entries)=fs::read_dir(dir) else {self.report.skipped+=1;continue};
                for entry in entries {
                    self.check()?;
                    visited+=1;
                    if visited%128==0 && last.elapsed()>=Duration::from_millis(250){
                        progress(visited);last=Instant::now();
                    }
                    let Ok(entry)=entry else {self.report.skipped+=1;continue};
                    let path=entry.path();
                    if self.policy.contains(&path){partial=true;continue}
                    let Ok(meta)=entry.metadata() else {self.report.skipped+=1;continue};
                    if protected(&meta){self.report.skipped+=1;continue}
                    if meta.is_dir(){
                        if !self.roots.contains(&path){stack.push(path);}
                    } else if meta.is_file(){
                        match measure(&path,&meta,&mut self.links,true){
                            Ok(Some((n,blocks)))=>{
                                logical=logical.saturating_add(n);
                                allocated=allocated.zip(blocks).and_then(|(a,b)|a.checked_add(b));
                                if path.strip_prefix(&root).is_ok_and(|p| p.starts_with("snapshots") || p.starts_with("Snapshots")){
                                    snapshots=snapshots.saturating_add(n);
                                }
                            }
                            Ok(None)=>self.report.duplicates+=1,
                            Err(_)=>self.report.skipped+=1,
                        }
                    }
                }
            }
            let usage=Some(Usage{logical:logical.to_string(),allocated:allocated.map(|v|v.to_string()),
                snapshots:snapshots.to_string(),partial:partial||before!=self.report.skipped});
            if let Some(image)=self.report.images.get_mut(index){image.disk=usage;}
            else {self.report.devices[index-self.report.images.len()].disk=usage;}
        }
        self.check()?;
        Ok(self.report)
    }
}

fn image_label(path:&Path) -> String {
    path.iter().skip(1).map(|s|s.to_string_lossy()).collect::<Vec<_>>().join(" · ")
}

fn paths(home:&Path) -> (Vec<PathBuf>,Vec<PathBuf>) {
    let env=|name:&str|std::env::var_os(name).map(PathBuf::from).filter(|p|p.is_absolute());
    let mut avds=Vec::new();
    if let Some(dir)=env("ANDROID_AVD_HOME"){avds.push(dir)}
    for key in ["ANDROID_EMULATOR_HOME","ANDROID_USER_HOME"] {
        if let Some(dir)=env(key){avds.push(dir.join("avd"));}
    }
    avds.push(home.join(".android/avd"));
    let mut sdks:Vec<_>=["ANDROID_HOME","ANDROID_SDK_ROOT"].into_iter().filter_map(env).collect();
    #[cfg(windows)]
    sdks.push(env("LOCALAPPDATA").unwrap_or_else(||home.join("AppData/Local")).join("Android/Sdk"));
    #[cfg(target_os="macos")]
    sdks.push(home.join("Library/Android/sdk"));
    sdks.dedup();
    (avds,sdks)
}

#[tauri::command]
pub(crate) async fn virtual_devices(
    scan_id: String, disk: bool, avd_locations: Option<Vec<PathBuf>>, on_progress: tauri::ipc::Channel<u64>,
    state: tauri::State<'_,ScanRegistry>, store: tauri::State<'_,exclusions::ExclusionStore>,
) -> Result<Inventory,String> {
    let lease=state.begin(scan_id)?;
    let store=store.inner().clone();
    tauri::async_runtime::spawn_blocking(move||{
        let home=computer::user_home().ok_or("Home folder unavailable")?;
        let policy=crate::scan_policy(&store)?;
        let mut reader=Reader::new(&policy,&lease.cancel);
        let (avds,sdks)=paths(&home);
        reader.android(&avds,&sdks,avd_locations.as_deref().unwrap_or_default(),&home)?;
        #[cfg(target_os="macos")]
        reader.apple(&home.join("Library/Developer/CoreSimulator"))?;
        let report=reader.scan(disk,|n|{let _=on_progress.send(n);})?;
        removal::remember(&report)?;
        drop(lease);
        Ok(report)
    }).await.map_err(|_|"Could not measure virtual devices.".to_owned())?
}

#[cfg(test)]
mod tests;
