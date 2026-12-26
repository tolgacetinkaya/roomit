pub(crate) mod attribution;
mod tcp;
use crate::inventory::{catalog, Tool};
use serde::Serialize;
use std::{collections::{HashMap,HashSet}, sync::{Arc, Mutex}, time::{Instant, SystemTime, UNIX_EPOCH}};
use sysinfo::{Networks, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

#[derive(Default, Clone)]
pub(crate) struct Monitor(pub Arc<Mutex<Sampler>>);
pub(crate) struct Sampler {
    tcp: tcp::Collector,
    system: System, networks: Networks, network_baselines: HashMap<String,(u64,u64)>,
    gpu: crate::gpu::Collector, process_starts: HashMap<u32,u64>, last: Option<Instant>, cached: Option<Snapshot>,
}
impl Default for Sampler {
    fn default() -> Self { Self { system: System::new(), networks: Networks::new(), network_baselines: HashMap::new(), tcp: Default::default(), gpu: Default::default(), process_starts: HashMap::new(), last: None, cached: None } }
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProcessRow {
    pub pid: u32, pub name: String, pub tool_id: Option<String>, pub cpu_percent: Option<f32>, pub memory_bytes: Option<String>,
    pub app_id: String, pub app_name: String, pub app_category: &'static str,
    pub gpu: crate::gpu::Reading,
    pub vram_bytes: Option<String>,
    pub tcp: Option<tcp::Reading>,
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ToolGpu { pub tool_id: String, pub reading: crate::gpu::Reading }
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AppGpu { pub app_id: String, pub reading: crate::gpu::Reading }
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NetworkRow { pub name: String, pub received_per_second: Option<f64>, pub sent_per_second: Option<f64> }
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Snapshot {
    #[cfg(target_os="macos")]
    pub gpu_shared_bytes: Option<String>,
    #[serde(skip_serializing_if="Option::is_none")]
    pub device_groups: Option<Vec<crate::devices::live::Group>>,
    pub sampled_at_ms: u64, pub cpu_percent: Option<f32>, pub memory_used: String, pub memory_total: String,
    pub memory_installed: Option<String>,
    pub memory_available: String,
    pub processes: Vec<ProcessRow>, pub networks: Vec<NetworkRow>, pub cpu_count: usize,
    pub gpu_status: String, pub app_network_status: String,
    pub gpu_ai: crate::gpu::Reading, pub gpu_tools: Vec<ToolGpu>,
    pub app_gpu: Vec<AppGpu>,
}

// Group by measured identity, never by arbitrary parentage or command text.
// Only an opaque key is exported; executable paths stay in the native sampler.
fn application_identity(name: &str, exe: Option<&std::path::Path>, tool: Option<&str>, pid: u32, start: u64, tools: &[Tool]) -> (String,String) {
    if let Some(id) = tool {
        let label = tools.iter().find(|tool| tool.id == id).map(|tool| tool.name.clone()).unwrap_or_else(|| id.into());
        return (format!("tool:{id}"), label);
    }
    let Some(exe) = exe.filter(|path|path.is_absolute()) else { return (format!("process:{pid}:{start}"),name.into()) };
    let path = exe.to_string_lossy().replace('\\',"/");
    let path = if cfg!(windows) {path.to_lowercase()} else {path};
    let binary = name.to_lowercase();
    let binary = binary.trim_end_matches(".exe");
    let mut identity = path.clone();
    let mut label = name.strip_suffix(".exe").unwrap_or(name).to_owned();
    if cfg!(target_os="macos") && !crate::development::installer(name,&path) {
        if let Some(at) = path.find(".app/") {
            identity = path[..at+4].into();
            label = std::path::Path::new(&identity).file_stem().unwrap_or_default().to_string_lossy().into_owned();
        }
    }
    for (marker, binaries, app) in [
        ("/google/chrome/application/", &["chrome","chrome_crashpad_handler"][..], "Google Chrome"),
        ("/docker/docker/", &["docker desktop","com.docker.backend","com.docker.build","com.docker.proxy","vpnkit"][..], "Docker Desktop"),
    ] {
        if binaries.contains(&binary) && !crate::development::installer(name,&path) {
            if let Some(at) = path.find(marker) { identity = path[..at+marker.len()-1].into(); label = app.into(); break; }
        }
    }
    if let Some((root, product)) = crate::development::identity(name, &path) {
        // Keep the existing Docker grouping where the vendor path is known.
        if label != "Docker Desktop" { identity = root; label = product; }
    }
    use std::hash::{Hash,Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new(); identity.hash(&mut hash);
    (format!("app:{:016x}",hash.finish()),label)
}
#[cfg(windows)]
fn installed_kib_to_bytes(kib:u64)->Option<u64>{kib.checked_mul(1024).filter(|bytes|*bytes>0)}
fn installed_memory()->Option<u64>{
    #[cfg(windows)] {
        // Firmware capacity is stable for the lifetime of this process. Read
        // once, without spawning commands or confusing it with OS-visible RAM.
        static INSTALLED:std::sync::OnceLock<Option<u64>>=std::sync::OnceLock::new();
        *INSTALLED.get_or_init(||{
            let mut kib=0;
            let ok=unsafe{windows_sys::Win32::System::SystemInformation::GetPhysicallyInstalledSystemMemory(&mut kib)};
            if ok==0 {None}else{installed_kib_to_bytes(kib)}
        })
    }
    #[cfg(not(windows))] {None}
}
fn network_rates(previous: Option<(u64,u64)>, current:(u64,u64), seconds: Option<f64>) -> (Option<f64>,Option<f64>) {
    match (previous,seconds) {
        (Some((rx,tx)),Some(s)) if (0.2..=15.0).contains(&s) && current.0>=rx && current.1>=tx => (Some((current.0-rx) as f64/s),Some((current.1-tx) as f64/s)),
        _ => (None,None),
    }
}
fn stable_process_ids(current:&HashMap<u32,u64>,previous:&HashMap<u32,u64>)->HashSet<u32>{
    current.iter().filter(|(pid,start)|**start!=0 && previous.get(pid)==Some(start)).map(|(pid,_)|*pid).collect()
}
#[derive(Clone)]
struct App { id: String, label: String, category: &'static str }

fn owned_helper(child_name: &str, child_exe: Option<&std::path::Path>, parent_name: &str,
    parent_exe: Option<&std::path::Path>, owner: &App) -> bool {
    let (Some(child),Some(parent)) = (child_exe,parent_exe) else { return false };
    let path = child.to_string_lossy().replace('\\',"/").to_lowercase();
    if crate::development::installer(child_name,&path) { return false; }
    let name = child_name.to_lowercase();
    let binary = name.trim_end_matches(".exe");
    if owner.label == "Rider" && crate::development::rider_backend(binary) {
        // ReadyToRun helpers live outside the launcher directory.
        if path.contains("/rider/r2r/") { return true; }
        if let Some(root) = parent.parent().filter(|dir| dir.ends_with("bin")).and_then(|dir|dir.parent()) {
            if child.starts_with(root.join("lib").join("ReSharperHost")) { return true; }
        }
    }
    if owner.category=="other" && !matches!(owner.label.to_lowercase().as_str(), "postman"|"google chrome"|"docker desktop") {
        return false;
    }
    if same_install_helper(child_name,Some(child),parent_name,Some(parent)) { return true; }
    if let Some(root) = parent.parent() {
        if let Ok(relative) = child.strip_prefix(root) {
            if relative.starts_with("resources") && matches!(binary,"node"|"electron"|"utility"|"crashpad_handler"|"chrome_crashpad_handler") {
                return true;
            }
        }
    }
    false
}

fn same_install_helper(child_name: &str, child_exe: Option<&std::path::Path>, parent_name: &str, parent_exe: Option<&std::path::Path>) -> bool {
    let child = child_name.to_lowercase().trim_end_matches(".exe").to_string();
    let parent = parent_name.to_lowercase().trim_end_matches(".exe").to_string();
    if !["chrome_crashpad_handler", "crashpad_handler", "electron", "node", "utility"].contains(&child.as_str()) || ["node", "nodejs", "python", "python3", "bun"].contains(&parent.as_str()) { return false; }
    match (child_exe.and_then(|p|p.parent()),parent_exe.and_then(|p|p.parent())) {
        (Some(child),Some(parent)) => if cfg!(windows) { child.to_string_lossy().eq_ignore_ascii_case(&parent.to_string_lossy()) } else { child==parent },
        _ => false,
    }
}
pub(crate) fn process_tool(name: &str, exe: &str, script: &str, tools: &[Tool]) -> Option<String> {
    let name = name.to_lowercase().trim_end_matches(".exe").to_string(); let exe = exe.replace('\\', "/").to_lowercase();
    if crate::development::installer(&name,&exe) { return None; }
    // macOS can truncate process names. The containing bundle and helper
    // executable identify an Electron worker even when its parent has exited.
    if let Some((bundle,inside))=exe.split_once(".app/contents/frameworks/") {
        let product=bundle.rsplit('/').next().unwrap_or_default();
        let helper=inside.rsplit('/').next().unwrap_or_default();
        if helper.strip_prefix(product).is_some_and(|suffix| suffix==" helper" || suffix.starts_with(" helper (")) {
            if let Some(tool)=tools.iter().find(|tool|tool.app_names.iter().any(|label|label.to_lowercase()==product)) {
                return Some(tool.id.clone());
            }
        }
    }
    if let Some((bundle,"electron"))=exe.split_once(".app/contents/macos/") {
        let product=bundle.rsplit('/').next().unwrap_or_default();
        if let Some(tool)=tools.iter().find(|tool|tool.app_names.iter().any(|label|label.to_lowercase()==product)) {
            return Some(tool.id.clone());
        }
    }
    // Local model engines may run under a different executable name. Require
    // both a known worker name and a product-specific installation/data path;
    // an arbitrary llama-server or child process is not an AI-tool identity.
    if ["llama-server", "llm-engine-host", "lmstudio-daemon"].contains(&name.as_str()) &&
        (exe.contains("/.lmstudio/") || exe.contains("/lm studio/") || exe.contains("/lm-studio/")) {return Some("lmstudio".into());}
    if ["ollama_llama_server", "llama-server"].contains(&name.as_str()) &&
        (exe.contains("/ollama/") || exe.contains("/.ollama/")) {return Some("ollama".into());}
    if name == "claude" && (exe.contains("/claude_") || exe.contains("/programs/claude/") || exe.contains("/anthropicclaude/") || exe.contains("/anthropic.claude_") || exe.contains("/claude.app/")) { return Some("claude".into()); }
    for tool in tools {
        if tool.commands.iter().any(|c| c == &name) { return Some(tool.id.clone()); }
        // Electron app names and fixed package identifiers; never match arbitrary prompt text.
        if tool.app_names.iter().any(|n| n.to_lowercase() == name) { return Some(tool.id.clone()); }
        if tool.id == "codex" && exe.contains("/openai.codex_") &&
            matches!(name.as_str(),"chatgpt"|"codex-app-server"|"codex-command-runner"|"codex-windows-sandbox"|"chrome_crashpad_handler"|"crashpad_handler") {
            return Some(tool.id.clone());
        }
        if tool.id == "chatgpt" && exe.contains("/openai.chatgpt") &&
            matches!(name.as_str(),"chrome_crashpad_handler"|"crashpad_handler") { return Some(tool.id.clone()); }
    }
    if ["node", "nodejs", "bun"].contains(&name.as_str()) {
        let script = script.replace('\\', "/").to_lowercase();
        for (marker, id) in [("/node_modules/@openai/codex/", "codex"), ("/node_modules/@anthropic-ai/claude-code/", "claude-code"), ("/node_modules/@google/gemini-cli/", "gemini"), ("/node_modules/opencode-ai/", "opencode"), ("/node_modules/@qwen-code/qwen-code/", "qwen"), ("/node_modules/@moonshot-ai/kimi-code/", "kimi")] {
            if script.contains(marker) { return Some(id.into()); }
        }
    }
    None
}
impl Sampler {
    #[cfg(test)]
    pub fn sample(&mut self) -> Snapshot { self.sample_with_devices(false) }
    pub fn sample_with_devices(&mut self, devices: bool) -> Snapshot {
        self.sample_for_history(devices, None).0
    }
    pub(crate) fn sample_for_history(
        &mut self,
        devices: bool,
        policy: Option<&roomit_core::Exclusions>,
    ) -> (Snapshot, Vec<attribution::Group>) {
        let now = Instant::now();
        if self.last.is_some_and(|last| now.duration_since(last).as_secs_f64() < 1.0) {
            if let Some(cached) = &self.cached {
                let mut snapshot = cached.clone();
                if !devices { snapshot.device_groups = None; }
                // Never attach new workspace evidence to an earlier observation.
                return (snapshot, Vec::new());
            }
        }
        let seconds = self.last.map(|last| now.duration_since(last).as_secs_f64());
        let warmed = seconds.is_some_and(|s| (0.2..=15.0).contains(&s));
        self.system.refresh_memory(); self.system.refresh_cpu_usage();
        self.system.refresh_processes_specifics(ProcessesToUpdate::All, true,
            ProcessRefreshKind::nothing().with_cpu().with_memory().with_exe(UpdateKind::OnlyIfNotSet).with_cmd(UpdateKind::OnlyIfNotSet).without_tasks());
        self.networks.refresh(true);
        let process_starts: HashMap<_,_> = self.system.processes().iter().map(|(pid,p)|(pid.as_u32(),p.start_time())).collect();
        let stable_pids=if warmed {stable_process_ids(&process_starts,&self.process_starts)}else{HashSet::new()};
        let gpu_frame = self.gpu.sample();
        let dedicated = self.gpu.dedicated();
        let tcp = self.tcp.sample(&stable_pids, seconds);
        let gpu_reading=|pids:&[u32]|{
            let mut reading=gpu_frame.reading(pids,&stable_pids);
            if gpu_frame.status==crate::gpu::Status::Measured && !pids.is_empty() && pids.iter().all(|pid|process_starts.get(pid)==Some(&0)){
                reading.percent=None;reading.status=crate::gpu::Status::Unavailable;
                reading.reason="GPU usage could not be attributed because the process start identity could not be verified.".into();
            }
            reading
        };
        let tools = catalog(); let cpu_count = self.system.cpus().len().max(1);
        let mut owners: HashMap<u32, String> = HashMap::new();
        for (pid, p) in self.system.processes() {
            let exe = p.exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            let script = p.cmd().get(1).map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            if let Some(tool) = process_tool(&p.name().to_string_lossy(), &exe, &script, &tools) { owners.insert(pid.as_u32(), tool); }
        }
        // Resolve only directly identified CLIs. Helpers inherit tool ownership
        // below, but cannot inherit a potentially unrelated working directory.
        let projects = policy.map(|policy| {
            attribution::resolve(&self.system, &owners, &tools, policy)
        });
        // Classify before sampling totals. Every consumer (including GPU)
        // uses the same PID-to-application assignment.
        let mut apps: HashMap<u32, App> = self.system.processes().iter().map(|(pid,p)| {
            let name = p.name().to_string_lossy();
            let tool = owners.get(&pid.as_u32()).map(String::as_str);
            let (id, label) = application_identity(&name,p.exe(),tool,pid.as_u32(),p.start_time(),&tools);
            let category = if tool.is_some() { "ai" }
                else if p.exe().is_some_and(|exe| crate::development::identity(&name, &exe.to_string_lossy()).is_some()) { "development" }
                else { "other" };
            (pid.as_u32(), App { id, label, category })
        }).collect();
        // Only bundled helpers inherit a parent's identity. Terminals, build
        // jobs and other applications launched by the user stay independent.
        for _ in 0..16 {
            let mut added = Vec::new();
            for (pid,p) in self.system.processes() {
                let child = pid.as_u32();
                if owners.contains_key(&child) { continue; }
                let Some(ppid) = p.parent() else { continue; };
                let Some(parent) = self.system.process(ppid) else { continue; };
                let Some(owner) = apps.get(&ppid.as_u32()) else { continue; };
                if owner.id == apps[&child].id || parent.start_time()==0 || p.start_time()<parent.start_time() { continue; }
                if owned_helper(&p.name().to_string_lossy(),p.exe(),&parent.name().to_string_lossy(),parent.exe(),owner) {
                    added.push((child,owner.clone(),owners.get(&ppid.as_u32()).cloned()));
                }
            }
            if added.is_empty() { break; }
            for (child,app,tool) in added {
                apps.insert(child,app);
                if let Some(tool) = tool { owners.insert(child,tool); }
            }
        }
        let mut processes: Vec<_> = self.system.processes().iter().filter(|(pid, _)| pid.as_u32() != 0).map(|(pid,p)| {
            let App { id:app_id,label:app_name,category:app_category } = apps.remove(&pid.as_u32()).unwrap();
            let stable = stable_pids.contains(&pid.as_u32());
            ProcessRow {
            pid: pid.as_u32(), name: p.name().to_string_lossy().into_owned(), tool_id: owners.get(&pid.as_u32()).cloned(),
            app_id, app_name, app_category,
            cpu_percent: (stable && (p.memory()>0 || p.exe().is_some()) && p.cpu_usage().is_finite()).then(|| (p.cpu_usage() / cpu_count as f32).clamp(0.0, 100.0)),
            // sysinfo also returns zero when resident memory cannot be read.
            memory_bytes: (p.memory()>0).then(||p.memory().to_string()),
            gpu: gpu_reading(&[pid.as_u32()]),
            vram_bytes: dedicated.get(&pid.as_u32()).copied().flatten()
                .filter(|_| stable_pids.contains(&pid.as_u32())).map(|bytes| bytes.to_string()),
            tcp: tcp.as_ref().filter(|_| stable_pids.contains(&pid.as_u32()))
                .and_then(|rows| rows.get(&pid.as_u32()).cloned().or_else(|| cfg!(windows).then(Default::default))),
        }}).collect();
        processes.sort_by(|a,b| b.memory_bytes.as_deref().and_then(|v|v.parse::<u64>().ok()).cmp(&a.memory_bytes.as_deref().and_then(|v|v.parse::<u64>().ok())).then(a.pid.cmp(&b.pid)));
        let networks = self.networks.iter().map(|(name, data)| {
            let rates = network_rates(self.network_baselines.get(name).copied(), (data.total_received(),data.total_transmitted()), seconds);
            NetworkRow { name: name.clone(), received_per_second: rates.0, sent_per_second: rates.1 }
        }).collect();
        self.network_baselines = self.networks.iter().map(|(name,data)|(name.clone(),(data.total_received(),data.total_transmitted()))).collect();
        let mut tool_pids: HashMap<String,Vec<u32>> = HashMap::new();
        for (pid,tool) in &owners {tool_pids.entry(tool.clone()).or_default().push(*pid);}
        let mut gpu_tools: Vec<_> = tool_pids.into_iter().map(|(tool_id,pids)|ToolGpu {tool_id,reading:gpu_reading(&pids)}).collect();
        gpu_tools.sort_by(|a,b|a.tool_id.cmp(&b.tool_id));
        let mut app_pids: HashMap<String,Vec<u32>> = HashMap::new();
        for process in &processes { app_pids.entry(process.app_id.clone()).or_default().push(process.pid); }
        let mut app_gpu: Vec<_> = app_pids.into_iter().map(|(app_id,pids)|AppGpu {app_id,reading:gpu_reading(&pids)}).collect();
        app_gpu.sort_by(|a,b|a.app_id.cmp(&b.app_id));
        let gpu_ai=gpu_reading(&owners.keys().copied().collect::<Vec<_>>());
        let groups = projects.map(|projects| attribution::groups(&owners, &projects, &gpu_reading))
            .unwrap_or_default();
        let snapshot = Snapshot { sampled_at_ms: SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64,
            cpu_percent: warmed.then(|| self.system.global_cpu_usage().clamp(0.0, 100.0)), memory_used: self.system.used_memory().to_string(), memory_total: self.system.total_memory().to_string(),
            memory_installed:installed_memory().filter(|bytes|*bytes>=self.system.total_memory()).map(|bytes|bytes.to_string()),
            memory_available:self.system.available_memory().to_string(),
            device_groups: devices.then(|| crate::devices::live::sample(&self.system, gpu_reading)),
            processes, networks, cpu_count, gpu_status: gpu_frame.reason.clone(), gpu_ai, gpu_tools, app_gpu,
            #[cfg(target_os="macos")]
            gpu_shared_bytes: self.gpu.shared().map(|bytes| bytes.to_string()),
            app_network_status: if tcp.is_some() && cfg!(target_os="macos") {
                "Adapter rates include all traffic. App rates cover observed TCP connections only."
            } else if tcp.is_some() {
                "Adapter rates include all traffic. App rows show established TCP connections and partial rates where Windows counters are enabled."
            } else { "Adapter traffic only. Per-app TCP measurements are unavailable." }.into() };
        self.process_starts=process_starts;self.last = Some(Instant::now()); self.cached = Some(snapshot.clone());
        (snapshot, groups)
    }
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn application_keys_group_tools_and_keep_unknown_or_separate_executables_apart() {
        use std::path::Path;
        let tools=catalog();
        let a=application_identity("codex.exe",None,Some("codex"),1,100,&tools);
        let b=application_identity("ChatGPT.exe",None,Some("codex"),2,101,&tools);
        assert_eq!(a,b);assert_eq!(a.1,"Codex");
        assert_ne!(application_identity("java",None,None,1,100,&tools).0,application_identity("java",None,None,2,100,&tools).0);
        assert_ne!(application_identity("java",None,None,1,100,&tools).0,application_identity("java",None,None,1,101,&tools).0);
        let base=std::env::temp_dir();let first=base.join("app-a/java.exe");let second=base.join("app-b/java.exe");
        let key=application_identity("java.exe",Some(&first),None,1,100,&tools).0;
        assert_eq!(key,application_identity("java.exe",Some(&first),None,2,100,&tools).0);
        assert_ne!(key,application_identity("java.exe",Some(&second),None,2,100,&tools).0);
        assert!(!key.contains("app-a"));
        assert_eq!(application_identity("relative",Some(Path::new("relative/bin")),None,1,100,&tools).0,"process:1:100");
    }
    #[cfg(windows)]
    #[test] fn known_app_helpers_share_their_installation_but_unrelated_java_does_not() {
        use std::path::Path;
        let tools=catalog();
        let app=application_identity("studio64.exe",Some(Path::new("C:/Program Files/Android/Android Studio/bin/studio64.exe")),None,1,1,&tools);
        let helper=application_identity("java.exe",Some(Path::new("C:/Program Files/Android/Android Studio/jbr/bin/java.exe")),None,2,1,&tools);
        assert_eq!(app,helper);assert_eq!(app.1,"Android Studio");
        let other=application_identity("java.exe",Some(Path::new("C:/Java/bin/java.exe")),None,3,1,&tools);
        assert_ne!(app.0,other.0);
        let unicode=application_identity("studio64.exe",Some(Path::new("C:/Users/İbrahim/Android/Android Studio/bin/studio64.exe")),None,4,1,&tools);
        assert_eq!(unicode.1,"Android Studio");
    }
    #[cfg(windows)]
    #[test] fn installed_ram_kib_conversion_rejects_missing_and_overflow_without_rounding(){
        assert_eq!(installed_kib_to_bytes(134217728),Some(137438953472));
        assert_eq!(installed_kib_to_bytes(0),None);
        assert_eq!(installed_kib_to_bytes(u64::MAX),None);
    }
    #[test] fn reused_new_and_unknown_process_start_times_are_not_gpu_identities() {
        let previous=HashMap::from([(1,100),(2,200),(3,0)]);
        let current=HashMap::from([(1,101),(2,200),(3,0),(4,400)]);
        assert_eq!(stable_process_ids(&current,&previous),HashSet::from([2]));
    }
    #[test] fn network_rates_need_a_baseline_and_do_not_treat_resets_as_traffic() {
        assert_eq!(network_rates(None,(1_000_000,100),Some(2.0)),(None,None));
        assert_eq!(network_rates(Some((100,50)),(10,1),Some(2.0)),(None,None));
        assert_eq!(network_rates(Some((100,50)),(500,250),Some(2.0)),(Some(200.0),Some(100.0)));
        assert_eq!(network_rates(Some((100,50)),(500,250),Some(30.0)),(None,None));
    }
    #[test] fn launching_another_application_never_assigns_its_usage_to_the_ai_parent() {
        use std::path::Path;
        let app=Some(Path::new("/apps/Codex/codex.exe"));
        assert!(same_install_helper("crashpad_handler.exe",Some(Path::new("/apps/Codex/crashpad_handler.exe")),"codex.exe",app));
        assert!(!same_install_helper("chrome.exe",Some(Path::new("/apps/Chrome/chrome.exe")),"codex.exe",app));
        assert!(!same_install_helper("Docker Desktop.exe",Some(Path::new("/apps/Docker/Docker Desktop.exe")),"codex.exe",app));
        assert!(!same_install_helper("node.exe",Some(Path::new("/apps/node/node.exe")),"codex.exe",app));
        assert!(!same_install_helper("node.exe",Some(Path::new("/apps/node/node.exe")),"node.exe",Some(Path::new("/apps/node/node.exe"))));
    }
    #[test]
    fn only_verified_companions_join_the_parent() {
        use std::path::Path;
        let rider=App{id:"r".into(),label:"Rider".into(),category:"development"};
        let parent=Some(Path::new("C:/Apps/Rider/bin/rider64.exe"));
        let helper=Some(Path::new("C:/JetBrains/Rider/r2r/2025.1.2R/build/Rider.BackendHost.exe"));
        assert!(owned_helper("Rider.BackendHost.exe",helper,"rider64.exe",parent,&rider));
        assert!(!owned_helper("Rider.BackendHost.exe",Some(Path::new("D:/repo/Rider.BackendHost.exe")),"rider64.exe",parent,&rider));
        assert!(!owned_helper("node.exe",Some(Path::new("D:/repo/node.exe")),"rider64.exe",parent,&rider));
        let postman=App{id:"p".into(),label:"Postman".into(),category:"other"};
        assert!(owned_helper("crashpad_handler.exe",Some(Path::new("C:/Postman/crashpad_handler.exe")),
            "Postman.exe",Some(Path::new("C:/Postman/Postman.exe")),&postman));
        let tools=catalog();
        assert_eq!(process_tool("Electron","/Applications/Cursor.app/Contents/MacOS/Electron","",&tools).as_deref(),Some("cursor"));
        assert_eq!(process_tool("Cursor Helper", "/Applications/Cursor.app/Contents/Frameworks/Cursor Helper.app/Contents/MacOS/Cursor Helper","",&tools).as_deref(),Some("cursor"));
        assert!(process_tool("git.exe","C:/WindowsApps/OpenAI.Codex_1/resources/git.exe","",&tools).is_none());
        assert!(process_tool("Claude.exe","C:/setup/Claude.exe","",&tools).is_none());
    }

    #[test] fn exact_identity_and_cli_scripts_do_not_match_prompt_text() {
        let tools = catalog();
        assert_eq!(process_tool("codex.exe", "", "", &tools).as_deref(), Some("codex"));
        assert_eq!(process_tool("node.exe", "", "C:/npm/node_modules/@anthropic-ai/claude-code/cli.js", &tools).as_deref(), Some("claude-code"));
        assert!(process_tool("not-codex.exe", "", "", &tools).is_none());
        assert!(process_tool("python", "", "ask claude about codex", &tools).is_none());
        assert!(process_tool("node", "", "prompt mentioning opencode", &tools).is_none());
        assert_eq!(process_tool("Claude.exe", "C:/Program Files/WindowsApps/Claude_1.0/Claude.exe", "", &tools).as_deref(), Some("claude"));
    }
    #[test] fn local_model_workers_need_both_known_binary_and_product_path() {
        let tools=catalog();
        assert_eq!(process_tool("llama-server.exe","C:/Users/test/.lmstudio/extensions/backends/cuda/llama-server.exe","",&tools).as_deref(),Some("lmstudio"));
        assert_eq!(process_tool("ollama_llama_server.exe","C:/Programs/Ollama/lib/ollama_llama_server.exe","",&tools).as_deref(),Some("ollama"));
        assert!(process_tool("llama-server.exe","C:/work/custom/llama-server.exe","",&tools).is_none());
        assert!(process_tool("chrome.exe","C:/Users/test/.lmstudio/chrome.exe","",&tools).is_none());
    }
    #[test] fn real_sampler_warms_up_and_never_exports_commands() {
        let mut sampler = Sampler::default(); let first = sampler.sample(); assert!(first.cpu_percent.is_none());
        assert!(first.networks.iter().all(|n| n.received_per_second.is_none()));
        assert!(!first.processes.is_empty());
        let serialized = serde_json::to_value(&first).unwrap(); assert!(serialized["processes"][0].get("cmd").is_none());
        assert!(first.processes.iter().all(|p|!p.app_id.is_empty()&&!p.app_name.is_empty()));
        assert_eq!(first.app_gpu.len(),first.processes.iter().map(|p|&p.app_id).collect::<HashSet<_>>().len());
        for group in &first.app_gpu {assert_eq!(group.reading.total_processes,first.processes.iter().filter(|p|p.app_id==group.app_id).count());}
        assert_eq!(sampler.sample().sampled_at_ms, first.sampled_at_ms);
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let next = sampler.sample(); assert!(next.cpu_percent.is_some());
        if let Some(installed)=&next.memory_installed {assert!(installed.parse::<u64>().unwrap()>=next.memory_total.parse::<u64>().unwrap());}
        assert!(next.memory_available.parse::<u64>().unwrap()<=next.memory_total.parse::<u64>().unwrap());
        println!("Native RAM bytes: installed={:?}; OS-visible={}; used={}; available={}",next.memory_installed,next.memory_total,next.memory_used,next.memory_available);
        assert!(next.processes.iter().any(|p| p.cpu_percent.is_some()));
        assert!(next.processes.iter().all(|p| p.cpu_percent.is_none_or(|v| (0.0..=100.0).contains(&v))));
        assert!(next.networks.iter().all(|n| n.received_per_second.is_some()));
        assert!(next.processes.iter().all(|p|p.gpu.percent.is_none_or(|value|value.is_finite()&&(0.0..=100.0).contains(&value))));
        println!("Native monitor GPU: measured process readings={}, tool states={:?}",next.processes.iter().filter(|p|p.gpu.percent.is_some()).count(),next.gpu_tools.iter().map(|tool|(&tool.tool_id,tool.reading.status,tool.reading.percent)).collect::<Vec<_>>());
    }
}
