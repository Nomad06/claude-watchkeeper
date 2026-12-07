//! `watchkeeper agent`, the service: its socket, single instance, watcher,
//! poller and loop. Every agent here runs through `AgentProc` (the
//! fail-closed guard, a short `/tmp` root, the `Fakes` env) except
//! `long_root_refused` and `lock_held_without_an_answer_exits_0`, which use
//! the same `Fakes` env directly.
mod common;

use common::{copy_dir, short_tempdir, AgentProc, Fakes, KillOnDrop};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};
use wk_core::client;

/// The design fixture's clock (2025-12-04 11:32 UTC).
const NOW: i64 = 1_764_847_920;

const SPEC_KEYS: [&str; 23] = [
    "sid",
    "short",
    "name",
    "folder",
    "cwd",
    "group",
    "state",
    "reason",
    "mission",
    "next",
    "since",
    "stale",
    "muted",
    "started_at",
    "stamp",
    "logbook_due_at",
    "terminal",
    "capabilities",
    "pings",
    "permission",
    "last_reply",
    "last_reply_at",
    "question",
];

const SIGNAL_KEYS: [&str; 10] = [
    "paused_until",
    "quiet_until",
    "sent_today",
    "daily_max",
    "channels",
    "slack",
    "last_test_at",
    "scheduled",
    "sent",
    "quiet_catchup",
];

/// Writes a file under the data folder through a temp file and a rename,
/// the way the hook does, so the folder watcher sees it.
fn plant(f: &Fakes, rel: &str, text: &str) {
    let p = f.data().join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    let tmp = p.with_extension("planting");
    std::fs::write(&tmp, text).unwrap();
    std::fs::rename(&tmp, &p).unwrap();
}

/// A session file as the hook leaves it after a `Stop` at `stamp`.
fn session(f: &Fakes, sid: &str, state: &str, stamp: i64) {
    let v = json!({"session_id": sid, "cwd": format!("/home/u/{sid}"), "state": state,
        "reason": if state == "needs-you" { "question" } else { "" },
        "updated_at": stamp, "turn_ended_at": stamp, "started_at": stamp - 600,
        "mission": "fix flaky test", "transcript_path": "/nonexistent"});
    plant(f, &format!("sessions/{sid}.json"), &v.to_string());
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

fn keys(v: &Value) -> Vec<&str> {
    v.as_object().unwrap().keys().map(String::as_str).collect()
}

/// A raw connection to `agent.sock`.
struct Conn {
    r: BufReader<UnixStream>,
    w: UnixStream,
}

impl Conn {
    fn open(root: &Path) -> Conn {
        let s = UnixStream::connect(client::sock_path(root)).unwrap();
        Conn {
            w: s.try_clone().unwrap(),
            r: BufReader::new(s),
        }
    }

    fn send(&mut self, v: &Value) {
        writeln!(self.w, "{v}").unwrap();
    }

    /// `send` that may fail: false when the agent has closed the connection
    /// already (an over-cap one gets `busy` and is closed at once, so the
    /// write can meet a broken pipe).
    fn try_send(&mut self, v: &Value) -> bool {
        writeln!(self.w, "{v}").is_ok()
    }

    /// One reply or event line; `None` at EOF, on an error or after `limit`.
    fn read(&mut self, limit: Duration) -> Option<Value> {
        // macOS refuses (EINVAL) once the peer has closed; the read then sees EOF.
        let _ = self.r.get_ref().set_read_timeout(Some(limit));
        let mut line = String::new();
        match self.r.read_line(&mut line) {
            Ok(n) if n > 0 => Some(serde_json::from_str(&line).unwrap()),
            _ => None,
        }
    }

    /// The next line that `ok` accepts, within `limit`.
    fn read_until(&mut self, limit: Duration, ok: impl Fn(&Value) -> bool) -> Option<Value> {
        let end = Instant::now() + limit;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            let v = self.read(left)?;
            if ok(&v) {
                return Some(v);
            }
        }
    }

    /// Reads and drops everything until EOF (or an error); false after `limit`.
    fn reaches_eof(&mut self, limit: Duration) -> bool {
        let end = Instant::now() + limit;
        let mut buf = [0u8; 65536];
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            let _ = self.r.get_ref().set_read_timeout(Some(left));
            match self.r.read(&mut buf) {
                Ok(0) => return true,
                Ok(_) => {}
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        || e.kind() == std::io::ErrorKind::TimedOut => {}
                Err(_) => return true,
            }
        }
    }

    /// `subscribe`, its reply, then the three first events in order.
    fn subscribe(root: &Path) -> Conn {
        let mut c = Conn::open(root);
        c.send(&json!({"op": "subscribe", "id": 3}));
        let t = Duration::from_secs(5);
        assert_eq!(c.read(t), Some(json!({"id": 3, "ok": true})));
        for kind in ["sessions", "signals", "problems"] {
            let e = c.read(t).unwrap();
            assert_eq!(e["event"], kind, "{e}");
            assert!(e.get(kind).is_some(), "{e}");
        }
        c
    }
}

fn version(a: &AgentProc) -> Value {
    a.request(&json!({"op": "version", "id": 1}))
}

fn panic_text(e: Box<dyn std::any::Any + Send>) -> String {
    e.downcast_ref::<String>()
        .cloned()
        .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default()
}

/// A folder inside `owner` that makes `{tmp}/data/agent.sock` `len` bytes.
fn padded(owner: &Path, len: usize) -> std::path::PathBuf {
    let pad = len - "/data/agent.sock".len() - owner.as_os_str().len() - 1;
    let tmp = owner.join("p".repeat(pad));
    assert_eq!(client::sock_path(&tmp.join("data")).as_os_str().len(), len);
    tmp
}

#[test]
fn agent_proc_guarded() {
    let r = std::panic::catch_unwind(|| {
        AgentProc::start_with(None, true, |f| {
            std::fs::remove_file(f.fakebin().join("curl")).unwrap();
        })
    });
    let msg = panic_text(r.err().expect("started without curl's fake"));
    assert!(msg.starts_with("guard: curl"), "{msg}");

    let owner = short_tempdir();
    let tmp = padded(owner.path(), 104);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        AgentProc::start_in(owner, &tmp, None, true, |_| {})
    }));
    let msg = panic_text(r.err().expect("started with a long root"));
    assert_eq!(msg, "socket path too long: 104 bytes");
    assert!(!tmp.exists(), "the temp folder is removed");
}

#[test]
fn socket_is_private() {
    let a = AgentProc::start(Some(NOW));
    let m = std::fs::metadata(client::sock_path(&a.data())).unwrap();
    assert_eq!(m.mode(), 0o140600);
    // SAFETY: getuid only reads.
    assert_eq!(m.uid(), unsafe { libc::getuid() });
}

#[test]
fn second_agent_exits_0() {
    let a = AgentProc::start(Some(NOW));
    let (code, err, took) = a.another(Duration::from_secs(3));
    assert_eq!(code, Some(0), "{err}");
    assert!(took < Duration::from_secs(1), "{took:?}");
    assert!(err.contains("already running"), "{err}");
    let v = version(&a);
    assert_eq!((v["id"].clone(), v["ok"].clone()), (json!(1), json!(true)));
    assert_eq!(v["pid"], a.pid());
}

/// Takes `state/agent.lock` the way the agent does. It stands for the child
/// of a killed agent that has not reached `exec` yet: on Linux a spawn forks
/// first, and the copy shares the lock until `exec` closes it.
fn hold_lock(data: &Path) -> std::fs::File {
    std::fs::create_dir_all(data.join("state")).unwrap();
    let f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(data.join("state/agent.lock"))
        .unwrap();
    // SAFETY: flock on a descriptor this function owns.
    let rc = unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    assert_eq!(rc, 0, "the lock was free");
    f
}

#[test]
fn lock_without_an_agent_is_waited_for() {
    // No agent answers on the socket, so a held lock is not "already
    // running": the new agent waits until it is let go.
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        let held = hold_lock(&f.data());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(800));
            drop(held);
        });
    });
    assert_eq!(version(&a)["pid"], a.pid());
}

#[test]
fn lock_held_without_an_answer_exits_0() {
    // The lock stays held and nothing answers: after a short wait the start
    // still ends as the plan says, "already running" and exit 0.
    let owner = short_tempdir();
    let f = Fakes::new(owner.path());
    let _held = hold_lock(&f.data());
    let mut c = f.cmd(&["agent"]);
    c.env("WATCHKEEPER_NOW", NOW.to_string())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    let mut k = KillOnDrop(c.spawn().unwrap());
    assert!(
        wait_until(Duration::from_secs(10), || k
            .0
            .try_wait()
            .unwrap()
            .is_some()),
        "the agent kept waiting"
    );
    assert_eq!(k.0.wait().unwrap().code(), Some(0));
    let mut err = String::new();
    k.0.stderr.take().unwrap().read_to_string(&mut err).unwrap();
    assert_eq!(err, "watchkeeper agent is already running\n");
}

#[test]
fn stale_socket_replaced() {
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        std::fs::write(f.data().join("agent.sock"), "not a socket").unwrap();
    });
    assert_eq!(version(&a)["pid"], a.pid());
    drop(a);

    let mut a = AgentProc::start(Some(NOW));
    let first = a.pid();
    a.kill9();
    assert!(
        client::sock_path(&a.data()).exists(),
        "a dead agent's socket"
    );
    a.restart(Some(NOW));
    assert_ne!(a.pid(), first);
    assert_eq!(version(&a)["pid"], a.pid());
}

#[test]
fn long_root_refused() {
    let owner = short_tempdir();
    let f = Fakes::new(&padded(owner.path(), 104));
    let mut c = f.cmd(&["agent"]);
    c.env("WATCHKEEPER_NOW", NOW.to_string())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    let mut k = KillOnDrop(c.spawn().unwrap());
    assert!(
        wait_until(Duration::from_secs(5), || k.0.try_wait().unwrap().is_some()),
        "the agent kept running"
    );
    assert_eq!(k.0.wait().unwrap().code(), Some(0));
    let mut err = String::new();
    k.0.stderr.take().unwrap().read_to_string(&mut err).unwrap();
    assert_eq!(
        err,
        "the data folder path is too long for agent.sock (104 bytes)\n"
    );
    let t = Instant::now();
    let got = client::request(&f.data(), &json!({"op": "version"}), Duration::from_secs(2));
    assert_eq!(got, None);
    assert!(
        t.elapsed() < Duration::from_millis(500),
        "{:?}",
        t.elapsed()
    );
}

#[test]
fn snapshot_matches_spec_shape() {
    let design = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/design");
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        copy_dir(&design.join("wk"), &f.data());
        let agents = std::fs::read_to_string(design.join("agents.json")).unwrap();
        f.set_agents(&serde_json::from_str(&agents).unwrap());
    });
    assert_eq!(
        a.request(&json!({"op": "refresh", "id": 1})),
        json!({"id": 1, "ok": true})
    );
    let snap = a.request(&json!({"op": "snapshot", "id": 2}));
    assert_eq!(
        (snap["id"].clone(), snap["ok"].clone()),
        (json!(2), json!(true))
    );

    let o = a
        .fakes()
        .cmd(&["sessions", "--json"])
        .env("WATCHKEEPER_NOW", NOW.to_string())
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(0));
    let cli: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(cli.as_array().unwrap().len(), 8);

    let mut plain = snap["sessions"].clone();
    for s in plain.as_array_mut().unwrap() {
        let m = s.as_object_mut().unwrap();
        m.remove("pings");
        m.remove("logbook_due_at");
    }
    assert_eq!(plain, cli);

    let sessions = snap["sessions"].as_array().unwrap();
    assert!(sessions.iter().any(|s| s.get("pings").is_some()));
    assert!(sessions.iter().any(|s| s.get("logbook_due_at").is_some()));
    for s in sessions {
        let mut at = 0;
        for k in keys(s) {
            let i = SPEC_KEYS[at..]
                .iter()
                .position(|x| *x == k)
                .unwrap_or_else(|| panic!("{k} out of order in {s}"));
            at += i + 1;
        }
    }
    assert_eq!(keys(&snap["signals"]), SIGNAL_KEYS);
    assert!(snap["problems"].is_array());
}

/// A session `claude agents` lists, with a file and a transcript whose last
/// reply is `reply`; an `ended` one says so in its file. No `updated_at`, so
/// the agent schedules nothing for it. Returns its `claude agents` row.
fn talker(f: &Fakes, sid: &str, ended: bool, at: i64, reply: &str) -> Value {
    let t = f.data().parent().unwrap().join(format!("t/{sid}.jsonl"));
    std::fs::create_dir_all(t.parent().unwrap()).unwrap();
    let line = json!({"type": "assistant", "timestamp": "2025-12-04T11:00:00.000Z",
        "message": {"content": [{"type": "text", "text": reply}]}});
    std::fs::write(&t, format!("{line}\n")).unwrap();
    let v = json!({"session_id": sid, "cwd": format!("/home/u/{sid}"),
        "state": if ended { "ended" } else { "working" }, "turn_ended_at": at,
        "started_at": at - 600, "mission": "fix flaky test", "transcript_path": t});
    plant(f, &format!("sessions/{sid}.json"), &v.to_string());
    json!({"sessionId": sid, "status": if ended { "idle" } else { "busy" }})
}

fn sids(sessions: &Value) -> Vec<String> {
    sessions
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["sid"].as_str().unwrap().to_string())
        .collect()
}

/// Ruling R2-33: 40 sessions with 2000-char replies pass 64 KiB, and the
/// snapshot still comes whole through `client::request`.
#[test]
fn snapshot_over_64k_read_whole() {
    let reply: String = (0..2000).map(|i| (b'a' + (i % 26) as u8) as char).collect();
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        let rows: Vec<Value> = (0..40)
            .map(|i| talker(f, &format!("s-{i:02}"), false, NOW - 60, &reply))
            .collect();
        f.set_agents(&Value::Array(rows));
    });
    assert_eq!(
        a.request(&json!({"op": "refresh", "id": 1})),
        json!({"id": 1, "ok": true})
    );
    let snap = a.request(&json!({"op": "snapshot", "id": 2}));
    let n = snap.to_string().len();
    assert!(n > client::LINE_MAX && n <= client::REPLY_MAX, "{n} bytes");
    assert!(snap.get("truncated").is_none(), "nothing was cut");
    let sessions = snap["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 40);
    assert!(sessions.iter().all(|s| s["last_reply"] == reply.as_str()));
}

/// Ruling R2-33: over 1 MiB, the snapshot and the `sessions` event leave out
/// ended sessions, oldest first, keep every other session whole, and say
/// `truncated: true`.
#[test]
fn crowded_view_drops_ended_first() {
    // 4-byte chars: about 8.4 KB a session, so 140 sessions pass 1 MiB.
    let reply = "\u{1D11E}".repeat(2000);
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        let mut rows = Vec::new();
        for i in 0..60 {
            rows.push(talker(f, &format!("l-{i:02}"), false, NOW - 60, &reply));
        }
        // `e-00` ended first, `e-79` last.
        for i in 0..80_i64 {
            let at = NOW - 86_400 + i * 600;
            rows.push(talker(f, &format!("e-{i:02}"), true, at, &reply));
        }
        f.set_agents(&Value::Array(rows));
    });
    assert_eq!(
        a.request(&json!({"op": "refresh", "id": 1})),
        json!({"id": 1, "ok": true})
    );
    // Every live session, whole; the newest ended ones that fit.
    let check = |line: &Value, what: &str| -> usize {
        assert!(line.to_string().len() <= client::REPLY_MAX, "{what}");
        assert_eq!(line["truncated"], true, "{what}");
        let all = sids(&line["sessions"]);
        let live = all.iter().filter(|s| s.starts_with("l-")).count();
        assert_eq!(live, 60, "{what}: every live session stays");
        let mut ended: Vec<&String> = all.iter().filter(|s| s.starts_with("e-")).collect();
        ended.sort();
        let kept = ended.len();
        assert!(kept > 0 && kept < 80, "{what}: {kept} ended kept");
        let newest: Vec<String> = (80 - kept..80).map(|i| format!("e-{i:02}")).collect();
        assert_eq!(ended, newest.iter().collect::<Vec<_>>(), "{what}");
        let sessions = line["sessions"].as_array().unwrap();
        assert!(
            sessions.iter().all(|s| s["last_reply"] == reply.as_str()),
            "{what}: dropping ended sessions was enough, nothing clipped"
        );
        kept
    };
    let snap = a.request(&json!({"op": "snapshot", "id": 2}));
    assert_eq!(
        (snap["id"].clone(), snap["ok"].clone()),
        (json!(2), json!(true))
    );
    let in_snapshot = check(&snap, "snapshot");

    let mut c = Conn::open(&a.data());
    c.send(&json!({"op": "subscribe", "id": 3}));
    let t = Duration::from_secs(5);
    assert_eq!(c.read(t), Some(json!({"id": 3, "ok": true})));
    let e = c.read(t).unwrap();
    assert_eq!(e["event"], "sessions");
    // The event line has no `signals` or `problems`, so it keeps as many or more.
    assert!(check(&e, "sessions event") >= in_snapshot);
}

#[test]
fn unsettled_claim_retried_at_start() {
    let stamp = NOW - 600;
    let claim = format!("state/pings/s-1@{stamp}@n1");
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        session(f, "s-1", "needs-you", stamp);
        plant(f, &claim, &format!("{}\n", NOW - 5));
    });
    assert!(wait_until(Duration::from_secs(2), || a.fakes().sends() == 1));
    let ledger = a.data().join(&claim);
    assert!(wait_until(Duration::from_secs(2), || {
        std::fs::read_to_string(&ledger).unwrap() == format!("{NOW} sent:desktop\n")
    }));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(a.fakes().sends(), 1);

    let b = AgentProc::start_with(Some(NOW), true, |f| {
        session(f, "s-1", "needs-you", stamp);
        plant(f, &claim, &format!("{} bash\n", NOW - 5));
    });
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(b.fakes().sends(), 0);
    assert_eq!(
        std::fs::read_to_string(b.data().join(&claim)).unwrap(),
        format!("{} bash\n", NOW - 5)
    );
}

/// A running agent with `s-1` waiting since `NOW − 600`, poked by `changed`.
fn poked() -> AgentProc {
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        f.set_agents(
            &json!([{"sessionId": "s-1", "cwd": "/home/u/s-1", "id": "s1",
            "name": "s-1", "status": "waiting"}]),
        );
    });
    session(a.fakes(), "s-1", "needs-you", NOW - 600);
    let r = a.request(&json!({"op": "changed", "id": 7, "sid": "s-1", "event": "Stop"}));
    assert_eq!(r, json!({"id": 7, "ok": true}));
    a
}

#[test]
fn changed_sends_due_ping() {
    let a = poked();
    assert!(wait_until(Duration::from_secs(2), || a.fakes().sends() == 1));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(a.fakes().sends(), 1);
}

#[test]
fn wake_after_ping_is_next_step() {
    let stamp = NOW - 600;
    let a = poked();
    let mut snap = Value::Null;
    let shown = wait_until(Duration::from_secs(2), || {
        snap = a.request(&json!({"op": "snapshot", "id": 4}));
        let sig = &snap["signals"];
        let next = sig["scheduled"].as_array().unwrap().iter().any(|r| {
            r["kind"] == "ping" && r["sid"] == "s-1" && r["level"] == 2 && r["at"] == stamp + 1800
        });
        let sent =
            sig["sent"].as_array().unwrap().iter().any(|r| {
                r["sid"] == "s-1" && r["wait"] == 600 && r["channels"] == json!(["desktop"])
            });
        next && sent
    });
    assert!(shown, "{snap}");
    let s = &snap["sessions"][0];
    assert_eq!(s["sid"], "s-1");
    assert_eq!(s["pings"]["next"], json!({"level": 2, "due": stamp + 1800}));
    assert_eq!(s["pings"]["sent"][0]["level"], 1);
}

#[test]
fn subscribe_pushes_on_change() {
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        f.set_agents(
            &json!([{"sessionId": "s-new", "cwd": "/home/u/web", "id": "snew",
            "name": "web", "status": "idle"}]),
        );
    });
    let mut c = Conn::subscribe(&a.data());
    session(a.fakes(), "s-new", "needs-you", NOW);
    let e = c
        .read_until(Duration::from_secs(2), |e| e["event"] == "sessions")
        .expect("a sessions event");
    let sids: Vec<&Value> = e["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| &s["sid"])
        .collect();
    assert_eq!(sids, [&json!("s-new")], "{e}");
}

#[test]
fn garbage_and_long_lines() {
    let a = AgentProc::start(Some(NOW));
    let t = Duration::from_secs(2);
    let bad = json!({"id": null, "ok": false, "error": "bad_request"});
    let mut c = Conn::open(&a.data());
    c.w.write_all(b"not json\n").unwrap();
    assert_eq!(c.read(t), Some(bad.clone()));
    c.send(&json!({"op": "version", "id": 2}));
    assert_eq!(c.read(t).unwrap()["id"], 2, "the connection stays open");
    let deep = format!("{}{}\n", "[".repeat(120), "]".repeat(120));
    c.w.write_all(deep.as_bytes()).unwrap();
    assert_eq!(c.read(t), Some(bad.clone()));
    c.send(&json!({"op": "frob", "id": 5}));
    assert_eq!(
        c.read(t),
        Some(json!({"id": 5, "ok": false, "error": "unknown_op"}))
    );

    let mut d = Conn::open(&a.data());
    let mut long = vec![b'a'; 100 * 1024];
    long.push(b'\n');
    let _ = d.w.write_all(&long);
    assert_eq!(d.read(t), Some(bad));
    assert!(d.reaches_eof(t), "closed after a long line");

    assert_eq!(version(&a)["pid"], a.pid());
}

#[test]
fn connection_cap() {
    let a = AgentProc::start(Some(NOW));
    let t = Duration::from_secs(2);
    let mut open = Vec::new();
    for i in 0..16 {
        // A closed connection may still count for a moment: retry briefly.
        // The agent may close that over-cap one before our write lands.
        let c = (0..50)
            .find_map(|_| {
                let mut c = Conn::open(&a.data());
                if c.try_send(&json!({"op": "version", "id": i}))
                    && c.read(t).is_some_and(|v| v["id"] == i)
                {
                    return Some(c);
                }
                std::thread::sleep(Duration::from_millis(20));
                None
            })
            .expect("16 connections");
        open.push(c);
    }
    let mut c = Conn::open(&a.data());
    assert_eq!(c.read(t), Some(json!({"ok": false, "error": "busy"})));
    assert!(c.reaches_eof(t));
    drop(open.pop());
    let back = wait_until(Duration::from_secs(2), || {
        let mut c = Conn::open(&a.data());
        c.try_send(&json!({"op": "version", "id": 99})) && c.read(t).is_some_and(|v| v["id"] == 99)
    });
    assert!(back);
}

#[test]
fn slow_subscriber_dropped() {
    // `claude agents` fails, so the list is every session file.
    let a = AgentProc::start_with(Some(NOW), true, |f| f.set_agents(&json!({})));
    let mut slow = Conn::subscribe(&a.data());
    let mut pace = Conn::subscribe(&a.data());
    for i in 0..200 {
        let sid = format!("w-{i:03}");
        session(a.fakes(), &sid, "working", NOW);
        let r = a.request(&json!({"op": "changed", "id": i, "sid": sid, "event": "Stop"}));
        assert_eq!(r["ok"], true);
        let seen = pace.read_until(Duration::from_secs(5), |e| {
            e["event"] == "sessions"
                && e["sessions"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|s| s["sid"] == sid.as_str())
        });
        assert!(seen.is_some(), "{sid}");
    }
    let t = Instant::now();
    assert_eq!(version(&a)["pid"], a.pid());
    assert!(
        t.elapsed() < Duration::from_millis(200),
        "{:?}",
        t.elapsed()
    );
    assert!(
        slow.reaches_eof(Duration::from_secs(5)),
        "the slow subscriber is dropped"
    );
}

#[test]
fn polls_only_on_demand() {
    let a = AgentProc::start_with(Some(NOW), true, |f| session(f, "e-1", "ended", NOW - 60));
    let _c = Conn::subscribe(&a.data());
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(
        a.fakes().polls(),
        0,
        "subscribed alone, every session ended"
    );
    let ok = json!({"id": 8, "ok": true});
    assert_eq!(a.request(&json!({"op": "refresh", "id": 8})), ok);
    assert_eq!(a.fakes().polls(), 1);
    assert_eq!(a.request(&json!({"op": "refresh", "id": 8})), ok);
    assert_eq!(a.fakes().polls(), 1, "a second refresh within 5 s");
}

#[test]
fn live_session_starts_polling() {
    let a = AgentProc::start_with(Some(NOW), false, |f| session(f, "e-1", "ended", NOW - 60));
    let _c = Conn::subscribe(&a.data());
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(a.fakes().polls(), 0);
    session(a.fakes(), "n-1", "needs-you", NOW);
    assert!(wait_until(Duration::from_secs(2), || a.fakes().polls() == 1));
}

#[test]
fn intervals_use_instant() {
    // WATCHKEEPER_NOW stays fixed; the 30 s between polls is real time.
    let a = AgentProc::start_with(Some(NOW), true, |f| session(f, "w-1", "working", NOW));
    let t = Instant::now();
    let _c = Conn::subscribe(&a.data());
    assert!(wait_until(Duration::from_secs(2), || a.fakes().polls() == 1));
    std::thread::sleep(Duration::from_secs(27).saturating_sub(t.elapsed()));
    assert_eq!(a.fakes().polls(), 1, "not before 30 s");
    let left = Duration::from_secs(32).saturating_sub(t.elapsed());
    assert!(
        wait_until(left, || a.fakes().polls() == 2),
        "a second poll by 32 s"
    );
}

#[test]
fn status_cache_kept_fresh() {
    let a = AgentProc::start_with(Some(NOW), true, |f| session(f, "w-1", "working", NOW));
    assert_eq!(
        a.request(&json!({"op": "refresh", "id": 1})),
        json!({"id": 1, "ok": true})
    );
    let cache = std::fs::read_to_string(a.data().join("state/status.cache")).unwrap();
    assert!(cache.starts_with(&format!("1 {NOW} ")), "{cache}");
    let mode = std::fs::metadata(a.data().join("state/agent.lock"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}
