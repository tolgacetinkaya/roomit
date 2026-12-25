use super::*;

fn repository(path:&Path)->git2::Repository {
    let repo=git2::Repository::init(path).unwrap();
    {
        let tree=repo.find_tree(repo.index().unwrap().write_tree().unwrap()).unwrap();
        let sig=git2::Signature::now("Test","test@example.invalid").unwrap();
        repo.commit(Some("HEAD"),&sig,&sig,"initial",&tree,&[]).unwrap();
    }
    repo
}

fn link(repo:&git2::Repository,path:&Path,name:&str){
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    repo.worktree(name,path,None).unwrap();
}

#[test]
fn git_and_tool_layouts_separate_creator_evidence_from_usage() {
    let tmp=tempfile::tempdir().unwrap();
    let home=dunce::canonicalize(tmp.path()).unwrap();
    let project=home.join("src/app");
    let repo=repository(&project);
    let codex=home.join(".codex/worktrees/a1/app");
    let claude=project.join(".claude/worktrees/login");
    let manual=home.join("misc/codex-branch");
    let opencode=home.join(".local/share/opencode/worktree/project-id/delta");
    link(&repo,&codex,"test-codex");
    link(&repo,&claude,"test-claude");
    link(&repo,&manual,"codex-branch");
    link(&repo,&opencode,"delta");
    fs::write(codex.join("data"),[1;10]).unwrap();
    fs::write(claude.join("data"),[2;30]).unwrap();
    fs::write(manual.join("data"),[3;40]).unwrap();
    fs::create_dir_all(manual.join("pkg")).unwrap();
    let policy=Exclusions::new(&[],false);
    let cancel=AtomicBool::new(false);
    let mut scan=Scan::new(Policy{home:&home,excluded:&policy},&cancel);
    scan.managed_locations().unwrap();
    assert!(scan.projects.contains(&project));
    scan.seed(&manual.join("pkg"),BTreeSet::from(["Claude Code".into()]));
    scan.seed(&codex,BTreeSet::from(["Claude Code".into()]));
    scan.seed(&project,BTreeSet::new());
    let report=scan.measure(|_|{}).unwrap();
    assert_eq!(report.rows.len(),4);
    assert_eq!(report.skipped,0);
    assert!(report.rows.iter().all(|r|r.project==project && !r.partial));
    let find=|p:&Path|report.rows.iter().find(|row|row.path==p).unwrap();
    assert_eq!(find(&codex).tool,Some("Codex"));
    assert_eq!(find(&codex).bytes,"10");
    assert!(find(&codex).used_by.contains("Claude Code"));
    assert_eq!(find(&claude).tool,Some("Claude Code"));
    assert_eq!(find(&claude).bytes,"30");
    assert_eq!(find(&manual).tool,None);
    assert!(find(&manual).used_by.contains("Claude Code"));
    assert_eq!(find(&manual).bytes,"40");
    assert_eq!(find(&opencode).tool,Some("OpenCode"));
    assert_eq!(find(&opencode).bytes,"0");
}

#[test]
fn nested_checkouts_hard_links_and_exclusions_do_not_inflate_sizes(){
    let tmp=tempfile::tempdir().unwrap();
    let home=dunce::canonicalize(tmp.path()).unwrap();
    let project=home.join("src/app");
    let repo=repository(&project);
    let outer=home.join(".codex/worktrees/outer");
    let inner=outer.join("nested");
    link(&repo,&outer,"outer");
    link(&repo,&inner,"inner");
    fs::write(outer.join("file"),[3;12]).unwrap();
    fs::hard_link(outer.join("file"),inner.join("link")).unwrap();
    fs::write(inner.join("file"),[3;15]).unwrap();
    let ignored=inner.join("secret");
    fs::write(&ignored,[1;100]).unwrap();
    let policy=Exclusions::new(&[ignored],false);
    let cancel=AtomicBool::new(false);
    let mut scan=Scan::new(Policy{home:&home,excluded:&policy},&cancel);
    scan.managed_locations().unwrap();
    scan.seed(&outer,BTreeSet::new());
    let report=scan.measure(|_|{}).unwrap();
    assert_eq!(report.duplicates,1);
    assert_eq!(report.rows[0].tool,Some("Codex"));
    assert_eq!(report.rows[1].tool,None);
    assert_eq!(report.rows[1].duplicate_links,1);
    assert_eq!(report.rows.len(),2);
    assert_eq!(report.rows.iter().map(|row|row.bytes.parse::<u64>().unwrap()).sum::<u64>(),27);
    let policy=Exclusions::new(&[inner],false);
    let mut scan=Scan::new(Policy{home:&home,excluded:&policy},&cancel);
    scan.seed(&project,BTreeSet::new());
    let report=scan.measure(|_|{}).unwrap();
    assert_eq!(report.rows.len(),1);
    assert_eq!(report.rows[0].bytes,"12");
}

#[test]
fn stale_or_mismatched_records_are_not_a_checkout(){
    let tmp=tempfile::tempdir().unwrap();
    let home=dunce::canonicalize(tmp.path()).unwrap();
    let project=home.join("src/demo");
    let repo=repository(&project);
    let cursor=home.join(".cursor/worktrees/demo/fix");
    let fake=home.join("elsewhere");
    link(&repo,&cursor,"valid");
    link(&repo,&fake,"stale");
    fs::write(fake.join(".git"),"gitdir: ../src/demo/.git/worktrees/valid\n").unwrap();
    fs::write(cursor.join(".git"),"gitdir: ../../../../src/demo/.git/worktrees/valid\n").unwrap();
    let policy=Exclusions::new(&[],false);
    let cancel=AtomicBool::new(false);
    let mut scan=Scan::new(Policy{home:&home,excluded:&policy},&cancel);
    scan.managed_locations().unwrap();
    let report=scan.measure(|_|{}).unwrap();
    assert_eq!(report.rows.len(),1);
    assert_eq!(report.rows[0].tool,Some("Cursor"));
    assert_eq!(report.skipped,1);
    cancel.store(true,Ordering::Relaxed);
    assert!(Scan::new(Policy{home:&home,excluded:&policy},&cancel).measure(|_|{}).is_err());
}
