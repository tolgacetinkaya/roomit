use super::*;
use crate::monitor::ToolGpu;

const START: u64 = 2 * RETENTION;

fn gpu(status: gpu::Status, percent: Option<f64>) -> gpu::Reading {
    gpu::Reading {
        status, percent, reason: "private data".into(),
        measured_processes: 1, total_processes: 1,
    }
}

fn process(id: Option<&str>, cpu: Option<f32>) -> ProcessRow {
    ProcessRow {
        pid: 30313, name:"private-process".into(), tool_id:id.map(String::from),
        cpu_percent:cpu, memory_bytes:"100".into(),
        app_id:"private-app".into(), app_name:"private-name".into(), app_category:"ai",
        gpu: gpu(gpu::Status::Measured, Some(70.)), vram_bytes:None, tcp:None,
    }
}

fn sample(at:u64, rows: Vec<ProcessRow>) -> Snapshot {
    Snapshot {
        sampled_at_ms:at, cpu_percent:Some(99.), memory_used:"101".into(),
        memory_total:"150".into(), memory_installed:None, memory_available:"49".into(),
        processes:rows, networks:vec![], cpu_count:4, gpu_status:String::new(),
        app_network_status:String::new(),
        gpu_ai:gpu(gpu::Status::Partial,Some(46.)),
        gpu_tools:vec![ToolGpu {
            tool_id:"codex".into(), reading:gpu(gpu::Status::Measured,Some(35.))
        }],
        app_gpu:vec![], device_groups:None,
        #[cfg(target_os="macos")] gpu_shared_bytes:None,
    }
}

#[test]
fn combines_measured_tools_without_storing_process_or_network_details() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path().into());
    let mut codex = process(Some("codex"), Some(12.));
    let mut tcp = codex.tcp.take().unwrap_or_default();
    tcp.measured = 1;
    tcp.connections = 2;
    tcp.received_per_second = Some(120.);
    tcp.sent_per_second = Some(0.);
    codex.tcp = Some(tcp);
    store.record(&sample(START,vec![codex,process(Some("codex"),Some(3.)),
        process(Some("claude-code"),Some(9.)),process(None,Some(56.)),
        process(Some("private-path"),Some(18.))]));
    let bounds = [START,START+MINUTE];
    let history = store.read(None,&bounds,START).unwrap();
    assert_eq!(history.tool_ids, ["codex","claude-code"]);
    let bucket=&history.buckets[0];
    assert_eq!(bucket.cpu.as_ref().unwrap().average,24.);
    assert_eq!(bucket.ram.as_ref().unwrap().peak,300.);
    assert_eq!(bucket.gpu.as_ref().unwrap().peak,46.);
    assert!(bucket.gpu.as_ref().unwrap().partial);
    assert_eq!(bucket.download.as_ref().unwrap().average,120.);
    assert_eq!(bucket.upload.as_ref().unwrap().peak,0.);
    assert!(bucket.download.as_ref().unwrap().partial);
    let tool=store.read(Some("codex"),&bounds,START).unwrap();
    assert_eq!(tool.buckets[0].gpu.as_ref().unwrap().peak,35.);
    assert!(!tool.buckets[0].gpu.as_ref().unwrap().partial);
    assert_eq!(tool.buckets[0].cpu.as_ref().unwrap().average,15.);
    let json=serde_json::to_string(&tool).unwrap();
    assert!(json.contains("toolIds") && !json.contains("private"));
    let path=store.path.clone();
    drop(store);
    let db=Connection::open(path).unwrap();
    let leaked:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM minutes WHERE
        tool LIKE '%private%' OR data LIKE '%private%' OR data LIKE '%30313%')", [],|r|r.get(0)).unwrap();
    assert!(!leaked);
}

#[test]
fn deduplicates_across_restart_and_weights_samples_not_minutes() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::new(dir.path().into());
    for (n,cpu) in [(0,Some(3.)),(2_000,Some(12.)),(MINUTE,Some(30.)),
        (MINUTE,Some(80.)),(MINUTE-1,Some(98.)),(MINUTE+3_000,None)] {
        store.record(&sample(START+n, vec![process(Some("codex"),cpu)]));
        if n == 2_000 {
            drop(store);
            store = Store::new(dir.path().into());
            store.record(&sample(START+n,vec![process(Some("codex"),Some(88.))]));
        }
    }
    let bounds=[START-MINUTE,START,START+2*MINUTE,START+3*MINUTE];
    let history=store.read(None,&bounds,START+2*MINUTE).unwrap();
    let buckets=history.buckets;
    assert_eq!(buckets.len(),3);
    assert_eq!(buckets[0].samples,0);
    assert_eq!(buckets[1].samples,4);
    assert_eq!(buckets[2].samples,0);
    let cpu=buckets[1].cpu.as_ref().unwrap();
    assert_eq!((cpu.average,cpu.peak,cpu.count,cpu.partial),(15.,30.,3,true));
    assert!(buckets[0].ram.is_none() && buckets[1].download.is_none());
    assert_eq!(buckets[1].ram.as_ref().unwrap().count,4);
}

#[test]
fn idle_stopped_missing_and_warmup_are_distinct() {
    let dir=tempfile::tempdir().unwrap();
    let store=Store::new(dir.path().into());
    store.record(&sample(START, vec![]));
    store.record(&sample(START+MINUTE,vec![process(None,Some(51.))]));
    let mut warming=sample(START+2*MINUTE,vec![process(Some("codex"),None)]);
    warming.gpu_ai=gpu(gpu::Status::WarmingUp,Some(42.));
    store.record(&warming);
    let bounds=[START,START+MINUTE,START+2*MINUTE,START+3*MINUTE];
    let history=store.read(None,&bounds,START+3*MINUTE).unwrap();
    assert!(history.buckets[0].ram.is_none());
    assert_eq!(history.buckets[1].cpu.as_ref().unwrap().average,0.);
    assert!(history.buckets.iter().all(|b| b.gpu.is_none()));
    assert!(history.buckets[2].cpu.is_none());
    let tool=store.read(Some("codex"),&bounds,START+3*MINUTE).unwrap();
    assert_eq!(tool.buckets[1].samples,0);
    assert_eq!(tool.buckets[2].samples,1);
}

#[test]
fn bounds_current_minute_retention_and_invalid_requests() {
    let dir=tempfile::tempdir().unwrap();
    let store=Store::new(dir.path().into());
    store.record(&sample(START,vec![process(Some("codex"),Some(12.))]));
    let now=START+RETENTION;
    store.record(&sample(now-MINUTE,vec![process(Some("claude-code"),Some(0.))]));
    drop(store);
    let store=Store::new(dir.path().into());
    let bounds:Vec<_>=(0..=60).rev().map(|i|now-i*MINUTE).collect();
    let history=store.read(None,&bounds,now).unwrap();
    assert_eq!(history.tool_ids,["claude-code"]);
    assert_eq!(history.buckets.len(),60);
    assert_eq!(history.buckets[59].samples,1);
    let db=Connection::open(&store.path).unwrap();
    assert_eq!(db.query_row("SELECT count(*) FROM minutes",[],|r|r.get::<_,usize>(0)).unwrap(),2);
    for invalid in [vec![],vec![START],vec![START,START],vec![START,1],
        vec![START,START+1],vec![START,now+MINUTE],(0..62).map(|i|START+i*MINUTE).collect()] {
        assert!(store.read(None,&invalid,now).is_err());
    }
    assert!(store.read(Some("private"),&bounds,now).is_err());
}

#[test]
fn clock_correction_allows_fresh_measurements() {
    let dir=tempfile::tempdir().unwrap();
    let store=Store::new(dir.path().into());
    store.record(&sample(START+60*MINUTE,vec![process(Some("codex"),Some(42.))]));
    store.record(&sample(START,vec![process(Some("claude-code"),Some(7.))]));
    let history=store.read(None,&[START,START+MINUTE],START).unwrap();
    assert_eq!(history.tool_ids,["claude-code"]);
    assert_eq!(history.buckets[0].cpu.as_ref().unwrap().average,7.);
}

#[test]
fn storage_failure_does_not_abort_live_sampling_or_return_a_fake_history() {
    let dir=tempfile::tempdir().unwrap();
    let store=Store::new(dir.path().into());
    std::fs::create_dir_all(store.directory()).unwrap();
    std::fs::write(&store.path,"invalid db").unwrap();
    store.record(&sample(START,vec![process(Some("codex"),Some(1.))]));
    assert!(store.read(None,&[START,START+MINUTE],START).is_err());
}
