use super::*;

#[test]
fn custom_project_uses_named_local_avds_and_skips_redirection() {
    let temp=tempfile::tempdir().unwrap();
    let root=dunce::canonicalize(temp.path()).unwrap();
    let project=root.join("demo");
    let avd=project.join(".local/avd");
    let cfg="avd.name=<build>\nimage.sysdir.1=system-images/android-36/flavor/x86_64";
    for id in ["Phone_36","CI","Tablet","Excluded","Redirected"] {
        let folder=avd.join(format!("{id}.avd"));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("config.ini"),cfg).unwrap();
        let target=if id=="Redirected"{root.join("other.avd")}else{folder};
        fs::write(avd.join(format!("{id}.ini")),format!("path={}",target.display())).unwrap();
    }
    fs::create_dir_all(root.join("other.avd")).unwrap();
    fs::write(root.join("other.avd/config.ini"),cfg).unwrap();
    let policy=Exclusions::new(&[avd.join("Excluded.avd")],false);
    let cancel=AtomicBool::new(false);
    let mut reader=Reader::new(&policy,&cancel);
    reader.android(&[],&[],&[project,avd,root.join("offline")],&root).unwrap();
    let result=reader.scan(false, |_|panic!()).unwrap();
    assert_eq!(result.devices.iter().map(|d|d.name.as_str()).collect::<Vec<_>>(),["CI","Phone_36","Tablet"]);
    assert_eq!(result.images.len(),1);
    assert_eq!(result.locations[0].status,"ready");
    assert_eq!(result.locations[1].status,"duplicate");
    assert_eq!(result.locations[2].status,"unavailable");
}

#[test]
fn moved_avds_share_one_image_and_skip_excluded_files_and_links() {
    let temp = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(temp.path()).unwrap();
    let base = root.join("avd");
    let image = root.join("system-images/android-37/flavor/x86_64");
    fs::create_dir_all(&base).unwrap();
    fs::create_dir_all(&image).unwrap();
    fs::write(image.join("system.img"), [0; 400]).unwrap();
    let config = "avd.ini.displayname=Test device\ndisk.dataPartition.size=10G\nimage.sysdir.1=system-images\\android-37\\flavor\\x86_64\\";
    for id in ["Phone","Tablet"] {
        let target = root.join(format!("moved-{id}.avd"));
        fs::create_dir_all(target.join("snapshots")).unwrap();
        fs::write(base.join(format!("{id}.ini")),format!("path={}",target.display())).unwrap();
        fs::write(target.join("config.ini"),config).unwrap();
        fs::write(target.join("snapshots/state"),[1; 80]).unwrap();
        fs::write(target.join("data"),[2; 33]).unwrap();
        fs::hard_link(image.join("system.img"),target.join("linked")).unwrap();
    }
    let policy = Exclusions::new(&[root.join("moved-Phone.avd/data")],false);
    let cancel = AtomicBool::new(false);
    let mut reader = Reader::new(&policy,&cancel);
    reader.android(&[base.clone(),base], &[root.clone(),root.clone()], &[], &root).unwrap();
    let result = reader.scan(true, |_|{}).unwrap();
    assert_eq!(result.devices.len(),2);
    assert_eq!(result.images.len(),1);
    assert_eq!(result.duplicates,2);
    let phone = &result.devices[0];
    assert_eq!(phone.id,key("android","Phone"));
    assert_eq!(phone.capacity,Some((10u64<<30).to_string()));
    let disk = phone.disk.as_ref().unwrap();
    assert!(disk.partial);
    assert_eq!(disk.snapshots,"80");
    assert!(disk.allocated.is_some());
    let other = result.devices[1].disk.as_ref().unwrap();
    assert!(!other.partial);
    let shared = result.images[0].disk.as_ref().unwrap();
    assert_eq!(shared.logical,"400");
    let total: usize = [disk,other,shared].iter().map(|d|d.logical.parse::<usize>().unwrap()).sum();
    assert_eq!(total, 2*config.len()+160+33+400);
}

#[test]
fn unavailable_and_unsafe_paths_are_not_zero_sized_devices() {
    let temp = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(temp.path()).unwrap();
    fs::write(root.join("invalid.ini"),"path=../outside.avd").unwrap();
    fs::write(root.join("missing.ini"),"target=android-31").unwrap();
    fs::create_dir(root.join("Phone.avd")).unwrap();
    fs::write(root.join("Phone.ini"),"target=android-37").unwrap();
    fs::write(root.join("Phone.avd/config.ini"),"image.sysdir.1=system-images/android-37/flavor/x86_64").unwrap();
    let policy = Exclusions::new(&[],false);
    let cancel = AtomicBool::new(false);
    let mut reader = Reader::new(&policy,&cancel);
    reader.android(std::slice::from_ref(&root),&[],&[],&root).unwrap();
    let result = reader.scan(false, |_|panic!()).unwrap();
    assert_eq!(result.devices.len(),1);
    assert!(result.devices[0].disk.is_none());
    assert!(result.images[0].path.is_none());
    assert_eq!(result.skipped,2);
    assert!(image_relative("system-images/../private/secret").is_none());
    cancel.store(true,Ordering::Relaxed);
    assert!(Reader::new(&policy,&cancel).scan(true, |_|{}).is_err());
}

#[test]
fn simulator_metadata_keeps_boot_state_separate_from_live_usage() {
    let temp = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(temp.path()).unwrap();
    let id = "AAAAAAAA-1111-2222-3333-444444444444";
    let runtime = "com.apple.CoreSimulator.SimRuntime.iOS-18-1";
    let device = root.join("Devices").join(id);
    fs::create_dir_all(device.join("data")).unwrap();
    let mut plist = plist::Dictionary::new();
    plist.insert("name".into(),"Test phone".into());
    plist.insert("runtime".into(),runtime.into());
    plist.insert("UDID".into(),id.into());
    plist.insert("state".into(),3i64.into());
    plist::to_file_binary(device.join("device.plist"),&plist).unwrap();
    let policy = Exclusions::new(&[],true);
    let cancel = AtomicBool::new(false);
    let mut reader = Reader::new(&policy,&cancel);
    reader.apple(&root).unwrap();
    let report = reader.scan(false, |_|{}).unwrap();
    assert_eq!(report.devices[0].booted,Some(true));
    assert_eq!(report.devices[0].id,key("apple",id));
    assert_eq!(report.devices[0].runtime,"iOS-18-1");
    assert!(report.images[0].path.is_none());
    let bundle = root.join("Profiles/Runtimes/Phone.simruntime/Contents");
    fs::create_dir_all(&bundle).unwrap();
    plist.clear();
    plist.insert("CFBundleIdentifier".into(),runtime.into());
    plist::to_file_xml(bundle.join("Info.plist"),&plist).unwrap();
    let mut reader = Reader::new(&policy,&cancel);
    reader.apple(&root).unwrap();
    let report = reader.scan(true, |_|{}).unwrap();
    assert_eq!(report.images.len(),1);
    assert!(report.images[0].disk.is_some());
    assert!(report.devices[0].disk.is_some());
}

#[cfg(windows)]
#[test]
#[ignore = "Read-only smoke test on a Windows host with configured Android devices"]
fn local_android_measurement() {
    let settings = PathBuf::from(std::env::var_os("APPDATA").unwrap()).join("dev.roomit.desktop");
    let store = exclusions::ExclusionStore::new(settings);
    let mut excluded = exclusions::automatic_paths().0;
    excluded.extend(store.paths().unwrap().into_iter().map(PathBuf::from));
    let policy = Exclusions::new(&excluded,false);
    let cancel = AtomicBool::new(false);
    let mut reader = Reader::new(&policy,&cancel);
    let home = computer::user_home().unwrap();
    let (avds,sdks) = paths(&home);
    let extra: Vec<PathBuf> = std::env::var_os("ROOMIT_TEST_AVD_ROOT").map(PathBuf::from).into_iter().collect();
    reader.android(&avds,&sdks,&extra,&home).unwrap();
    let result = reader.scan(true, |_|{}).unwrap();
    println!("Devices {}, images {}, skipped {}",result.devices.len(),result.images.len(),result.skipped);
    assert!(!result.devices.is_empty());
    if let Some(path)=extra.first() {
        let base=dunce::canonicalize(path).unwrap();
        let matches=result.devices.iter().filter(|d|d.path.starts_with(&base)).collect::<Vec<_>>();
        assert!(!matches.is_empty());
        assert!(matches.iter().all(|d|d.name!="<build>"));
        println!("Devices in selected folder {}",matches.len());
    }
    for device in result.devices {
        let usage = device.disk.unwrap();
        println!("Logical {}, allocated {:?}, snapshots {}, partial {}",usage.logical,usage.allocated,usage.snapshots,usage.partial);
        assert!(usage.allocated.is_some());
    }
}

#[test]
fn registered_custom_avd_uses_the_recorded_disk_path() {
    let temp = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(temp.path()).unwrap();
    let home = root.join("custom");
    let data = root.join("other-drive/Android/Device data.avd");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&data).unwrap();
    fs::write(home.join("Pixel_10_Pro.ini"),format!("path={}\ntarget=android-37.0",data.display())).unwrap();
    fs::write(data.join("config.ini"),"AvdId=Pixel_10_Pro\navd.ini.displayname=Pixel 10 Pro\nimage.sysdir.1=system-images/android-37.0/google_apis_playstore/x86_64").unwrap();
    let policy=Exclusions::new(&[],false);
    let cancel=AtomicBool::new(false);
    let mut reader=Reader::new(&policy,&cancel);
    reader.android(&[],&[],&[home],&root).unwrap();
    assert_eq!(reader.report.devices.len(),1);
    assert_eq!(reader.report.devices[0].path,data);
}
