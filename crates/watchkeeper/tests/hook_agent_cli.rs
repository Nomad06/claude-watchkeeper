//! The hook hands each change to the agent (`changed` on `agent.sock`; it
//! waits 35 ms, inside a 50 ms bound) and falls back to `dispatch.sh` when the
//! agent is missing, dead or hung. Every agent runs through `AgentProc`; every hook, `dispatch.sh` and
//! `agent --once` run goes through `Fakes::cmd` or `Fakes::env()` after
//! `Fakes::check()` (the fail-closed guard, ruling R2-1). Layout: `{tmp}/data`
//! is the data folder; `sync.log`, `sent.log` and `calls/` sit beside it.
mod common;

use common::{short_tempdir, AgentProc, Fakes};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use wk_core::client;

/// `hook_cmd::POKE_WAIT`: how long the hook waits for the agent's answer.
const POKE_WAIT: Duration = Duration::from_millis(35);

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The hook stamps with the wall clock, so the agent's clock follows it.
fn wall() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn sync_log(f: &Fakes) -> PathBuf {
    f.data().parent().unwrap().join("sync.log")
}

fn sync_text(f: &Fakes) -> String {
    std::fs::read_to_string(sync_log(f)).unwrap_or_default()
}

fn sent_text(f: &Fakes) -> String {
    std::fs::read_to_string(f.sent_log()).unwrap_or_default()
}

/// The two timers `dispatch.sh schedule` sets for a `Stop` that needs you.
fn timers(sid: &str, stamp: i64) -> String {
    format!(
        "timer {sid} {stamp} notify 1 {}\ntimer {sid} {stamp} logbook 0 {}\n",
        stamp + 600,
        stamp + 3600
    )
}

fn wait_until(limit: Duration, mut ok: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + limit;
    loop {
        if ok() {
            return true;
        }
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A `Stop` whose status footer says the session needs you.
fn needs_you(sid: &str) -> Value {
    json!({"session_id": sid, "cwd": format!("/work/{sid}"), "transcript_path": "/dev/null",
        "hook_event_name": "Stop", "stop_hook_active": false,
        "last_assistant_message": "Which one?\n⟦mission: fix flaky test⟧ ⟦state: needs-you⟧ ⟦next: choose A or B⟧"})
}

/// `watchkeeper hook EVENT` with `input` on stdin: the `Fakes` env plus
/// `WATCHKEEPER_SCRIPTS`, `WATCHKEEPER_SYNC` and `CLAUDE_CODE_ENTRYPOINT`.
/// Asserts exit 0; returns how long the hook ran.
fn hook_as(f: &Fakes, event: &str, input: &Value, entry: &str) -> Duration {
    let mut c = f.cmd(&["hook", event]);
    c.env("WATCHKEEPER_SCRIPTS", repo().join("scripts"))
        .env("WATCHKEEPER_SYNC", sync_log(f))
        .env("CLAUDE_CODE_ENTRYPOINT", entry)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let t = Instant::now();
    let mut child = c.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.to_string().as_bytes())
        .unwrap();
    let st = child.wait().unwrap();
    let took = t.elapsed();
    assert_eq!(st.code(), Some(0), "hook {event}");
    took
}

fn hook(f: &Fakes, event: &str, input: &Value) -> Duration {
    hook_as(f, event, input, "cli")
}

/// One `watchkeeper --version` before a timed run: a process's first start
/// of a newly built binary can wait on the system's own checks (hundreds of
/// ms on macOS), which is not the hook's time.
fn warm(f: &Fakes) {
    let st = f
        .cmd(&["--version"])
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert_eq!(st.code(), Some(0));
}

/// `bash scripts/dispatch.sh ARGS` at `now`, with `WATCHKEEPER_SYNC` so it
/// starts no timer: its exit code.
fn dispatch(f: &Fakes, now: i64, args: &[&str]) -> Option<i32> {
    f.check();
    Command::new("/bin/bash")
        .arg(repo().join("scripts/dispatch.sh"))
        .args(args)
        .env_clear()
        .envs(f.env())
        .env("TZ", "UTC")
        .env("WATCHKEEPER_SYNC", sync_log(f))
        .env("WATCHKEEPER_NOW", now.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .code()
}

/// One agent tick (`agent --once`) at `now`.
fn tick_once(f: &Fakes, now: i64) {
    let st = f
        .cmd(&["agent", "--once"])
        .env("WATCHKEEPER_NOW", now.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert_eq!(st.code(), Some(0));
}

/// The session file's `updated_at`.
fn stamp(f: &Fakes, sid: &str) -> i64 {
    let p = f.data().join(format!("sessions/{sid}.json"));
    let v: Value = serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap();
    v["updated_at"].as_i64().unwrap()
}

/// The files under `state/pings/` (the claim ledger).
fn ledger(f: &Fakes) -> Vec<String> {
    match std::fs::read_dir(f.data().join("state/pings")) {
        Ok(rd) => rd
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect(),
        Err(_) => Vec::new(),
    }
}

/// Waits until the agent has settled the level-1 claim (`… sent:…`), so a
/// kill can't land between the send and the settle.
fn settled(a: &AgentProc, sid: &str, stamp: i64) -> bool {
    let p = a.data().join(format!("state/pings/{sid}@{stamp}@n1"));
    wait_until(Duration::from_secs(2), || {
        std::fs::read_to_string(&p).is_ok_and(|t| t.contains(" sent:"))
    })
}

/// The agent's `snapshot` lists the level-1 ping of `sid` at `stamp + 600`.
fn scheduled(a: &AgentProc, sid: &str, stamp: i64) -> bool {
    let snap = a.request(&json!({"op": "snapshot", "id": 2}));
    snap["signals"]["scheduled"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| {
            r["kind"] == "ping" && r["sid"] == sid && r["level"] == 1 && r["at"] == stamp + 600
        })
}

/// The agent logged `ping_scheduled` for `sid` (read from the events files,
/// without a request on the socket).
fn announced(f: &Fakes, sid: &str) -> bool {
    let Ok(rd) = std::fs::read_dir(f.data().join("events")) else {
        return false;
    };
    rd.flatten().any(|e| {
        std::fs::read_to_string(e.path()).is_ok_and(|t| {
            t.lines().any(|l| {
                serde_json::from_str::<Value>(l)
                    .is_ok_and(|v| v["kind"] == "ping_scheduled" && v["sid"] == sid)
            })
        })
    })
}

/// A request through the agent's loop, then a moment for its sender: any
/// send that a tick started has happened.
fn settle_sends(a: &AgentProc) {
    a.request(&json!({"op": "snapshot", "id": 9}));
    std::thread::sleep(Duration::from_millis(500));
}

/// SIGSTOP, and waits until the agent is stopped.
fn stop(pid: u32) {
    let pid = pid as libc::pid_t;
    let mut status: libc::c_int = 0;
    // SAFETY: signals and waits on our own child.
    unsafe {
        assert_eq!(libc::kill(pid, libc::SIGSTOP), 0);
        assert_eq!(libc::waitpid(pid, &mut status, libc::WUNTRACED), pid);
    }
    assert!(libc::WIFSTOPPED(status), "agent not stopped: {status}");
}

fn cont(pid: u32) {
    // SAFETY: signals our own child.
    assert_eq!(unsafe { libc::kill(pid as libc::pid_t, libc::SIGCONT) }, 0);
}

/// A listener at `agent.sock` that accepts nothing on its own and never answers.
fn listener(f: &Fakes) -> UnixListener {
    let p = client::sock_path(&f.data());
    assert!(p.as_os_str().len() <= client::SOCK_MAX);
    let l = UnixListener::bind(&p).unwrap();
    l.set_nonblocking(true).unwrap();
    l
}

/// The first line of every connection waiting on `l`, accepted within `limit`.
fn accepted(l: &UnixListener, limit: Duration) -> Vec<Value> {
    let end = Instant::now() + limit;
    let mut lines = Vec::new();
    loop {
        match l.accept() {
            Ok((s, _)) => {
                s.set_nonblocking(false).unwrap();
                // macOS refuses (EINVAL) once the hook has closed its end;
                // the read then gets the line and EOF.
                let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
                let mut line = String::new();
                BufReader::new(&s).read_line(&mut line).unwrap();
                lines.push(serde_json::from_str(&line).unwrap());
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() >= end {
                    return lines;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => panic!("accept: {e}"),
        }
    }
}

// ---- Fail before the change: today's hook never connects.

#[test]
fn agent_answers_no_dispatch() {
    let a = AgentProc::start(Some(wall()));
    hook(a.fakes(), "Stop", &needs_you("s-1"));
    let s = stamp(a.fakes(), "s-1");
    assert_eq!(sync_text(a.fakes()), "", "dispatch.sh ran");
    assert!(wait_until(Duration::from_secs(2), || scheduled(
        &a, "s-1", s
    )));
}

#[test]
fn hung_agent_falls_back() {
    // The same fallback with no agent at all, timed just before: a hung agent
    // may cost the hook its POKE_WAIT and little more. A bound relative to
    // this run holds on a loaded CI machine (a fixed 300 ms failed there at
    // 303 and 308 ms) and still fails a hook that waits on the agent.
    let t = short_tempdir();
    let bare = Fakes::new(t.path());
    warm(&bare);
    let base = hook(&bare, "Stop", &needs_you("s-0"));

    let a = AgentProc::start(Some(wall()));
    warm(a.fakes());
    stop(a.pid());
    let took = hook(a.fakes(), "Stop", &needs_you("s-1"));
    let s = stamp(a.fakes(), "s-1");
    assert!(
        took >= POKE_WAIT && took <= base + Duration::from_millis(250),
        "{took:?} (no agent: {base:?})"
    );
    assert_eq!(sync_text(a.fakes()), timers("s-1", s));

    cont(a.pid());
    // The hook's `changed` waited in the listen backlog; nothing else is sent.
    assert!(wait_until(Duration::from_secs(2), || announced(
        a.fakes(),
        "s-1"
    )));
    assert!(scheduled(&a, "s-1", s));

    let at = s + 600;
    let st = s.to_string();
    assert_eq!(
        dispatch(a.fakes(), at, &["check", "s-1", &st, "notify", "1"]),
        Some(0)
    );
    tick_once(a.fakes(), at);
    assert_eq!(a.fakes().sends(), 1, "{}", sent_text(a.fakes()));
}

#[test]
fn kill_falls_back_without_losing_a_ping() {
    let mut a = AgentProc::start(Some(wall()));
    hook(a.fakes(), "Stop", &needs_you("s-a"));
    assert_eq!(
        sync_text(a.fakes()),
        "",
        "dispatch.sh ran with the agent up"
    );

    a.kill9();
    hook(a.fakes(), "Stop", &needs_you("s-b"));
    let (sa, sb) = (stamp(a.fakes(), "s-a"), stamp(a.fakes(), "s-b"));
    assert_eq!(sync_text(a.fakes()), timers("s-b", sb));

    let at = sa.max(sb) + 600;
    a.restart(Some(at));
    // Both pings fall due in the restart's first tick: on a Mac that is one
    // "several at once" banner listing both (RF-17); on Linux, one each.
    let want = if cfg!(target_os = "macos") { 1 } else { 2 };
    assert!(wait_until(Duration::from_secs(2), || a.fakes().sends() == want));
    let sent = sent_text(a.fakes());
    if cfg!(target_os = "macos") {
        assert!(sent.contains("2 sessions need you"), "{sent}");
    }
    let lines: Vec<&str> = sent.lines().collect();
    assert_eq!(
        lines.iter().filter(|l| l.contains("s-a")).count(),
        1,
        "{sent}"
    );
    assert_eq!(
        lines.iter().filter(|l| l.contains("s-b")).count(),
        1,
        "{sent}"
    );

    let st = sb.to_string();
    assert_eq!(
        dispatch(a.fakes(), at, &["check", "s-b", &st, "notify", "1"]),
        Some(0)
    );
    assert_eq!(a.fakes().sends(), want, "{}", sent_text(a.fakes()));
}

#[test]
fn post_tool_use_never_connects() {
    let t = short_tempdir();
    let f = Fakes::new(t.path());
    let l = listener(&f);
    hook(
        &f,
        "UserPromptSubmit",
        &json!({"session_id": "s-1", "cwd": "/work/s-1", "prompt": "go"}),
    );
    hook(
        &f,
        "PostToolUse",
        &json!({"session_id": "s-1", "cwd": "/work/s-1", "tool_name": "Read"}),
    );
    assert_eq!(
        accepted(&l, Duration::from_millis(200)),
        Vec::<Value>::new()
    );

    // Positive control: a cli `Stop` that changes the file connects once.
    hook(&f, "Stop", &needs_you("s-1"));
    assert_eq!(
        accepted(&l, Duration::from_millis(200)),
        vec![json!({"op": "changed", "id": 1, "sid": "s-1", "event": "Stop"})]
    );
}

#[test]
fn sdk_never_pokes() {
    let t = short_tempdir();
    let f = Fakes::new(t.path());
    let l = listener(&f);
    hook_as(&f, "Stop", &needs_you("s-1"), "sdk-cli");
    assert_eq!(
        accepted(&l, Duration::from_millis(200)),
        Vec::<Value>::new()
    );

    // Positive control: the same `Stop` from the cli connects once.
    hook_as(&f, "Stop", &needs_you("s-1"), "cli");
    let got = accepted(&l, Duration::from_millis(200));
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0]["op"], "changed");
}

// ---- Regression guards: expected to pass before and after the change.

#[test]
fn no_agent_dispatch_as_before() {
    let t = short_tempdir();
    let f = Fakes::new(t.path());
    hook(&f, "Stop", &needs_you("s-1"));
    assert_eq!(sync_text(&f), timers("s-1", stamp(&f, "s-1")));
}

#[test]
fn stale_socket_dispatch() {
    let t = short_tempdir();
    let f = Fakes::new(t.path());
    drop(listener(&f));
    assert!(client::sock_path(&f.data()).exists(), "a dead socket file");
    warm(&f);
    let took = hook(&f, "Stop", &needs_you("s-1"));
    assert_eq!(sync_text(&f), timers("s-1", stamp(&f, "s-1")));
    assert!(took < Duration::from_millis(200), "{took:?}");
}

#[test]
fn repeat_notification_no_dispatch() {
    let t = short_tempdir();
    let f = Fakes::new(t.path());
    hook(&f, "Stop", &needs_you("h-1"));
    assert_eq!(sync_text(&f).lines().count(), 2);
    std::fs::remove_file(sync_log(&f)).unwrap();
    let idle = json!({"session_id": "h-1", "cwd": "/work/h-1", "transcript_path": "/dev/null",
        "hook_event_name": "Notification", "message": "Claude is waiting for your input",
        "notification_type": "idle_prompt"});
    hook(&f, "Notification", &idle);
    assert_eq!(sync_text(&f), "");
}

#[test]
fn restart_sends_no_duplicate() {
    let mut a = AgentProc::start(Some(wall()));
    hook(a.fakes(), "Stop", &needs_you("s-1"));
    let s = stamp(a.fakes(), "s-1");

    a.restart(Some(s + 600));
    assert!(wait_until(Duration::from_secs(2), || a.fakes().sends() == 1));
    assert!(settled(&a, "s-1", s), "the claim was never settled");
    a.kill9();
    a.restart(Some(s + 600));
    settle_sends(&a);
    assert_eq!(a.fakes().sends(), 1, "{}", sent_text(a.fakes()));

    a.restart(Some(s + 1800));
    assert!(wait_until(Duration::from_secs(2), || a.fakes().sends() == 2));
    settle_sends(&a);
    assert_eq!(a.fakes().sends(), 2, "{}", sent_text(a.fakes()));
}

/// Ruling R2-6: Linux without jq. `dispatch.sh` finds a `jq` that exits 127
/// and does nothing; the restarted agent sends the pending ping exactly once.
#[test]
fn no_jq_kill_then_restart_sends_once() {
    let mut a = AgentProc::start_with(Some(wall()), true, |f| f.break_jq());
    a.kill9();
    hook(a.fakes(), "Stop", &needs_you("s-1"));
    assert!(
        !sync_text(a.fakes()).contains("timer"),
        "{}",
        sync_text(a.fakes())
    );
    assert_eq!(ledger(a.fakes()), Vec::<String>::new());

    let s = stamp(a.fakes(), "s-1");
    let st = s.to_string();
    assert_eq!(
        dispatch(a.fakes(), s + 600, &["check", "s-1", &st, "notify", "1"]),
        Some(0)
    );
    assert_eq!(a.fakes().sends(), 0);
    assert_eq!(ledger(a.fakes()), Vec::<String>::new());

    a.restart(Some(s + 600));
    assert!(wait_until(Duration::from_secs(2), || a.fakes().sends() == 1));
    assert!(settled(&a, "s-1", s), "the claim was never settled");
    a.kill9();
    a.restart(Some(s + 600));
    settle_sends(&a);
    assert_eq!(a.fakes().sends(), 1, "{}", sent_text(a.fakes()));
}
