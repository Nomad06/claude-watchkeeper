//! Bounded child processes: a timeout, a capped capture, no stray grandchildren.
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const GRACE: Duration = Duration::from_millis(50);
const MAX_OUT: u64 = 4 << 20;

#[derive(Debug, PartialEq, Eq)]
pub enum RunError {
    NotFound,
    Failed,
    TimedOut,
}

/// Runs `program` with stdin and stderr on null and returns its stdout (at most
/// 4 MiB). Only exit 0 is `Ok`. The child leads its own process group; on
/// timeout the whole group is killed.
pub fn run(program: &str, args: &[&str], timeout: Duration) -> Result<Vec<u8>, RunError> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => RunError::NotFound,
            _ => RunError::Failed,
        })?;
    let out = child.stdout.take().ok_or(RunError::Failed)?;
    let (tx, rx) = mpsc::channel();
    // Never joined: a process outside the group may hold the pipe open.
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut out = out;
        let _ = (&mut out).take(MAX_OUT).read_to_end(&mut buf);
        let _ = tx.send(buf);
        // Keep draining so a chatty child is never stuck on a full pipe.
        let _ = std::io::copy(&mut out, &mut std::io::sink());
    });
    let pid = child.id() as libc::pid_t;
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if Instant::now() >= deadline => break None,
            Ok(None) => std::thread::sleep(Duration::from_millis(2)),
            Err(_) => break None,
        }
    };
    let Some(status) = status else {
        // The child is not reaped yet, so its pid and group are still ours.
        // SAFETY: signalling the child's own process group.
        unsafe { libc::kill(-pid, libc::SIGKILL) };
        let _ = child.kill();
        let _ = child.wait();
        return Err(RunError::TimedOut);
    };
    if !status.success() {
        return Err(RunError::Failed);
    }
    let left = deadline.saturating_duration_since(Instant::now());
    rx.recv_timeout(left.max(GRACE))
        .map_err(|_| RunError::TimedOut)
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: Duration = Duration::from_secs(5);

    #[test]
    fn times_out_with_grandchild() {
        let t = Instant::now();
        let r = run(
            "/bin/sh",
            &["-c", "sleep 5; true"],
            Duration::from_millis(200),
        );
        assert_eq!(r, Err(RunError::TimedOut));
        assert!(t.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn not_found() {
        assert_eq!(run("/no/such/prog", &[], T), Err(RunError::NotFound));
    }

    #[test]
    fn failed() {
        assert_eq!(run("/bin/sh", &["-c", "exit 3"], T), Err(RunError::Failed));
    }

    #[test]
    fn big_output_does_not_stall() {
        // Own 30 s bound: slow CI runners can exceed T; a real deadlock still times out.
        let out = run(
            "/bin/sh",
            &["-c", "yes | head -c 300000"],
            Duration::from_secs(30),
        )
        .unwrap();
        assert_eq!(out.len(), 300000);
    }

    #[test]
    fn detached_grandchild_holding_stdout_does_not_hang() {
        let t = Instant::now();
        let script = "perl -e 'use POSIX; POSIX::setsid(); exec @ARGV' sleep 5 & sleep 0.3; exit 0";
        let r = run("/bin/sh", &["-c", script], Duration::from_millis(800));
        assert!(
            t.elapsed() < Duration::from_millis(1600),
            "{:?}",
            t.elapsed()
        );
        assert!(matches!(r, Ok(_) | Err(RunError::TimedOut)), "{r:?}");
    }
}
