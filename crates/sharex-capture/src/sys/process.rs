//! Running a desktop's command-line tool and reading what it prints, for the wallpaper lookups on Linux and macOS
//! (`TryReadCommandOutput`, `TryRunProcess`).

use std::ffi::OsStr;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// What a command did.
pub(crate) struct Ran {
    /// It exited with status 0.
    pub(crate) success: bool,
    /// Its standard output, trimmed.
    pub(crate) stdout: String,
}

/// Runs `program` with `args` (no shell), waiting up to `timeout` for it to exit and close its output. `None` when it
/// cannot be started or does not finish in time; a command still running then is killed.
pub(crate) fn run<S: AsRef<OsStr>>(
    program: impl AsRef<OsStr>,
    args: &[S],
    timeout: Duration,
) -> Option<Ran> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let (send, receive) = mpsc::channel();
    // Read on a thread so a command that prints a lot does not block on a full pipe while it is waited for.
    let reader = std::thread::Builder::new()
        .name("command-output".into())
        .spawn(move || {
            let mut out = Vec::new();
            let _ = stdout.read_to_end(&mut out);
            let _ = send.send(out);
        });
    if reader.is_err() {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    // A process the command left behind may still hold the output open; do not wait for it past the deadline.
    let out = receive
        .recv_timeout(
            deadline
                .saturating_duration_since(Instant::now())
                .max(Duration::from_millis(100)),
        )
        .ok()?;
    Some(Ran {
        success: status.success(),
        stdout: String::from_utf8_lossy(&out).trim().to_string(),
    })
}
