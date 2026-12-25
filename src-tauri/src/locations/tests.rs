use super::*;
use crate::size_index::IndexWriter;
use std::sync::atomic::AtomicBool;

fn scan(plan:&Plan, dir:&Path, exclusions:Vec<PathBuf>) -> (roomit_core::InspectionReport,crate::storage::Breakdown) {
    let mut writer=IndexWriter::new_in(dir).unwrap();
    let roots=plan.owners.keys().cloned().collect::<Vec<_>>();
    let mut options=roomit_core::ScanOptions::computer(None);
    options.excluded_paths=exclusions;
    let mut report=roomit_core::scan_locations_with_sink(&roots,options,&AtomicBool::new(false),
        |_|{},&mut AiSink::new(plan,&mut writer)).unwrap();
    plan.note_missing(&mut report);
    (report,writer.breakdown)
}

#[test]
fn saved_nested_locations_partition_all_and_single_tool_totals() {
    let tmp=tempfile::tempdir().unwrap();
    let dir=dunce::canonicalize(tmp.path()).unwrap();
    let home=dir.join("home");
    let parent=dir.join("Models");
    let nested=parent.join("Claude");
    let inner=nested.join("Codex");
    for path in [&inner,&parent.join("same"),&home.join(".codex")] {fs::create_dir_all(path).unwrap();}
    fs::write(home.join(".codex/data"),[1;10]).unwrap();
    fs::write(parent.join("same/data"),[1;5]).unwrap();
    fs::write(nested.join("file"),[1;21]).unwrap();
    fs::write(inner.join("debug.log"),[1;7]).unwrap();
    let ignored=parent.join("ignored");
    fs::write(&ignored,[1;200]).unwrap();
    let excluded=Exclusions::new(&[ignored.clone()],false);
    let policy=Policy{home:&home,excluded:&excluded};
    edit(&dir,&policy,"codex",vec![parent.clone(),parent.clone(),parent.join("same"),inner],None).unwrap();
    edit(&dir,&policy,"claude-code",vec![nested.clone()],None).unwrap();
    let entries=load(&dir).unwrap();
    assert_eq!(entries.len(),4);
    assert!(edit(&dir,&policy,"codex",vec![nested.clone()],None).is_err());
    assert_eq!(load(&dir).unwrap(),entries);
    for (tool,total) in [(None,43),(Some("codex"),22),(Some("claude-code"),21)] {
        let plan=Plan::build(&policy,tool,load(&dir).unwrap()).unwrap();
        let (report,breakdown)=scan(&plan,&dir,vec![ignored.clone()]);
        assert_eq!(report.stats.total_logical_bytes,total);
        assert!(report.total_size_complete);
        assert_eq!(report.roots.iter().map(|r|r.logical_bytes).sum::<u64>(),total);
        if tool!=Some("claude-code") {
            assert_eq!(breakdown["codex"].categories["logs"].bytes,7);
            assert_eq!(breakdown["codex"].categories["other"].bytes,15);
        }
        if tool!=Some("codex") {assert_eq!(breakdown["claude-code"].categories["other"].bytes,21);}
    }
}

#[test]
fn linked_model_folders_keep_one_owner_and_one_rule_per_file() {
    let temp = tempfile::tempdir().unwrap();
    let dir = dunce::canonicalize(temp.path()).unwrap();
    let home = dir.join("home");
    let parent = dir.join("linked");
    let nested = parent.join("Cache");
    fs::create_dir_all(&nested).unwrap();
    fs::create_dir(&home).unwrap();
    fs::write(parent.join("config.toml"), [1; 3]).unwrap();
    fs::write(nested.join("a.gguf"), [1; 9]).unwrap();
    fs::hard_link(nested.join("a.gguf"), nested.join("b.gguf")).unwrap();
    fs::write(nested.join("c.safetensors"), [2; 7]).unwrap();
    let policy = Policy { home:&home, excluded:&Exclusions::new(&[],false) };
    edit(&dir,&policy,"codex",vec![parent],None).unwrap();
    edit(&dir,&policy,"lmstudio",vec![nested],None).unwrap();
    let plan = Plan::build(&policy,None,load(&dir).unwrap()).unwrap();
    let (report, breakdown) = scan(&plan,&dir,vec![]);
    assert_eq!(report.stats.total_logical_bytes,19);
    assert_eq!(breakdown["codex"].categories["settings"].bytes,3);
    let models = &breakdown["lmstudio"].categories["models"];
    assert_eq!(models.bytes,16);
    assert_eq!(models.rules["modelFile"],2);
    assert_eq!(models.locations.len(),1);
}

#[test]
fn hard_links_across_automatic_and_custom_storage_do_not_inflate_totals() {
    let tmp=tempfile::tempdir().unwrap();
    let dir=dunce::canonicalize(tmp.path()).unwrap();
    let home=dir.join("home");
    let root=home.join(".codex");
    let custom=dir.join("extra");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir(&custom).unwrap();
    fs::write(root.join("one"),[1;15]).unwrap();
    fs::hard_link(root.join("one"),custom.join("two")).unwrap();
    fs::write(custom.join("same-length"),[1;15]).unwrap();
    let policy=Policy{home:&home,excluded:&Exclusions::new(&[],false)};
    edit(&dir,&policy,"codex",vec![custom],None).unwrap();
    let plan=Plan::build(&policy,None,load(&dir).unwrap()).unwrap();
    let (report,breakdown)=scan(&plan,&dir,vec![]);
    assert_eq!(report.stats.files_scanned,2);
    assert_eq!(report.stats.total_logical_bytes,30);
    assert_eq!(breakdown["codex"].categories["other"].bytes,30);
}

#[test]
fn offline_mapping_survives_scan_and_can_be_unlinked_offline() {
    let tmp=tempfile::tempdir().unwrap();
    let dir=dunce::canonicalize(tmp.path()).unwrap();
    let home=dir.join("home");
    let path=dir.join("portable");
    fs::create_dir(&path).unwrap();
    fs::write(path.join("file"),[2;12]).unwrap();
    let policy=Policy{home:&home,excluded:&Exclusions::new(&[],false)};
    edit(&dir,&policy,"ollama",vec![path.clone()],None).unwrap();
    fs::rename(&path,dir.join("offline")).unwrap();
    assert!(Plan::build(&policy,Some("ollama"),load(&dir).unwrap()).is_err());
    fs::create_dir_all(home.join(".codex")).unwrap();
    let plan=Plan::build(&policy,None,load(&dir).unwrap()).unwrap();
    let (report,_)=scan(&plan,&dir,vec![]);
    assert!(!report.total_size_complete);
    assert_eq!(report.roots.last().unwrap().status,roomit_core::RootStatus::Failed);
    assert_eq!(load(&dir).unwrap().len(),1);
    edit(&dir,&policy,"ollama",vec![],Some(path)).unwrap();
    assert!(load(&dir).unwrap().is_empty());
    assert_eq!(fs::metadata(dir.join("offline/file")).unwrap().len(),12);
}

#[test]
fn invalid_selections_are_atomic_and_malformed_settings_are_preserved() {
    let tmp=tempfile::tempdir().unwrap();
    let dir=dunce::canonicalize(tmp.path()).unwrap();
    let home=dir.join("home");
    let a=dir.join("a");
    let b=dir.join("b");
    for path in [&a,&b,&home] {fs::create_dir(path).unwrap();}
    let policy=Policy{home:&home,excluded:&Exclusions::new(&[b.clone()],false)};
    for bad in [home.clone(),dir.clone(),b,PathBuf::from("../other"),a.join("../a")] {
        assert!(edit(&dir,&policy,"codex",vec![a.clone(),bad],None).is_err());
        assert!(load(&dir).unwrap().is_empty());
    }
    assert!(edit(&dir,&policy,"unknown",vec![a.clone()],None).is_err());
    let file=dir.join("ai-locations.json");
    fs::write(&file,b"broken").unwrap();
    assert!(edit(&dir,&policy,"codex",vec![a],None).is_err());
    assert_eq!(fs::read(file).unwrap(),b"broken");
}
