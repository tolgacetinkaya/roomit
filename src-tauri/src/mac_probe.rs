//! Bounded, non-interactive macOS system probes. No shell, client input or disk output.
use std::{io::Read, process::{Command, Stdio}, thread, time::{Duration, Instant}};

pub(crate) fn output(program: &str, args: &[&str]) -> Option<Vec<u8>> {
    const MAX: u64 = 8 * 1024 * 1024;
    if !matches!(program, "/usr/sbin/ioreg" | "/usr/bin/nettop") { return None; }
    let mut child = Command::new(program).args(args)
        .env("LC_ALL", "C").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().ok()?;
    let pipe = child.stdout.take()?;
    let reader = thread::spawn(move || {
        let mut bytes = vec![];
        pipe.take(MAX+1).read_to_end(&mut bytes).ok()?;
        (bytes.len() as u64 <= MAX).then_some(bytes)
    });
    let timeout = if program == "/usr/bin/nettop" { 1600 } else { 850 };
    let deadline = Instant::now() + Duration::from_millis(timeout);
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return reader.join().ok().flatten(),
            Ok(Some(_)) => return None,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
            _ => {
                // Only the short-lived child started above can be stopped here.
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}
