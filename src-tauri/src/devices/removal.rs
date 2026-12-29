//! Only locally discovered, paired Android descriptors are eligible. No MCP command.
#[path="sdk.rs"]
mod sdk;
use super::{Device, Inventory, Reader, Usage, image_relative, values};
use crate::{ScanRegistry, disk_usage, exclusions::ExclusionStore};
use roomit_core::Exclusions;
use serde::Serialize;
use std::{
    collections::{HashSet, HashMap}, fs, path::{Path, PathBuf},
    sync::{Mutex, OnceLock, atomic::AtomicBool}, time::{Duration, Instant, SystemTime},
};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

const UNSAFE:&str="Could not verify a unique AVD registration, configuration and data folder. Check for duplicate IDs or shared paths.";
const CHANGED:&str="Device files changed or confirmation expired. Refresh devices and review again.";
const BUSY:&str="Close Android emulators and QEMU before removal. Roomit cannot verify an idle, unlocked device.";
const PROTECTED:&str="Removal blocked. A path is unavailable, shared, protected, excluded or linked.";

#[derive(Clone,Debug,PartialEq)]
struct Target {
    id:String,
    name:String,
    path:PathBuf,
    descriptor:PathBuf,
    descriptor_dirs:Vec<PathBuf>,
}

impl Target {
    fn from_device(device:&Device)->Option<Self>{
        let id=device.avd_id.as_ref()?;
        let descriptor=device.descriptor.as_ref()?;
        let parent=descriptor.parent()?;
        if device.platform!="Android" || id.is_empty() || id.starts_with('.') || id.contains("..")
            || !id.bytes().all(|c|c.is_ascii_alphanumeric()||b"._-".contains(&c))
            || !parent.is_absolute() || parent.parent().is_none()
            || descriptor!=&parent.join(format!("{id}.ini"))
            || !device.path.is_absolute() || device.path.extension().is_none_or(|s|s!="avd")
            || device.path.parent().is_none_or(|p|p.parent().is_none()) || descriptor.starts_with(&device.path)
            || id.starts_with('-')
            || parent.components().chain(device.path.components()).any(|p| matches!(p.as_os_str().to_string_lossy().to_ascii_lowercase().as_str(),"system-images"|"runtimes"))
            || [device.name.as_str(),descriptor.to_str()?,device.path.to_str()?].iter().any(|s|s.chars().any(|c|c.is_control()||matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))) {
            return None;
        }
        Some(Self{id:id.clone(),name:device.name.clone(),path:device.path.clone(),descriptor:descriptor.clone(),descriptor_dirs:vec![]})
    }
}

#[derive(Default)]
struct Catalog {
    devices:HashMap<String,Target>,
    preview:Option<(String, Instant, Target, Snapshot, sdk::Sdk)>,
}

fn catalog()->Result<std::sync::MutexGuard<'static,Catalog>,String>{
    static STATE:OnceLock<Mutex<Catalog>>=OnceLock::new();
    STATE.get_or_init(Default::default).lock().map_err(|_|CHANGED.to_owned())
}

pub(super) fn remember(inventory:&Inventory)->Result<(),String>{
    let mut catalog=catalog()?;
    *catalog=Catalog::default();
    let mut seen=HashSet::new();
    for device in &inventory.devices {
        if !seen.insert(&device.id) {
            catalog.devices.remove(&device.id);
        } else if let Some(mut target)=Target::from_device(device) {
            target.descriptor_dirs.extend(inventory.descriptor_dirs.iter().cloned());
            catalog.devices.insert(device.id.clone(),target);
        }
    }
    Ok(())
}

fn idle()->Result<(),String>{
    // Missing arguments never imply that the emulator belongs to another AVD.
    let mut system=System::new();
    let n=system.refresh_processes_specifics(ProcessesToUpdate::All,true,ProcessRefreshKind::nothing().without_tasks());
    if n==0 || system.processes().values().any(|p|{
        let name=p.name().to_string_lossy().to_ascii_lowercase();
        name.starts_with("emulator") || name.starts_with("qemu-system")
    }) {return Err(BUSY.into())}
    Ok(())
}

#[derive(PartialEq)]
struct Stamp {
    path:PathBuf,
    identity:String,
    bytes:u64,
    modified:SystemTime,
    directory:bool,
}

fn stamp(base:&Path,relative:&Path,policy:&Exclusions)->Result<Stamp,String>{
    let path=base.join(relative);
    if policy.contains(&path) || !disk_usage::directory(path.parent().ok_or(PROTECTED)?,policy,&mut 0) {return Err(PROTECTED.into())}
    let meta=fs::symlink_metadata(&path).map_err(|_|PROTECTED)?;
    // The emulator ships this internal state file read-only. The SDK owns
    // removal and Roomit never clears file attributes.
    let pstore=meta.is_file() && relative.components().count()==5 && relative.ends_with("data/misc/pstore/pstore.bin");
    if disk_usage::protected(&meta) || (meta.permissions().readonly() && !pstore) || !(meta.is_file()||meta.is_dir()) {return Err(PROTECTED.into())}
    let name=path.file_name().and_then(|s|s.to_str()).ok_or(PROTECTED)?.to_ascii_lowercase();
    if name=="multiinstance.lock" && meta.is_file() {
        let file=fs::File::open(&path).map_err(|_|BUSY)?;
        file.try_lock().map_err(|_|BUSY)?;
    } else if name.ends_with(".lock") || name.ends_with(".lck") {return Err(BUSY.into())}
    if name=="system-images" || name=="runtimes" || (name.ends_with(".avd")&&relative.components().count()>1) {return Err(PROTECTED.into())}
    #[cfg(windows)]
    let identity={
        use std::os::windows::fs::OpenOptionsExt;
        let file=fs::OpenOptions::new().access_mode(0x80).custom_flags(0x02200000).open(&path).map_err(|_|PROTECTED)?;
        let info=winapi_util::file::information(&file).map_err(|_|PROTECTED)?;
        if info.file_attributes() & (0x400|4)!=0 || info.file_index()==0 || (meta.is_file() && info.number_of_links()!=1) {return Err(PROTECTED.into())}
        format!("{}:{}",info.volume_serial_number(),info.file_index())
    };
    #[cfg(unix)]
    let identity={
        use std::os::unix::fs::MetadataExt;
        if meta.ino()==0 || (meta.is_file() && meta.nlink()!=1) || meta.dev()!=fs::metadata(base).map_err(|_|PROTECTED)?.dev(){return Err(PROTECTED.into())}
        format!("{}:{}",meta.dev(),meta.ino())
    };
    Ok(Stamp{path:relative.to_owned(),identity,bytes:meta.len(),modified:meta.modified().map_err(|_|PROTECTED)?,directory:meta.is_dir()})
}

#[derive(PartialEq)]
struct Snapshot {
    entries:Vec<Stamp>,
    descriptor:Vec<u8>,
    config:Vec<u8>,
    bytes:u64,
    allocated:Option<u64>,
    snapshots:u64,
}

fn snapshot(target:&Target,base:&Path,policy:&Exclusions)->Result<Snapshot,String>{
    let descriptor=PathBuf::from(format!("{}.ini",target.id));
    let root=PathBuf::from(target.path.file_name().ok_or(UNSAFE)?);
    let parent=target.path.parent().ok_or(UNSAFE)?;
    let cancel=AtomicBool::new(false);
    let reader=Reader::new(policy,&cancel);
    if !disk_usage::directory(&target.path,policy,&mut 0) {return Err(PROTECTED.into())}
    let index=reader.metadata(&target.descriptor).ok_or(PROTECTED)?;
    let config=reader.metadata(&target.path.join("config.ini")).ok_or(PROTECTED)?;
    let avd=values(&index);
    let settings=values(&config);
    let raw=avd.get("path").map(Path::new).ok_or(UNSAFE)?;
    if !disk_usage::directory(raw,policy,&mut 0) || dunce::canonicalize(raw).map_err(|_|UNSAFE)?!=target.path
        || std::str::from_utf8(&index).map_err(|_|UNSAFE)?.lines().filter(|s|s.split_once('=')
            .is_some_and(|(k,_)|k.trim().trim_start_matches('\u{feff}').eq_ignore_ascii_case("path"))).count()!=1
        || avd.get("path.rel").is_some_and(|p|{
            let rel=PathBuf::from(p.replace('\\',"/"));
            if rel.is_absolute() || rel.components().any(|c|!matches!(c,std::path::Component::Normal(_))){return true}
            let Some(dir)=base.parent() else{return true};
            let candidate=dir.join(&rel);
            (candidate!=target.path && candidate.exists())
                || (rel!=Path::new("avd").join(&root) && rel!=Path::new("avd").join(format!("{}.avd",target.id)) && candidate!=target.path)
        })
        || settings.get("image.sysdir.1").and_then(|s|image_relative(s)).is_none()
        || settings.iter().any(|(name,value)|{
            let lower=name.to_ascii_lowercase();
            (matches!(lower.as_str(),"avdid"|"avd.id") && *value!="<build>" && *value!=target.id)
            || (lower.starts_with("image.sysdir.") && lower!="image.sysdir.1")
            || (lower.ends_with(".path") && lower!="skin.path" && !matches!(*value,""|"<temp>"|"<init>"))
        }) {return Err(UNSAFE.into())}
    if target.path!=base.join(format!("{}.avd",target.id)) &&
        !settings.iter().any(|(k,v)|matches!(k.to_ascii_lowercase().as_str(),"avdid"|"avd.id") && *v==target.id) {
        return Err(UNSAFE.into())
    }
    let (mut bytes,mut snapshots,mut allocated)=(0u64,0u64,Some(0u64));
    let mut entries=Vec::new();
    let mut stack=vec![descriptor.clone(),root.clone()];
    while let Some(rel)=stack.pop(){
        let directory=if rel==descriptor {base}else{parent};
        let file=directory.join(&rel);
        let item=stamp(directory,&rel,policy)?;
        if item.directory {
            for child in fs::read_dir(file).map_err(|_|PROTECTED)? {
                stack.push(rel.join(child.map_err(|_|PROTECTED)?.file_name()));
            }
        } else {
            let metadata=fs::symlink_metadata(&file).map_err(|_|PROTECTED)?;
            let (size,disk)=disk_usage::measure(&file,&metadata,&mut HashSet::new(),true)
                .map_err(|_|PROTECTED)?.ok_or(PROTECTED)?;
            bytes=bytes.checked_add(size).ok_or(PROTECTED)?;
            allocated=allocated.zip(disk).and_then(|(a,b)|a.checked_add(b));
            if rel.starts_with(root.join("snapshots")) || rel.starts_with(root.join("Snapshots")){snapshots+=size;}
        }
        entries.push(item);
    }
    entries.sort_by(|a,b|a.path.cmp(&b.path));
    Ok(Snapshot{entries,descriptor:index,config,bytes,allocated,snapshots})
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all="camelCase")]
enum Check { Device, Tools, Idle, Registration, Files, Listing, Recheck, Approval }

#[derive(Serialize, Debug)]
pub(crate) struct ReviewFailure { stage: Check, message: String }

impl Check {
    fn failed(self, message:impl Into<String>) -> ReviewFailure {
        ReviewFailure { stage:self, message:message.into() }
    }
}

fn validate(target:&Target,policy:&Exclusions,manager:&impl sdk::Manager,check_idle:&impl Fn()->Result<(),String>)->Result<Snapshot,ReviewFailure>{
    check_idle().map_err(|e|Check::Idle.failed(e))?;
    let base=target.descriptor.parent().ok_or_else(||Check::Registration.failed(UNSAFE))?;
    let home=crate::computer::user_home().ok_or_else(||Check::Registration.failed(UNSAFE))?;
    let guard=crate::locations::Policy{home:&home,excluded:policy};
    if guard.resolve(base).as_deref()!=Ok(base) || guard.resolve(&target.path).as_ref()!=Ok(&target.path) {
        return Err(Check::Registration.failed(PROTECTED))
    }
    ensure_unique(target,policy).map_err(|e|Check::Registration.failed(e))?;
    let reviewed=snapshot(target,base,policy).map_err(|e|Check::Files.failed(e))?;
    sdk::verify(manager,target,policy,true).map_err(|e|Check::Listing.failed(e))?;
    check_idle().map_err(|e|Check::Recheck.failed(e))?;
    Ok(reviewed)
}

fn ensure_unique(target:&Target,policy:&Exclusions)->Result<(),String>{
    let cancel=AtomicBool::new(false);
    let reader=Reader::new(policy,&cancel);
    for base in &target.descriptor_dirs {
        if !disk_usage::directory(base,policy,&mut 0){return Err(PROTECTED.into())}
        for item in fs::read_dir(base).map_err(|_|PROTECTED)? {
            let file=item.map_err(|_|PROTECTED)?.path();
            if file==target.descriptor || file.extension().is_none_or(|e|!e.eq_ignore_ascii_case("ini")){continue}
            if file.file_stem().is_some_and(|s|s.eq_ignore_ascii_case(&target.id)){return Err(UNSAFE.into())}
            let bytes=reader.metadata(&file).ok_or(PROTECTED)?;
            if let Some(path)=values(&bytes).get("path") {
                let raw=Path::new(path);
                if raw.starts_with(&target.path) || (disk_usage::directory(raw,policy,&mut 0)
                    && dunce::canonicalize(raw).is_ok_and(|p|p.starts_with(&target.path)||target.path.starts_with(p))){return Err(UNSAFE.into())}
            }
        }
    }
    Ok(())
}

const UNVERIFIED:&str="The SDK could not confirm complete removal. Check the registration and data folder in Android Studio before retrying. Device data may remain.";

fn remove_confirmed(target:&Target,approved:&Snapshot,policy:&Exclusions,manager:&impl sdk::Manager,
    check_idle:impl Fn()->Result<(),String>,issued:Instant)->Result<(),String>{
    let base=target.descriptor.parent().ok_or(UNSAFE)?;
    if &validate(target,policy,manager,&check_idle).map_err(|e|e.message)?!=approved {return Err(CHANGED.into())}
    // The SDK list can take several seconds. Check the actual pair again
    // after listing and before handing the ID to the SDK.
    ensure_unique(target,policy)?;
    if &snapshot(target,base,policy)?!=approved{return Err(CHANGED.into())}
    check_idle()?;
    if issued.elapsed()>=Duration::from_secs(120){return Err(CHANGED.into())}
    let result=manager.delete(base,&target.id);
    let verified=sdk::verify(manager,target,policy,false);
    if result.is_err() || verified.is_err(){return Err(UNVERIFIED.into())}
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all="camelCase")]
pub(crate) struct Preview {
    token:String,
    name:String,
    avd_id:String,
    descriptor:PathBuf,
    path:PathBuf,
    disk:Usage,
}

#[tauri::command]
pub(crate) async fn preview_avd_removal(
    id:String,state:tauri::State<'_,ScanRegistry>,store:tauri::State<'_,ExclusionStore>,
)->Result<Preview,ReviewFailure>{
    let lease=state.begin("avd-preview".into()).map_err(|e|Check::Device.failed(e))?;
    let store=store.inner().clone();
    tauri::async_runtime::spawn_blocking(move||{
        let _lease=lease;
        let target={
            let mut registry=catalog().map_err(|e|Check::Device.failed(e))?;
            registry.preview=None;
            registry.devices.get(&id).cloned().ok_or_else(||Check::Device.failed(UNSAFE))?
        };
        let policy=crate::scan_policy(&store).map_err(|e|Check::Device.failed(e))?;
        let home=crate::computer::user_home().ok_or_else(||Check::Device.failed(UNSAFE))?;
        let manager=sdk::Sdk::installed(&home).map_err(|e|Check::Tools.failed(e))?;
        let snapshot=validate(&target,&policy,&manager,&idle)?;
        let mut secret=[0u8;24];
        getrandom::fill(&mut secret).map_err(|_|Check::Approval.failed(CHANGED))?;
        let token=secret.iter().map(|n|format!("{n:02x}")).collect::<String>();
        let disk=Usage{logical:snapshot.bytes.to_string(),allocated:snapshot.allocated.map(|n|n.to_string()),
            snapshots:snapshot.snapshots.to_string(),partial:false};
        catalog().map_err(|e|Check::Approval.failed(e))?.preview=Some((token.clone(),Instant::now(),target.clone(),snapshot,manager));
        Ok(Preview{token,disk,avd_id:target.id,name:target.name,descriptor:target.descriptor,path:target.path})
    }).await.map_err(|_|Check::Device.failed("Could not review AVD removal."))?
}

#[tauri::command]
pub(crate) async fn confirm_avd_removal(
    token:String,app:tauri::AppHandle,state:tauri::State<'_,ScanRegistry>,store:tauri::State<'_,ExclusionStore>,
)->Result<bool,String>{
    let lease=state.begin("avd-remove".into())?;
    let (expected,issued,target,approved,manager)=catalog()?.preview.take().ok_or(CHANGED)?;
    let ttl=Duration::from_secs(120);
    if token!=expected || issued.elapsed()>=ttl{return Err(CHANGED.into())}
    let store=store.inner().clone();
    tauri::async_runtime::spawn_blocking(move||{
        let _lease=lease;
        let message=format!("Permanently delete {} ({}) through Android SDK?\n\n{}\n{}\n\n{} logical bytes, including {} snapshot bytes.\nSDK identity, registration, data path and idle state checked. Installed apps, device data and snapshots will be lost. Shared SDK images stay in place. This cannot be undone.",
            target.name,target.id,target.path.display(),target.descriptor.display(),approved.bytes,approved.snapshots);
        let confirmed=app.dialog().message(message).title("Delete Android virtual device?")
            .kind(MessageDialogKind::Warning).buttons(MessageDialogButtons::OkCancelCustom(
                "Delete permanently".into(),"Cancel".into())).blocking_show();
        if !confirmed{return Ok(false)}
        if issued.elapsed()>=ttl{return Err(CHANGED.into())}
        let policy=crate::scan_policy(&store)?;
        if manager!=sdk::Sdk::installed(&crate::computer::user_home().ok_or(UNSAFE)?)?{return Err(CHANGED.into())}
        remove_confirmed(&target,&approved,&policy,&manager,idle,issued)?;
        catalog()?.devices.clear();
        Ok(true)
    }).await.map_err(|_|"Removal interrupted. Refresh devices to verify the state.".to_owned())?
}

#[cfg(test)]
mod tests {
    use super::*;
    const SETTINGS:&str="image.sysdir.1=system-images/android-36/flavor/x86_64\navd.id=<build>\ndisk.dataPartition.path=<temp>";

    fn fixture()->(tempfile::TempDir,Target,Exclusions){
        let temp=tempfile::tempdir().unwrap();
        let root=dunce::canonicalize(temp.path()).unwrap();
        let base=root.join("avd");
        let target=Target{id:"Phone".into(),name:"Phone".into(),path:base.join("Phone.avd"),descriptor:base.join("Phone.ini"),descriptor_dirs:vec![base.clone()]};
        fs::create_dir_all(target.path.join("snapshots")).unwrap();
        fs::write(&target.descriptor,format!("path={}",target.path.display())).unwrap();
        fs::write(target.path.join("config.ini"),SETTINGS).unwrap();
        fs::write(target.path.join("snapshots/state"),b"state").unwrap();
        (temp,target,Exclusions::new(&[],false))
    }

    #[test]
    fn rejects_shared_references_in_a_different_avd_home(){
        let (temp,mut target,policy)=fixture();
        let other=dunce::canonicalize(temp.path()).unwrap().join("other");
        fs::create_dir(&other).unwrap();
        target.descriptor_dirs.push(other.clone());
        ensure_unique(&target,&policy).unwrap();
        fs::write(other.join("Alias.ini"),format!("path={}",target.path.display())).unwrap();
        assert_eq!(ensure_unique(&target,&policy),Err(UNSAFE.to_owned()));
    }

    #[test]
    fn refuses_unsafe_references_locked_devices_and_hard_links(){
        let (_temp,target,policy)=fixture();
        let base=target.path.parent().unwrap();
        let config=target.path.join("config.ini");
        fs::write(&config,format!("{SETTINGS}\nsdcard.path=../shared")).unwrap();
        assert!(snapshot(&target,base,&policy).is_err());
        fs::write(&config,SETTINGS).unwrap();
        let lock=target.path.join("hardware-qemu.ini.lock");
        fs::write(&lock,"busy").unwrap();
        assert!(snapshot(&target,base,&policy).is_err());
        fs::remove_file(lock).unwrap();
        fs::hard_link(&config,base.join("link")).unwrap();
        assert!(snapshot(&target,base,&policy).is_err());
    }

    #[test]
    #[ignore="Explicit read-only check of installed Android AVDs, without removal"]
    fn local_sdk_preview() {
        let home = crate::computer::user_home().unwrap();
        let (avds,sdks)=super::super::paths(&home);
        let settings=PathBuf::from(std::env::var_os("APPDATA").unwrap()).join("dev.roomit.desktop");
        let store=crate::exclusions::ExclusionStore::new(settings);
        let policy=crate::scan_policy(&store).unwrap();
        let cancel=AtomicBool::new(false);
        let mut reader=Reader::new(&policy,&cancel);
        reader.android(&avds,&sdks,&[],&home).unwrap();
        let report=reader.scan(false,|_|{}).unwrap();
        remember(&report).unwrap();
        let devices=catalog().unwrap().devices.clone();
        assert!(!devices.is_empty());
        for target in devices.values(){
            let manager=sdk::Sdk::installed(&home).unwrap();
            let result=validate(target,&policy,&manager,&idle).unwrap();
            println!("Validated {} bytes and {} snapshot bytes (preview only)",result.bytes,result.snapshots);
        }
    }

    struct FixtureSdk<'a> {
        target: &'a Target,
        listed: String,
        deleted: std::cell::Cell<bool>,
        lists: std::cell::Cell<u32>,
        keep_files: bool,
    }
    impl<'a> FixtureSdk<'a>{
        fn new(target:&'a Target)->Self{
            Self{target,listed:format!("Available Android Virtual Devices:\n Name: {}\n Path: {}\n",target.id,target.path.display()),
                deleted:false.into(),lists:0.into(),keep_files:false}
        }
    }
    impl sdk::Manager for FixtureSdk<'_>{
        fn list(&self,base:&Path)->Result<String,String>{
            assert_eq!(Some(base),self.target.descriptor.parent());
            self.lists.set(self.lists.get()+1);
            Ok(if self.deleted.get(){"Available Android Virtual Devices:\n".into()}else{self.listed.clone()})
        }
        fn delete(&self,base:&Path,id:&str)->Result<(),String>{
            assert_eq!(Some(base),self.target.descriptor.parent());
            assert_eq!(id,self.target.id);
            assert!(!self.deleted.replace(true));
            // Only simulate disappearance of our fixture. No SDK deletion in tests.
            if !self.keep_files{
                for path in [&self.target.descriptor,&self.target.path]{
                    fs::rename(path,path.with_extension(format!("hidden-{}",path.extension().unwrap().to_string_lossy()))).unwrap();
                }
            }
            Ok(())
        }
    }

    #[test]
    fn sdk_review_checks_moved_path_and_relists_after_approval(){
        let (temp,mut target,policy)=fixture();
        let data=dunce::canonicalize(temp.path()).unwrap().join("other/Pixel copy.avd");
        fs::create_dir_all(data.parent().unwrap()).unwrap();
        fs::rename(&target.path,&data).unwrap();
        target.path=data;
        fs::write(&target.descriptor,format!("path={}",target.path.display())).unwrap();
        fs::write(target.path.join("config.ini"),SETTINGS.replace("<build>","Phone")).unwrap();
        let sdk=FixtureSdk::new(&target);
        let approved=validate(&target,&policy,&sdk,&||Ok(())).unwrap();
        assert_eq!(approved.snapshots,5);
        assert!(!sdk.deleted.get());
        remove_confirmed(&target,&approved,&policy,&sdk,||Ok(()),Instant::now()).unwrap();
        assert!(sdk.deleted.get());
        assert_eq!(sdk.lists.get(),3);
    }

    #[test]
    fn incomplete_sdk_listing_blocks_even_a_valid_target() {
        let (_temp,target,policy)=fixture();
        let mut sdk=FixtureSdk::new(&target);
        sdk.listed.push_str("The following Android Virtual Devices could not be loaded:\nName: Other\nError: Broken registration\n");
        let failure=validate(&target,&policy,&sdk,&||Ok(())).err().unwrap();
        assert_eq!(failure.stage,Check::Listing);
        assert!(failure.message.contains("Another device"));
        assert!(!sdk.deleted.get());
    }

    #[test]
    fn blocked_checks_identify_the_exact_stage_and_do_not_delete() {
        let (_temp,target,policy)=fixture();
        let mut sdk=FixtureSdk::new(&target);
        let blocked=validate(&target,&policy,&sdk,&||Err(BUSY.into())).err().unwrap();
        assert_eq!(blocked.stage,Check::Idle);
        assert_eq!(sdk.lists.get(),0);
        let header="Available Android Virtual Devices:";
        for (text,reason) in [
            (format!("{header}\nThe following Android Virtual Devices could not be loaded:\nName: Phone\nPath: {}\nError: Missing system image android-36/google_apis/arm64-v8a.",target.path.display()),"missing system image"),
            (format!("{header}\nName: Phone\nPath: {}",target.path.parent().unwrap().display()),"path differs"),
            (format!("{header}\nName: Phone\n"),"unexpected"),
            (header.to_owned(),"exact AVD ID"),
            (format!("{}Name: Phone\nPath: {}",sdk.listed,target.path.display()),"Multiple SDK"),
        ] {
            sdk.listed=text;
            let failure=validate(&target,&policy,&sdk,&||Ok(())).err().unwrap();
            assert_eq!(failure.stage,Check::Listing);
            assert!(failure.message.contains(reason), "{}",failure.message);
        }
        assert!(!sdk.deleted.get());
    }

    #[test]
    fn sdk_parses_console_progress_and_rejects_unverified_paths() {
        let (_temp,target,policy)=fixture();
        let mut sdk=FixtureSdk::new(&target);
        let data=target.path.display();
        sdk.listed=format!("\u{feff}Loading...\rAvailable Android Virtual Devices:\r\n Name : Phone\r\n Path : {data}\r\n");
        assert!(validate(&target,&policy,&sdk,&||Ok(())).is_ok());
        sdk.listed=format!("Available Android Virtual Devices:\n Name: Phone\n Path: {data}/../Phone.avd\n");
        assert!(validate(&target,&policy,&sdk,&||Ok(())).is_err());
        sdk.listed=format!("Available Android Virtual Devices:\n Name: Phone\n Path: {data}\n Name: Alias\n Path: {data}\n");
        assert!(validate(&target,&policy,&sdk,&||Ok(())).is_err());
        assert!(!sdk.deleted.get());
    }

    #[test]
    fn sdk_refuses_unverified_results_ambiguous_matches_and_late_changes(){
        let (_temp,target,policy)=fixture();
        let mut sdk=FixtureSdk::new(&target);
        let one=sdk.listed.clone();
        let approved=validate(&target,&policy,&sdk,&||Ok(())).unwrap();
        for bad in [String::new(),one.replace("Name: Phone","Name: Alias"),format!("{one}{one}"),
            one.replace("Phone.avd","Elsewhere.avd"),"Available Android Virtual Devices:\n".into()] {
            sdk.listed=bad;
            assert!(remove_confirmed(&target,&approved,&policy,&sdk,||Ok(()),Instant::now()).is_err());
        }
        sdk.listed=one;
        let checks=std::cell::Cell::new(0);
        assert_eq!(remove_confirmed(&target,&approved,&policy,&sdk,||{
            checks.set(checks.get()+1);
            if checks.get()==3{Err(BUSY.into())}else{Ok(())}
        },Instant::now()),Err(BUSY.into()));
        assert_eq!(remove_confirmed(&target,&approved,&policy,&sdk,||Ok(()),Instant::now()-Duration::from_secs(121)),Err(CHANGED.into()));
        fs::write(target.path.join("new.img"),"payload").unwrap();
        assert_eq!(remove_confirmed(&target,&approved,&policy,&sdk,||Ok(()),Instant::now()),Err(CHANGED.into()));
        assert!(!sdk.deleted.get());
        let approved=validate(&target,&policy,&sdk,&||Ok(())).unwrap();
        sdk.keep_files=true;
        assert_eq!(remove_confirmed(&target,&approved,&policy,&sdk,||Ok(()),Instant::now()),Err(UNVERIFIED.into()));
        assert!(target.path.is_dir() && target.descriptor.is_file());
    }
}
