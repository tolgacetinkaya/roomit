//! Read only the documented limit windows from the installed Codex CLI.
//! Never forward protocol lines, account data, stderr or CLI errors to the UI.
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
    sync::{atomic::{AtomicBool, Ordering}, mpsc},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Serialize, Debug)]
#[serde(rename_all="camelCase")]
struct Window {
    used_percent: Option<f64>,
    window_duration_mins: Option<u64>,
    resets_at: Option<u64>,
}

#[derive(Serialize, Debug)]
struct Bucket {
    id: String,
    primary: Option<Window>,
    secondary: Option<Window>,
}

#[derive(Serialize, Debug)]
#[serde(rename_all="camelCase")]
pub(crate) struct Limits {
    sampled_at_ms: u64,
    buckets: Vec<Bucket>,
}

fn window(raw: &Value) -> Option<Window> {
    let obj = raw.as_object()?;
    Some(Window {
        used_percent: obj.get("usedPercent").and_then(Value::as_f64).filter(|n| (0.0..=100.0).contains(n)),
        window_duration_mins: obj.get("windowDurationMins").and_then(Value::as_u64).filter(|n| (1..=5256000).contains(n)),
        resets_at: obj.get("resetsAt").and_then(Value::as_u64).filter(|n| (1..=253402300799).contains(n)),
    })
}

fn bucket(id: &str, raw: &Value) -> Option<Bucket> {
    let primary = window(&raw["primary"]);
    let secondary = window(&raw["secondary"]);
    if primary.is_none() && secondary.is_none() { return None; }
    let id = match id {
        "codex" | "codex_other" | "codex_spark" | "code_review" => id,
        _ => "other",
    };
    Some(Bucket { id: id.into(), primary, secondary })
}

fn extract(result: &Value) -> Result<Limits, &'static str> {
    let mut buckets = Vec::new();
    if let Some(map) = result["rateLimitsByLimitId"].as_object() {
        for (id, raw) in map {
            if let Some(b) = bucket(id,raw) { buckets.push(b); }
        }
    }
    // rateLimits is a compatibility view of one of the same buckets.
    if buckets.is_empty() {
        let raw = &result["rateLimits"];
        if let Some(b) = bucket(raw["limitId"].as_str().unwrap_or("codex"),raw) { buckets.push(b); }
    }
    if buckets.is_empty() { return Err("no_windows"); }
    let sampled_at_ms = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_|"clock")?.as_millis() as u64;
    Ok(Limits { sampled_at_ms, buckets })
}

fn executable() -> Option<PathBuf> {
    let mut choices = Vec::new();
    #[cfg(windows)]
    if let Some(base) = dirs::config_dir() {
        let arch = if cfg!(target_arch="aarch64") { ("arm64","aarch64") } else { ("x64","x86_64") };
        let package = base.join("npm/node_modules/@openai/codex");
        for root in [package.join(format!("node_modules/@openai/codex-win32-{}", arch.0)), package] {
            let dir = root.join(format!("vendor/{}-pc-windows-msvc",arch.1));
            choices.push(dir.join("bin/codex.exe"));
            choices.push(dir.join("codex/codex.exe"));
        }
    }
    if let Some(home) = crate::computer::user_home() {
        choices.push(home.join(".local/bin").join(if cfg!(windows) {"codex.exe"} else {"codex"}));
    }
    #[cfg(not(windows))]
    choices.extend(["/opt/homebrew/bin/codex","/usr/local/bin/codex","/Applications/Codex.app/Contents/Resources/codex"].map(PathBuf::from));
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths).filter(|p|p.is_absolute()) {
            choices.push(dir.join(if cfg!(windows) {"codex.exe"} else {"codex"}));
        }
    }
    choices.into_iter().find(|p|p.is_absolute() && p.is_file())
}

fn exchange(input: &mut impl Write, mut output: impl BufRead) -> Result<Limits, &'static str> {
    let hello = json!({"method":"initialize","id":1,"params":{"clientInfo":{"name":"roomit","title":"Roomit","version":env!("CARGO_PKG_VERSION")}}});
    writeln!(input,"{hello}").and_then(|_|input.flush()).map_err(|_|"protocol")?;
    let mut expected=1;
    let mut line=Vec::new();
    for _ in 0..128 {
        line.clear();
        if output.by_ref().take(1024*1024).read_until(b'\n', &mut line).map_err(|_|"protocol")?==0
            || !line.ends_with(b"\n") {return Err("protocol");}
        let reply:Value=serde_json::from_slice(&line).map_err(|_|"protocol")?;
        if reply["id"].as_i64()!=Some(expected) || reply.get("method").is_some() {continue;}
        if !reply["error"].is_null() || !reply["result"].is_object() {return Err("unavailable");}
        if expected==2 {return extract(&reply["result"]);}
        let ready = json!({"method":"initialized"});
        let read = json!({"method":"account/rateLimits/read","id":2});
        writeln!(input,"{ready}\n{read}").and_then(|_|input.flush()).map_err(|_|"protocol")?;
        expected=2;
    }
    Err("protocol")
}

fn read_once() -> Result<Limits, &'static str> {
    let mut command=Command::new(executable().ok_or("missing_cli")?);
    #[cfg(windows)] {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child=command.args(["app-server","--listen","stdio://"])
        .current_dir(crate::computer::user_home().ok_or("unavailable")?)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().map_err(|_|"launch")?;
    let mut input=child.stdin.take().ok_or("launch")?;
    let output=child.stdout.take().ok_or("launch")?;
    let (tx,rx)=mpsc::sync_channel(1);
    std::thread::spawn(move || { let _=tx.send(exchange(&mut input, BufReader::new(output))); });
    let result=rx.recv_timeout(Duration::from_secs(18)).unwrap_or(Err("timeout"));
    // Only reap this short-lived child, never the user's CLI or desktop app.
    let _=child.kill();
    let _=child.wait();
    result
}

#[tauri::command]
pub(crate) async fn codex_limits() -> Result<Limits, &'static str> {
    static BUSY: AtomicBool=AtomicBool::new(false);
    tauri::async_runtime::spawn_blocking(|| {
        if BUSY.swap(true,Ordering::AcqRel) {return Err("busy");}
        let result=read_once();
        BUSY.store(false,Ordering::Release);
        result
    }).await.map_err(|_|"unavailable")?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn read_only_and_allowlisted() {
        let data=concat!(
            "{\"id\":1,\"result\":{}}\n",
            "{\"method\":\"account/updated\",\"params\":{}}\n",
            "{\"id\":2,\"result\":{\"rateLimits\":{\"primary\":{\"usedPercent\":4}},",
            "\"rateLimitsByLimitId\":{\"codex\":{\"secondary\":{\"usedPercent\":62,\"windowDurationMins\":10080,\"resetsAt\":1800000000},\"private\":\"ignored\"},",
            "\"extra\":{\"primary\":{\"usedPercent\":103,\"resetsAt\":1800000000000}}}}}\n"
        );
        let mut commands=Vec::new();
        let limits=exchange(&mut commands,data.as_bytes()).unwrap();
        assert_eq!(limits.buckets.len(),2);
        let first=&limits.buckets[0];
        assert!(first.primary.is_none());
        assert_eq!(first.secondary.as_ref().unwrap().used_percent,Some(62.0));
        let invalid=limits.buckets[1].primary.as_ref().unwrap();
        assert!(invalid.used_percent.is_none() && invalid.resets_at.is_none());
        let methods:Vec<_>=String::from_utf8(commands).unwrap().lines().map(|s|
            serde_json::from_str::<Value>(s).unwrap()["method"].clone()).collect();
        assert_eq!(methods,vec!["initialize","initialized","account/rateLimits/read"]);
        assert!(!serde_json::to_string(&limits).unwrap().contains("ignored"));
    }

    #[test]
    fn legacy_and_error_cases() {
        let limits=extract(&json!({"rateLimits":{"primary":{"usedPercent":0}}})).unwrap();
        assert_eq!(limits.buckets[0].primary.as_ref().unwrap().used_percent,Some(0.0));
        assert!(extract(&json!({"rateLimits":null})).is_err());
        assert_eq!(exchange(&mut Vec::new(),b"{\"id\":1,\"error\":{\"message\":\"private\"}}\n".as_slice()).unwrap_err(),"unavailable");
    }

    #[test]
    #[ignore = "Explicit local read of Codex limit windows only"]
    fn live_limit_windows() {
        let limits=read_once().unwrap();
        for b in limits.buckets {
            for w in [b.primary,b.secondary].into_iter().flatten() {
                println!("{} duration={:?} used={:?} reset={:?} sample={}",b.id,w.window_duration_mins,w.used_percent,w.resets_at,limits.sampled_at_ms);
            }
        }
    }
}
