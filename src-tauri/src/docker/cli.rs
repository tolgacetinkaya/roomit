//! Only local Docker sockets and fixed read-only commands. Never invoke a shell.
use super::Result;
use std::{io::Read, path::PathBuf, process::{Command,Stdio}, thread, time::{Duration,Instant}};

pub(super) struct Engine {
    program: PathBuf,
    host: String,
}

fn program() -> Result<PathBuf> {
    #[cfg(windows)]
    let paths = ["ProgramW6432","ProgramFiles","LOCALAPPDATA"].into_iter()
        .filter_map(std::env::var_os)
        .map(|base|PathBuf::from(base).join("Docker/Docker/resources/bin/docker.exe"));
    #[cfg(not(windows))]
    let paths = ["/Applications/Docker.app/Contents/Resources/bin/docker","/usr/local/bin/docker",
        "/opt/homebrew/bin/docker","/usr/bin/docker"].into_iter().map(PathBuf::from);
    paths.into_iter().find(|p|p.is_absolute() && p.is_file()).ok_or("missing")
}

fn local(host:&str) -> bool {
    #[cfg(windows)]
    { matches!(host, "npipe:////./pipe/docker_engine" | "npipe:////./pipe/dockerDesktopLinuxEngine"
        | "npipe:////./pipe/dockerDesktopWindowsEngine") }
    #[cfg(not(windows))]
    { host.strip_prefix("unix://").is_some_and(|value| value.starts_with('/') &&
        !value.starts_with("//") && value.ends_with("/docker.sock")) }
}

fn run(cmd:&mut Command, seconds:u64, limit:u64) -> Result<String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child=cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().map_err(|_|"missing")?;
    let stdout=child.stdout.take().ok_or("offline")?;
    let reader=thread::spawn(move || {
        let mut bytes=Vec::new();
        stdout.take(limit+1).read_to_end(&mut bytes).map(|_|bytes)
    });
    let deadline=Instant::now()+Duration::from_secs(seconds);
    let status=loop {
        match child.try_wait() {
            Ok(Some(status))=>break status,
            Ok(None) if Instant::now()<deadline=>thread::sleep(Duration::from_millis(50)),
            _=>{
                let _=child.kill();
                let _=child.wait();
                return Err("timeout")
            }
        }
    };
    let bytes=reader.join().map_err(|_|"invalid")?.map_err(|_|"invalid")?;
    if bytes.len() as u64>limit {return Err("large")}
    if !status.success() {return Err("offline")}
    String::from_utf8(bytes).map_err(|_|"invalid")
}

impl Engine {
    pub(super) fn connect() -> Result<Self> {
        let program=program()?;
        // An explicit Docker context takes precedence over DOCKER_HOST.
        let explicit=std::env::var_os("DOCKER_CONTEXT").is_some_and(|v|!v.is_empty());
        let host=if let Some(host)=std::env::var("DOCKER_HOST").ok().filter(|s|!s.is_empty() && !explicit) {
            host
        } else {
            run(Command::new(&program).args(["context","inspect","--format","{{.Endpoints.docker.Host}}"]),
                5,4096)?.trim().to_string()
        };
        if !local(&host) {return Err("context")}
        Ok(Self{program,host})
    }

    pub(super) fn source(&self)->String {
        use std::hash::{Hash,Hasher};
        let mut key=std::collections::hash_map::DefaultHasher::new();
        self.host.hash(&mut key);
        format!("{:016x}",key.finish())
    }

    pub(super) fn read(&self, args:&[&str], seconds:u64, limit:u64)->Result<String> {
        let mut command=Command::new(&self.program);
        command.env_remove("DOCKER_CONTEXT").env_remove("DOCKER_HOST")
            .env_remove("DOCKER_TLS_VERIFY").env_remove("DOCKER_TLS")
            .args(["--host",&self.host]).args(args);
        run(&mut command,seconds,limit)
    }
}

#[test]
fn rejects_remote_contexts() {
    assert!(!local("tcp://127.0.0.1:2375"));
    assert!(!local("ssh://example"));
    assert!(!local("npipe:////server/pipe/docker_engine"));
    #[cfg(windows)]
    assert!(local("npipe:////./pipe/dockerDesktopLinuxEngine"));
    #[cfg(not(windows))]
    assert!(local("unix:///Users/example/.docker/run/docker.sock"));
}
