use super::*;
use crate::{growth, size_index::IndexWriter, saved_scan::SavedScanStore};
use rusqlite::params;
use std::fs;

fn project(name:&str)->Owner {Owner::Project(name.into())}

#[test]
fn claude_can_match_known_workspaces_but_rejects_colliding_names() {
    let tmp=tempfile::tempdir().unwrap();
    let root=dunce::canonicalize(tmp.path()).unwrap();
    let db=Connection::open_in_memory().unwrap();
    scratch(&db);
    let policy=Exclusions::new(&[],false);
    let job=Analysis{policy:&policy,cancel:Arc::default()};
    let path=root.join("projects/foo-bar/session.jsonl");
    db.execute("INSERT INTO observed(key,path,bytes,identity) VALUES('test',?1,'2','id')",[path.to_str()]).unwrap();
    db.execute("INSERT INTO projects VALUES('foo-bar',?1)",[project("one").encode().unwrap()]).unwrap();
    providers::assign(&db,"claude-code",&root,&job).unwrap();
    let owner=|| db.query_row("SELECT owner FROM observed",[],|row|row.get::<_,Option<String>>(0)).unwrap();
    assert_eq!(owner(),Some(project("one").encode().unwrap()));
    db.execute("INSERT INTO projects VALUES('foo/bar',?1)",[project("two").encode().unwrap()]).unwrap();
    providers::assign(&db,"claude-code",&root,&job).unwrap();
    assert_eq!(owner(),None);
}

#[test]
fn incompatible_opencode_database_is_unavailable_and_never_creates_fake_bytes() {
    let tmp=tempfile::tempdir().unwrap();
    let root=dunce::canonicalize(tmp.path()).unwrap();
    let path=root.join("opencode.db");
    fs::write(&path,"not a database").unwrap();
    let db=Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE entries(path TEXT,kind INTEGER,parent_key TEXT)").unwrap();
    db.execute("INSERT INTO entries VALUES(?1,0,?2)",params![path.to_str(),map_key(root.to_str().unwrap())]).unwrap();
    let policy=Exclusions::new(&[],false);
    let job=Analysis{policy:&policy,cancel:Arc::default()};
    let mut summary=Insights::default();
    index::collect(&db,&[("opencode",&root)],&job,&mut summary).unwrap();
    assert!(summary.opencode_unavailable);
    assert_eq!(db.query_row("SELECT count(*) FROM db_sessions",[],|r|r.get::<_,usize>(0)).unwrap(),0);
    assert_eq!(fs::read_to_string(path).unwrap(),"not a database");
}

#[test]
fn four_tools_share_a_project_and_keep_database_records_out_of_file_totals() {
    let tmp=tempfile::tempdir().unwrap();
    let base=dunce::canonicalize(tmp.path()).unwrap();
    let project_dir=base.join("shop");
    let codex=base.join(".codex");
    let claude=base.join(".claude");
    let gemini=base.join(".gemini");
    let open=base.join("opencode");
    let bucket=claude.join("projects/bucket");
    let gem=gemini.join("tmp/shop");
    for path in [&project_dir,&codex.join("sessions"),&bucket.join("parent/subagents"),
        &gem.join("chats"),&open,&claude.join("projects/unknown")] {
        fs::create_dir_all(path).unwrap();
    }
    fs::write(project_dir.join("package.json"),"{}").unwrap();
    let transcript=codex.join("sessions/one.jsonl");
    fs::write(&transcript,[0xff;9]).unwrap();
    let source=Connection::open(codex.join("state_5.sqlite")).unwrap();
    source.execute_batch("CREATE TABLE threads(id TEXT,rollout_path TEXT,cwd TEXT)").unwrap();
    source.execute("INSERT INTO threads VALUES('one',?1,?2)",params![transcript.to_str(),project_dir.to_str()]).unwrap();
    drop(source);
    fs::write(bucket.join("sessions-index.json"),serde_json::json!({
        "entries":[{"sessionId":"parent","projectPath":project_dir,"firstPrompt":"not collected"}]
    }).to_string()).unwrap();
    fs::write(bucket.join("parent.jsonl"),[0xff;10]).unwrap();
    fs::write(claude.join("projects/unknown/orphan.jsonl"),[0xff;1]).unwrap();
    fs::create_dir(claude.join("projects/other")).unwrap();
    fs::write(claude.join("projects/other/orphan.jsonl"),[0xff;2]).unwrap();
    let child=bucket.join("parent/subagents/agent-one.jsonl");
    fs::write(&child,[0xff;11]).unwrap();
    fs::write(gem.join(".project_root"),project_dir.to_str().unwrap()).unwrap();
    fs::write(gem.join("chats/session-demo.jsonl"),[0xff;12]).unwrap();
    fs::write(gem.join("chats/session-demo.json"),[0xff;13]).unwrap();
    fs::write(gem.join("chats/preferences.json"),[0xff;80]).unwrap();
    let source=Connection::open(open.join("opencode.db")).unwrap();
    source.execute_batch("CREATE TABLE session(id TEXT,directory TEXT,time_updated INTEGER,title TEXT)").unwrap();
    source.execute("INSERT INTO session VALUES ('ses_local',?1,20,'not collected')",[project_dir.to_str()]).unwrap();
    drop(source);
    let store=SavedScanStore::new(base.join("history"));
    let roots=vec![claude.clone(),gemini.clone(),open.clone(),codex.clone()];
    let policy=Exclusions::new(&[],false);
    let run=|time:u64| {
        let mut writer=IndexWriter::new_in(&store.directory).unwrap();
        writer.category_roots=vec![(codex.clone(),"codex".into()),(claude.clone(),"claude-code".into()),(gemini.clone(),"gemini".into())];
        writer.track_sessions=true;
        let mut report=roomit_core::scan_locations_with_sink(&roots,roomit_core::ScanOptions::computer(None),
            &AtomicBool::new(false),|_|{},&mut writer).unwrap();
        report.scope="ai".into();
        let id=time.to_string();
        let mut snapshot=writer.finish(id.clone()).unwrap();
        let mut r=DesktopReport{ai_root_owners:BTreeMap::from([(codex.clone(),"Codex".into()),
            (claude.clone(),"Claude Code".into()),(gemini.clone(),"Gemini CLI".into()),(open.clone(),"OpenCode".into())]),
            model_groups:None,skipped_models:0,growth:None,breakdown:Default::default(),report,
            size_index_id:id,scanned_at_ms:time,scan_duration_ms:None,persistence_error:None,watch_policy:None,
            ai_tool_id:None,project_git:Default::default()};
        r.growth=Some(growth::compare(&store,&snapshot,&r,"all",Some(Analysis{policy:&policy,cancel:Arc::default()})).unwrap());
        store.save(&mut snapshot,&r).unwrap();
        let growth=store.load().unwrap().unwrap().0.growth.unwrap();
        if time == 10 {
            assert!(growth.ai_roots.is_none());
        } else {
            let roots = serde_json::to_value(growth.ai_roots.unwrap()).unwrap();
            let claude = roots.as_array().unwrap().iter().find(|r| r["tool"]=="Claude Code").unwrap();
            let bytes = |key: &str| claude[key].as_str().unwrap().parse::<u64>().unwrap();
            assert_eq!(bytes("after") - bytes("before"), 7);
        }
        let result=growth.sessions.unwrap();
        let db=Connection::open(&snapshot.database).unwrap();
        let matched=|id:&str|result.groups.iter().find(|g|g.tool==id && g.owner==project(project_dir.to_str().unwrap())).unwrap();
        assert_eq!(matched("codex").bytes,"9");
        let c=matched("claude-code");
        assert_eq!((c.count,c.families),(2,1));
        let family=family::page(&db,c.page,0).unwrap();
        assert!(family[0].parent_measured);
        assert_eq!(family[0].descendants,1);
        let tree=family[0].tree_id.unwrap();
        let parent=agents::page(&db,tree,None,0).unwrap().pop().unwrap();
        assert_eq!(parent.thread,"parent");
        assert_eq!(parent.children,1);
        assert_eq!(parent.bytes.as_deref(),Some("10"));
        let leaf=agents::page(&db,tree,Some("parent"),0).unwrap().pop().unwrap();
        assert_eq!(leaf.thread,"agent-one");
        assert_eq!(leaf.children,0);
        assert_eq!(leaf.bytes.as_deref(),if time==10 {Some("11")} else {Some("18")});
        assert_eq!(leaf.delta.as_deref(),if time==10 {None} else {Some("7")});
        assert!(family::page(&db,matched("codex").page,0).unwrap()[0].tree_id.is_none());
        assert_eq!(matched("gemini").bytes,"25");
        assert_eq!(matched("gemini").families,2);
        assert_eq!(matched("opencode").families,1);
        assert_eq!(family::page(&db,matched("opencode").page,0).unwrap()[0].thread.as_deref(),Some("ses_local"));
        assert!(!serde_json::to_string(&result).unwrap().contains("not collected"));
        assert!(result.groups.iter().any(|g|g.owner==Owner::Unmatched && g.bytes=="3" && g.families==2));
        result
    };
    let first=run(10);
    assert_eq!((first.bytes.as_str(),first.files),("58",7));
    assert_eq!(first.previous_ms,None);
    fs::write(child,[0xff;18]).unwrap();
    fs::remove_file(gem.join(".project_root")).unwrap();
    fs::write(gemini.join("projects.json"),serde_json::json!({"projects":{(project_dir.to_str().unwrap()):"shop"}}).to_string()).unwrap();
    let next=run(11);
    assert_eq!(next.previous_ms,Some(10));
    assert_eq!((next.added.as_str(),next.removed.as_str()),("7","0"));
    assert!(next.groups.iter().any(|g|g.tool=="claude-code" && g.delta=="7"));
}

fn scratch(db:&Connection) {
    db.execute_batch("PRAGMA temp_store=FILE; PRAGMA temp.cache_size=-4096; BEGIN").unwrap();
    history::restore(db,None,None).unwrap();
    index::prepare(db).unwrap();
}

fn sample(db:&Connection, rows: &[(&str,u64,Owner)]) {
    for (key,bytes,owner) in rows {
        db.execute("INSERT INTO measured VALUES(?1,?2,?1,?3,NULL,NULL,NULL,0)",
            params![key,bytes.to_string(),owner.encode().unwrap()]).unwrap();
    }
}

#[test]
fn adds_and_removals_reconcile_without_moving_unchanged_bytes_between_projects() {
    let db=Connection::open_in_memory().unwrap();
    scratch(&db);
    sample(&db,&[("a",10,project("alpha")),("removed",2,project("old")),
        ("same",100,project("old")),("lost",8,project("old"))]);
    history::replace(&db,"app",1).unwrap();
    db.execute("DELETE FROM measured",[]).unwrap();
    sample(&db,&[
        ("a",17,project("alpha")), ("b",2,project("beta")), ("unknown",1,Owner::Unmatched),
        ("same",100,project("new")), ("lost",8,Owner::Unmatched)]);
    let result=summarize(&db,history::previous(&db,"app").unwrap(),Insights::default()).unwrap();
    assert_eq!(result.added,"10");
    assert_eq!(result.removed,"2");
    assert_eq!(result.reclassified,2);
    assert_eq!(result.groups[0].owner,project("alpha"));
    assert_eq!(result.groups.iter().map(|g|g.delta.parse::<i128>().unwrap()).sum::<i128>(),8);
    assert_eq!(result.groups.iter().find(|g|g.owner==project("new")).unwrap().delta,"0");
}

#[test]
fn parent_rollup_scales_and_never_inherits_a_different_project() {
    let db=Connection::open_in_memory().unwrap();
    scratch(&db);
    db.execute("WITH RECURSIVE n(i) AS (VALUES(0) UNION ALL SELECT i+1 FROM n WHERE i<2393)
        INSERT INTO measured SELECT i,'8',i,?1,1,i,'0',0 FROM n",[project("one").encode().unwrap()]).unwrap();
    history::replace(&db,"app",1).unwrap();
    db.execute("UPDATE measured SET bytes='10'",[]).unwrap();
    db.execute("INSERT INTO measured VALUES('other','1','file',?1,1,'other','0',0)",[project("two").encode().unwrap()]).unwrap();
    db.execute("INSERT INTO edges SELECT source,thread,family FROM measured WHERE family!=thread",[]).unwrap();
    let result=summarize(&db,history::previous(&db,"app").unwrap(),Insights::default()).unwrap();
    assert_eq!(result.groups.len(),2);
    let first=family::page(&db,0,0).unwrap();
    assert_eq!(first.len(),1);
    assert_eq!(first[0].bytes,"23940");
    assert_eq!(first[0].delta.as_deref(),Some("4788"));
    assert_eq!(first[0].descendants,2393);
    assert!(first[0].parent_measured);
    let other=family::page(&db,1,0).unwrap().pop().unwrap();
    assert!(!other.parent_measured);
    assert_ne!(other.tree_id,first[0].tree_id);
    let root=agents::page(&db,other.tree_id.unwrap(),None,0).unwrap().pop().unwrap();
    assert_eq!((root.count,root.children,root.bytes,root.largest_path),(0,1,None,None));
    let root=agents::page(&db,first[0].tree_id.unwrap(),None,0).unwrap().pop().unwrap();
    assert_eq!((root.count,root.children),(1,2393));
    assert_eq!(root.bytes.as_deref(),Some("10"));
    assert_eq!(root.delta.as_deref(),Some("2"));
}

#[test]
fn indexes_prove_parentage_and_cycles_never_create_groups() {
    let db=Connection::open_in_memory().unwrap();
    scratch(&db);
    let policy = Exclusions::new(&[],false);
    let job = Analysis{policy:&policy,cancel:Arc::default()};
    assert!(family::links(&db,&db,"0:0",&job).is_err());
    db.execute_batch("CREATE TABLE thread_spawn_edges(child_thread_id TEXT,parent_thread_id TEXT);
        INSERT INTO thread_spawn_edges VALUES ('a','b'),('b','c'),('x','y'),('y','x')").unwrap();
    family::links(&db,&db,"0:0",&job).unwrap();
    assert_eq!(family::ancestor(&db,"0:0","a").unwrap().as_deref(),Some("c"));
    assert_eq!(family::ancestor(&db,"0:0","x").unwrap(),None);
}

#[test]
fn scans_only_indexed_files_and_counts_a_shared_hard_link_once() {
    let tmp=tempfile::tempdir().unwrap();
    let base=dunce::canonicalize(tmp.path()).unwrap();
    let root=base.join(".codex");
    let a=base.join("alpha");
    let b=base.join("beta");
    for path in [&a,&b,&root.join("sessions/day"),&root.join("archived_sessions")] {
        fs::create_dir_all(path).unwrap();
    }
    let one=root.join("sessions/day/a.jsonl");
    fs::write(a.join("package.json"),"{}").unwrap();
    fs::write(b.join("package.json"),"{}").unwrap();
    let two=root.join("sessions/day/b.jsonl");
    let archive=root.join("archived_sessions/c.jsonl.zst");
    fs::write(&one,[0xff;12]).unwrap();
    fs::write(&archive,[1;20]).unwrap();
    fs::hard_link(&one,&two).unwrap();
    let db=Connection::open(root.join("state_5.sqlite")).unwrap();
    db.execute_batch("CREATE TABLE threads(id TEXT PRIMARY KEY, rollout_path TEXT, cwd TEXT)").unwrap();
    db.execute_batch("CREATE TABLE thread_spawn_edges(child_thread_id TEXT,parent_thread_id TEXT);
        INSERT INTO thread_spawn_edges VALUES ('c','parent')").unwrap();
    for (id,path,cwd) in [("a",&one,&a),("b",&two,&b),("c",&archive,&b)] {
        db.execute("INSERT INTO threads VALUES(?1,?2,?3)",params![id,path.to_str(),cwd.to_str()]).unwrap();
    }
    drop(db);
    let cancel=AtomicBool::new(false);
    let policy=Exclusions::new(&[],false);
    let store=SavedScanStore::new(base.join("history"));
    let run=|time:u64,partial:bool| {
        let mut writer=IndexWriter::new_in(&store.directory).unwrap();
        writer.category_roots=vec![(root.clone(),"codex".into())];
        writer.track_sessions=true;
        let report=roomit_core::scan_workspace_with_sink(&root,Default::default(),&cancel,|_|{},&mut writer).unwrap();
        // Simulate a live agent appending after enumeration and before attribution.
        if time==10 { fs::write(&archive,[1;21]).unwrap(); }
        let id=time.to_string();
        let mut index=writer.finish(id.clone()).unwrap();
        let mut r=DesktopReport {ai_root_owners:BTreeMap::from([(root.clone(),"Codex".into())]),
            model_groups:None,skipped_models:0,growth:None,breakdown:Default::default(),report,
            size_index_id:id,scanned_at_ms:time,scan_duration_ms:None,persistence_error:None,watch_policy:None,
            ai_tool_id:Some("codex".into()),project_git:Default::default()};
        if partial {
            Connection::open(&index.database).unwrap().execute("UPDATE entries SET complete=0 WHERE kind=1",[]).unwrap();
        }
        r.report.scope="ai".into();
        let captured=Some(Analysis{policy:&policy,cancel:Arc::default()});
        r.growth=Some(growth::compare(&store,&index,&r,"codex",captured).unwrap());
        if time==10 {
            let db=Connection::open(&index.database).unwrap();
            let page=family::page(&db,0,0).unwrap();
            assert_eq!(page[0].thread.as_deref(),Some("parent"));
            assert_eq!(page[0].descendants,1);
        }
        store.save(&mut index,&r).unwrap();
        store.load().unwrap().unwrap().0.growth.unwrap().sessions.unwrap()
    };
    let start=run(10,false);
    assert!(!start.incomplete);
    assert_eq!(start.files,2);
    assert_eq!(start.aliases,1);
    assert_eq!(start.bytes,"32");
    assert!(start.groups.iter().any(|g|g.owner==Owner::Shared&&g.bytes=="12"),"{}",serde_json::to_string(&start).unwrap());
    assert_eq!(start.groups[0].owner,project(b.to_str().unwrap()));
    fs::write(&archive,[2;21]).unwrap();
    assert!(run(11,true).incomplete);
    fs::write(&archive,[3;26]).unwrap();
    let change=run(12,false);
    assert_eq!(change.previous_ms,Some(10));
    assert_eq!(change.added,"6");
    assert_eq!(change.groups[0].delta,"6");
    fs::remove_file(root.join("state_5.sqlite")).unwrap();
    let missing=run(13,false);
    assert!(missing.metadata_missing);
    assert_eq!(missing.removed,"0");
    assert_eq!(missing.groups[0].owner,Owner::Unmatched);
}

#[test]
fn migrates_legacy_snapshots_without_truncating_large_sizes() {
    let old=IndexWriter::new().unwrap().finish("legacy".into()).unwrap();
    let source=Connection::open(&old.database).unwrap();
    source.execute_batch(r#"CREATE TABLE session_reference(scope TEXT,at_ms INTEGER,data TEXT);
        INSERT INTO session_reference VALUES('ai',9,'{"a":[18446744073709551615,{"kind":"project","project":"demo"}]}')"#).unwrap();
    let db=Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE baseline(scope TEXT); INSERT INTO baseline VALUES('ai')").unwrap();
    history::restore(&db,Some(&old),None).unwrap();
    let (size,owner):(String,String)=db.query_row("SELECT bytes,owner FROM session_bytes",[],
        |r|Ok((r.get(0)?,r.get(1)?))).unwrap();
    assert_eq!(size,u64::MAX.to_string());
    assert_eq!(Owner::decode(&owner).unwrap(),project("demo"));
}

#[test]
fn partial_walk_retains_only_active_scopes_without_changing_the_old_index() {
    let tmp=tempfile::tempdir().unwrap();
    let old=IndexWriter::new_in(&tmp.path().join("history #1 %20")).unwrap()
        .finish("prior".into()).unwrap();
    let source=Connection::open(&old.database).unwrap();
    scratch(&source);
    sample(&source,&[("kept",42,project("shop"))]);
    history::replace(&source,"expired",8).unwrap();
    history::replace(&source,"codex",9).unwrap();
    source.execute_batch("COMMIT").unwrap();
    let db=Connection::open_in_memory().unwrap();
    db.execute_batch("BEGIN; CREATE TABLE baseline(scope TEXT); INSERT INTO baseline VALUES('codex')").unwrap();
    history::restore(&db,Some(&old),None).unwrap();
    db.execute_batch("COMMIT").unwrap();
    assert!(db.is_readonly("prior").unwrap());
    assert_eq!(history::previous(&db,"expired").unwrap(),None);
    assert_eq!(history::previous(&db,"codex").unwrap(),Some((2,9)));
    assert_eq!(db.query_row("SELECT count(*) FROM session_bytes",[],|r|r.get::<_,usize>(0)).unwrap(),1);
    assert_eq!(source.query_row("SELECT count(*) FROM session_bytes",[],|r|r.get::<_,usize>(0)).unwrap(),2);
}

#[test]
fn cancel_interrupts_sql_and_preserves_the_previous_reference() {
    let db=Connection::open_in_memory().unwrap();
    scratch(&db);
    sample(&db,&[("online",123,project("shop"))]);
    history::replace(&db,"app",1).unwrap();
    db.execute_batch("COMMIT; BEGIN").unwrap();
    let policy=Exclusions::new(&[],false);
    let job=Analysis{policy:&policy,cancel:Arc::default()};
    job.interruptible(&db);
    db.execute("DELETE FROM session_bytes",[]).unwrap();
    job.cancel.store(true,Ordering::Relaxed);
    let interrupted=db.execute_batch("WITH RECURSIVE n(i) AS (
        VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<100000
    ) SELECT sum(i) FROM n");
    assert_eq!(interrupted.unwrap_err().sqlite_error_code(),Some(rusqlite::ErrorCode::OperationInterrupted));
    db.execute_batch("ROLLBACK").unwrap();
    assert_eq!(db.query_row("SELECT bytes FROM session_bytes",[],|row|row.get::<_,String>(0)).unwrap(),"123");
}

#[test]
fn over_one_hundred_thousand_files_and_edges_survive_paging_and_rescan() {
    let tmp=tempfile::tempdir().unwrap();
    let root=dunce::canonicalize(tmp.path()).unwrap();
    let sessions=root.join("sessions");
    fs::create_dir(&sessions).unwrap();
    let project_dir=root.join("shop");
    fs::create_dir(&project_dir).unwrap();
    fs::write(project_dir.join("package.json"),"{}").unwrap();
    let src=Connection::open(root.join("state_5.sqlite")).unwrap();
    src.execute_batch("CREATE TABLE threads(id TEXT,rollout_path TEXT,cwd TEXT);
        CREATE TABLE thread_spawn_edges(child_thread_id TEXT PRIMARY KEY,parent_thread_id TEXT)").unwrap();
    let prefix=format!("{}{}",sessions.display(),std::path::MAIN_SEPARATOR);
    src.execute("WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<100003)
        INSERT INTO threads SELECT 'id'||i,?1||i||'.jsonl',?2 FROM n",
        params![prefix,project_dir.to_str()]).unwrap();
    src.execute("INSERT INTO thread_spawn_edges SELECT id,CASE WHEN rowid<=50002 THEN 'common' ELSE 'p'||id END FROM threads",[]).unwrap();
    drop(src);
    let policy=Exclusions::new(&[],false);
    let job=Analysis{policy:&policy,cancel:Arc::default()};
    let mut before=None;
    for time in [1,2] {
        let index=IndexWriter::new().unwrap().finish(time.to_string()).unwrap();
        let db=Connection::open(&index.database).unwrap();
        db.execute_batch("PRAGMA temp_store=FILE; PRAGMA cache_size=-4096; PRAGMA temp.cache_size=-4096;
            BEGIN; CREATE TABLE baseline(scope TEXT); INSERT INTO baseline VALUES('codex')").unwrap();
        db.execute("INSERT INTO entries VALUES(1,'0',?1,'',1,?2,NULL)",
            params![sessions.to_str(),map_key(root.to_str().unwrap())]).unwrap();
        db.execute("WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<100003)
            INSERT INTO entries SELECT 0,?1,?2||i||'.jsonl','',1,?3,NULL FROM n",
            params![(u64::MAX-time).to_string(),prefix,map_key(sessions.to_str().unwrap())]).unwrap();
        db.execute("INSERT INTO session_ids SELECT path,path FROM entries WHERE kind=0",[]).unwrap();
        let started=std::time::Instant::now();
        history::restore(&db,before.as_ref(),Some(&job)).unwrap();
        let mut summary=Insights::default();
        index::collect(&db,&[("codex",&root)],&job,&mut summary).unwrap();
        assert!(!summary.metadata_missing && !summary.incomplete);
        let result=summarize(&db,history::previous(&db,"codex").unwrap(),Insights::default()).unwrap();
        history::replace(&db,"codex",time).unwrap();
        db.execute_batch("COMMIT").unwrap();
        eprintln!("100003 indexed files and edges, pass {time}: {:?}",started.elapsed());
        assert_eq!(result.files,100003);
        assert_eq!(result.groups.len(),1);
        assert_eq!(result.groups[0].families,50002);
        assert_eq!(result.bytes,(100003*time).to_string());
        let family=family::page(&db,0,0).unwrap().into_iter().next().unwrap();
        assert_eq!(family.descendants,50002);
        let tree=family.tree_id.unwrap();
        assert_eq!(agents::page(&db,tree,None,0).unwrap()[0].children,50002);
        assert_eq!(agents::page(&db,tree,Some("common"),0).unwrap().len(),10);
        assert_eq!(agents::page(&db,tree,Some("common"),50000).unwrap().len(),2);
        assert_eq!(family::page(&db,0,50000).unwrap().len(),2);
        if time==2 {
            assert_eq!(result.previous_ms,Some(1));
            assert_eq!(result.added,"100003");
            assert_eq!(result.groups[0].delta,"100003");
        }
        drop(db);
        before=Some(index);
    }
}

#[test]
fn explorer_preserves_direct_edges_and_unmeasured_ancestors_per_source() {
    let db = Connection::open_in_memory().unwrap();
    scratch(&db);
    let owner = project("app").encode().unwrap();
    db.execute_batch("INSERT INTO edges VALUES
        ('first','worker','missing'),('first','missing','root'),
        ('first','other','root'),('second','worker','root')").unwrap();
    for (id,source,thread,bytes) in [
        ("report","first","worker","21"), ("backup","first","worker","4"),
        ("entry","first","root","9"), ("another","first","other","3"),
        ("alias","second","worker","1"),
    ] {
        db.execute("INSERT INTO measured VALUES(?1,?2,?1,?3,?4,?5,'root',0)",
            params![id,bytes,owner,source,thread]).unwrap();
    }
    history::replace(&db,"app",5).unwrap();
    db.execute("UPDATE measured SET bytes='18' WHERE identity='report'",[]).unwrap();
    let result=summarize(&db,history::previous(&db,"app").unwrap(),Insights::default()).unwrap();
    assert_eq!(result.groups[0].families,2);
    let families=family::page(&db,0,0).unwrap();
    let tree=families[1].tree_id.unwrap();
    let root=agents::page(&db,tree,None,0).unwrap().pop().unwrap();
    assert_eq!(root.thread,"root");
    assert_eq!(root.children,2);
    assert_eq!(root.bytes.as_deref(),Some("9"));
    let children=agents::page(&db,tree,Some("root"),0).unwrap();
    assert_eq!(children.len(),2);
    assert_eq!(children[0].thread,"other");
    let gap=&children[1];
    assert_eq!(gap.thread,"missing");
    assert_eq!(gap.children,1);
    assert_eq!(gap.count,0);
    assert!(gap.largest_path.is_none() && gap.bytes.is_none() && gap.delta.is_none());
    let worker=agents::page(&db,tree,Some("missing"),0).unwrap().pop().unwrap();
    assert_eq!(worker.thread,"worker");
    assert_eq!(worker.children,0);
    assert_eq!(worker.count,2);
    assert_eq!(worker.bytes.as_deref(),Some("22"));
    assert_eq!(worker.delta.as_deref(),Some("-3"));
    assert_eq!(worker.largest_path.as_deref(),Some("report"));
    let second=families[0].tree_id.unwrap();
    assert_ne!(tree,second);
    let worker=agents::page(&db,second,Some("root"),0).unwrap().pop().unwrap();
    assert_eq!(worker.bytes.as_deref(),Some("1"));
    assert!(agents::page(&db,second,Some("missing"),0).unwrap().is_empty());
    assert!(agents::page(&db,tree,Some("bad/id"),0).is_err());
}

#[test]
fn agent_pages_rank_by_change_then_size_and_keep_unknown_deltas_null() {
    let db=Connection::open_in_memory().unwrap();
    scratch(&db);
    let owner=project("one").encode().unwrap();
    for (thread,bytes) in [("new",0),("small",4),("large",20),("lost",8),("moved",4)] {
        db.execute("INSERT INTO measured VALUES(?1,?2,?1,?3,'src',?1,'root',0)",
            params![thread,bytes.to_string(),owner]).unwrap();
    }
    db.execute("INSERT INTO edges SELECT source,thread,family FROM measured",[]).unwrap();
    history::replace(&db,"app",1).unwrap();
    db.execute("UPDATE session_bytes SET owner=?1 WHERE identity='moved'",[project("other").encode().unwrap()]).unwrap();
    db.execute_batch("UPDATE measured SET bytes=CASE identity WHEN 'new' THEN '3'
        WHEN 'small' THEN '6' WHEN 'large' THEN '22' WHEN 'lost' THEN '0' ELSE '10' END").unwrap();
    let result=summarize(&db,history::previous(&db,"app").unwrap(),Insights::default()).unwrap();
    let group=result.groups.iter().find(|g| g.owner==project("one")).unwrap();
    let tree=family::page(&db,group.page,0).unwrap()[0].tree_id.unwrap();
    let page=agents::page(&db,tree,Some("root"),0).unwrap();
    assert_eq!(page.iter().map(|m|m.thread.as_str()).collect::<Vec<_>>(),
        vec!["new","large","small","lost","moved"]);
    assert_eq!(page[3].delta.as_deref(),Some("-8"));
    assert_eq!(page[3].bytes.as_deref(),Some("0"));
    assert_eq!(page[4].delta,None);
    let legacy:family::Family=serde_json::from_str(r#"{"thread":"root","parentMeasured":false,
        "descendants":5,"count":5,"bytes":"41","delta":null,"largestPath":"large"}"#).unwrap();
    assert_eq!(legacy.tree_id,None);
}

#[test]
fn conflicting_codex_ids_do_not_assign_a_rollout_to_the_last_agent() {
    let tmp=tempfile::tempdir().unwrap();
    let root=dunce::canonicalize(tmp.path()).unwrap();
    let sessions=root.join("sessions");
    fs::create_dir(&sessions).unwrap();
    let path=sessions.join("conflict.jsonl");
    fs::write(&path,[0xff;3]).unwrap();
    let mut writer=IndexWriter::new().unwrap();
    writer.category_roots=vec![(root.clone(),"codex".into())];
    writer.track_sessions=true;
    let source=Connection::open(root.join("state_5.sqlite")).unwrap();
    source.execute_batch("CREATE TABLE threads(id TEXT,rollout_path TEXT,cwd TEXT);
        CREATE TABLE thread_spawn_edges(child_thread_id TEXT,parent_thread_id TEXT);
        INSERT INTO thread_spawn_edges VALUES('a','root'),('b','root')").unwrap();
    source.execute("INSERT INTO threads VALUES('a',?1,NULL),('b',?1,NULL),('a',?1,NULL)",[path.to_str()]).unwrap();
    drop(source);
    roomit_core::scan_workspace_with_sink(&root,Default::default(),&AtomicBool::new(false),|_|{},&mut writer).unwrap();
    let index=writer.finish("one".into()).unwrap();
    let db=Connection::open(&index.database).unwrap();
    let policy=Exclusions::new(&[],false);
    let job=Analysis{policy:&policy,cancel:Arc::default()};
    history::restore(&db,None,None).unwrap();
    let mut summary=Insights::default();
    index::collect(&db,&[("codex",&root)],&job,&mut summary).unwrap();
    let result=summarize(&db,None,summary).unwrap();
    assert_eq!(result.bytes,"3");
    assert!(!result.metadata_missing);
    let family=family::page(&db,0,0).unwrap().pop().unwrap();
    assert!(family.tree_id.is_none() && family.thread.is_none());
}
