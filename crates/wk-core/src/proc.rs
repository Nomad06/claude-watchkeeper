//! Bounded child processes: a timeout, a capped capture, no stray grandchildren.
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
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

/// One child process to run: program (found through `PATH` when bare), arguments,
/// optional stdin bytes, working folder and extra environment.
pub struct Spec<'a> {
    pub program: &'a str,
    pub args: &'a [&'a str],
    pub stdin: Option<&'a [u8]>,
    pub cwd: Option<&'a Path>,
    pub env: &'a [(&'a str, &'a str)],
    /// Send stdout to null and return `Ok(vec![])` at exit 0 without waiting
    /// for a pipe to close (used by `open` and forking clipboard tools).
    pub quiet: bool,
}

/// How senders start processes. Tests pass a recording one.
pub type Runner<'a> = &'a dyn Fn(&Spec, Duration) -> Result<Vec<u8>, RunError>;

/// The runner that starts real processes. Unit tests must inject their own:
/// here it panics, so no test can reach a real notification, Keychain or network call.
pub fn real_runner() -> fn(&Spec, Duration) -> Result<Vec<u8>, RunError> {
    #[cfg(test)]
    panic!("tests must inject a Runner");
    #[cfg(not(test))]
    run_spec
}

/// Runs `program` with stdin and stderr on null and returns its stdout (at most
/// 4 MiB). Only exit 0 is `Ok`. The child leads its own process group; on
/// timeout the whole group is killed.
pub fn run(program: &str, args: &[&str], timeout: Duration) -> Result<Vec<u8>, RunError> {
    run_spec(
        &Spec {
            program,
            args,
            stdin: None,
            cwd: None,
            env: &[],
            quiet: false,
        },
        timeout,
    )
}

/// `run` with stdin bytes, a working folder and extra environment. The stdin
/// bytes are written on a helper thread, then the pipe is closed.
pub fn run_spec(s: &Spec, timeout: Duration) -> Result<Vec<u8>, RunError> {
    let mut cmd = Command::new(s.program);
    cmd.args(s.args)
        .stdin(if s.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(if s.quiet {
            Stdio::null()
        } else {
            Stdio::piped()
        })
        .stderr(Stdio::null())
        .process_group(0);
    if let Some(d) = s.cwd {
        cmd.current_dir(d);
    }
    for (k, v) in s.env {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => RunError::NotFound,
        _ => RunError::Failed,
    })?;
    if let (Some(bytes), Some(mut pipe)) = (s.stdin, child.stdin.take()) {
        let bytes = bytes.to_vec();
        // Dropping the pipe closes it; a child that never reads is killed on timeout.
        std::thread::spawn(move || {
            let _ = pipe.write_all(&bytes);
        });
    }
    let rx = if s.quiet {
        None
    } else {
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
        Some(rx)
    };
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
    match rx {
        None => Ok(Vec::new()),
        Some(rx) => {
            let left = deadline.saturating_duration_since(Instant::now());
            rx.recv_timeout(left.max(GRACE))
                .map_err(|_| RunError::TimedOut)
        }
    }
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

    #[test]
    #[should_panic(expected = "tests must inject a Runner")]
    fn real_runner_refused_in_unit_tests() {
        let run = real_runner();
        let cx = crate::notify::SendCtx {
            run: &run,
            root: Path::new("/nonexistent"),
            mac: true,
            keychain: false,
        };
        crate::notify::desktop(&cx, "t", "b");
    }

    #[test]
    fn run_spec_feeds_stdin_env_cwd() {
        let dir = crate::testutil::tempdir();
        let canon = std::fs::canonicalize(dir.path()).unwrap();
        let out = run_spec(
            &Spec {
                program: "/bin/sh",
                args: &["-c", "cat; printf %s \"$X\"; pwd -P"],
                stdin: Some(b"a"),
                cwd: Some(dir.path()),
                env: &[("X", "b")],
                quiet: false,
            },
            T,
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            format!("ab{}\n", canon.display())
        );
    }

    #[test]
    fn quiet_spec_does_not_wait_for_a_server() {
        let t = Instant::now();
        let r = run_spec(
            &Spec {
                program: "/bin/sh",
                args: &["-c", "(sleep 3) & exit 0"],
                stdin: None,
                cwd: None,
                env: &[],
                quiet: true,
            },
            Duration::from_secs(2),
        );
        assert_eq!(r, Ok(vec![]));
        assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());
    }
}
