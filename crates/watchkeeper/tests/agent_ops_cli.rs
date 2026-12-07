//! The agent's ops beyond the loop's own (Task 9): settings, rules, logbook,
//! history, transcript, data stats, mute, pause, test and catch-up pings, and
//! the ops that stay `unsupported`. Every agent here runs through `AgentProc`
//! (the fail-closed guard, a short `/tmp` root, the `Fakes` env).
mod common;

use common::{AgentProc, Fakes};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime};

/// The design fixture's clock (2025-12-04 11:32 UTC); the agent runs on UTC.
const NOW: i64 = 1_764_847_920;
const TODAY: &str = "2025-12-04";
/// A year later: 2026-12-04 11:32 UTC, the planted logbook day.
const LOGNOW: i64 = 1_796_383_920;
const LOGDAY: &str = "2026-12-04";
const SUMMARY: &str =
    "Goal: fix the test\nDone: found the race\nNext: add a lock\nBlocked: nothing";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Writes a file under the data folder through a temp file and a rename.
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

/// Every event in `events/{day}.jsonl`.
fn events(root: &Path, day: &str) -> Vec<Value> {
    std::fs::read_to_string(root.join(format!("events/{day}.jsonl")))
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

/// The fakes that were called, by name.
fn called(f: &Fakes) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(f.calls())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().into_string().unwrap())
        .collect();
    v.sort();
    v
}

/// Every file under `dir`, recursively, with its modification time.
fn files(dir: &Path, out: &mut Vec<(PathBuf, SystemTime)>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let m = std::fs::symlink_metadata(e.path()).unwrap();
        if m.is_dir() {
            files(&e.path(), out);
        } else {
            out.push((e.path(), m.modified().unwrap()));
        }
    }
}

fn mtimes(root: &Path) -> Vec<(PathBuf, SystemTime)> {
    let mut v = Vec::new();
    files(root, &mut v);
    v.sort();
    v
}

/// A bash script of the repo with only the fakes' env, after `check()`.
fn bash(f: &Fakes, script: &str, args: &[&str], now: i64) -> std::process::Output {
    f.check();
    assert!(
        !f.data().join("bin").exists(),
        "guard: lib.sh would put {{data}}/bin ahead of the fakes"
    );
    Command::new("/bin/bash")
        .arg(repo().join(script))
        .args(args)
        .env_clear()
        .envs(f.env())
        .env("TZ", "UTC")
        .env("WATCHKEEPER_NOW", now.to_string())
        .env("WATCHKEEPER_SYNC", f.data().parent().unwrap().join("sync"))
        .output()
        .unwrap()
}

/// What bash `conf KEY` reads.
fn conf(f: &Fakes, key: &str) -> String {
    f.check();
    let o = Command::new("/bin/bash")
        .args(["-c", ". \"$1\"; conf \"$2\"", "conf"])
        .arg(repo().join("scripts/lib.sh"))
        .arg(key)
        .env_clear()
        .envs(f.env())
        .output()
        .unwrap();
    String::from_utf8(o.stdout).unwrap()
}

/// The backticked first column of the `IMPLEMENTATION.md` §3 table.
fn spec_ops() -> Vec<String> {
    let text = std::fs::read_to_string(repo().join("docs/build/IMPLEMENTATION.md")).unwrap();
    let start = text.find("## 3. Local API").unwrap();
    let end = start + text[start..].find("\n## 4.").unwrap();
    text[start..end]
        .lines()
        .filter_map(|l| l.strip_prefix("| `"))
        .filter_map(|l| l.split('`').next())
        .map(String::from)
        .collect()
}

#[test]
fn api_ops_match_spec() {
    let ops = spec_ops();
    assert_eq!(ops.len(), 31, "{ops:?}");
    let a = AgentProc::start(Some(NOW));
    for (i, op) in ops.iter().enumerate() {
        let r = a.request(&json!({"op": op, "id": i}));
        assert_eq!(r["id"], i, "{op}: {r}");
        assert_ne!(r["error"], "unknown_op", "{op}: {r}");
    }
    assert_eq!(
        a.request(&json!({"op": "bogus", "id": 99})),
        json!({"id": 99, "ok": false, "error": "unknown_op"})
    );
}

#[test]
fn unsupported_touches_nothing() {
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        let v = json!({"session_id": "w-1", "cwd": "/home/u/api", "state": "working",
            "updated_at": NOW, "started_at": NOW - 60});
        plant(f, "sessions/w-1.json", &v.to_string());
    });
    // An op through the loop: the first tick is over once it answers.
    a.request(&json!({"op": "ack", "id": 0}));
    let before = mtimes(&a.data());
    let reqs = [
        json!({"op": "jump", "sid": "w-1"}),
        json!({"op": "open_in_new_tab", "sid": "w-1"}),
        json!({"op": "reply", "sid": "w-1", "text": "yes, go on"}),
        json!({"op": "answer", "sid": "w-1", "choice": "allow_once"}),
    ];
    for (i, mut req) in reqs.into_iter().enumerate() {
        req["id"] = json!(i);
        assert_eq!(
            a.request(&req),
            json!({"id": i, "ok": false, "error": "unsupported"}),
            "{req}"
        );
    }
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(mtimes(&a.data()), before);
    assert_eq!(called(a.fakes()), Vec::<String>::new());
}

#[test]
fn attach_command_from_poll() {
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        f.set_agents(&json!([
            {"sessionId": "s-1", "id": "ab12", "name": "api", "cwd": "/home/u/api", "status": "waiting"},
            {"sessionId": "s-2", "name": "web", "cwd": "/home/u/web", "status": "idle"}
        ]));
    });
    assert_eq!(
        a.request(&json!({"op": "refresh", "id": 1})),
        json!({"id": 1, "ok": true})
    );
    assert_eq!(
        a.request(&json!({"op": "attach_command", "id": 2, "sid": "s-1"})),
        json!({"id": 2, "ok": true, "command": "claude attach ab12"})
    );
    for (i, sid) in ["s-2", "s-3", "../x"].into_iter().enumerate() {
        assert_eq!(
            a.request(&json!({"op": "attach_command", "id": i, "sid": sid})),
            json!({"id": i, "ok": false, "error": "not_found"}),
            "{sid}"
        );
    }
    assert_eq!(called(a.fakes()), ["claude"]);
}

#[test]
fn mute_and_pause_shared_with_bash() {
    // Stamp `NOW`: the agent's own first step (NOW + 600) never comes due.
    let a = AgentProc::start_with(Some(NOW), true, |f| session(f, "s-1", "needs-you", NOW));
    let stamp = NOW.to_string();
    let check = || {
        let o = bash(
            a.fakes(),
            "scripts/dispatch.sh",
            &["check", "s-1", &stamp, "notify", "1"],
            NOW,
        );
        assert_eq!(o.status.code(), Some(0), "{o:?}");
    };
    assert_eq!(
        a.request(&json!({"op": "mute", "id": 1, "sid": "s-1", "on": true})),
        json!({"id": 1, "ok": true})
    );
    assert!(a.data().join("state/muted/s-1").exists());
    check();
    assert_eq!(a.fakes().sends(), 0, "muted: dispatch.sh sends nothing");
    assert!(!a.data().join(format!("state/pings/s-1@{NOW}@n1")).exists());

    // The control: unmuted, the same check sends.
    assert_eq!(
        a.request(&json!({"op": "mute", "id": 2, "sid": "s-1", "on": false})),
        json!({"id": 2, "ok": true})
    );
    assert!(!a.data().join("state/muted/s-1").exists());
    check();
    assert_eq!(a.fakes().sends(), 1, "unmuted: dispatch.sh sends");

    assert_eq!(
        a.request(&json!({"op": "pause", "id": 3, "minutes": 60})),
        json!({"id": 3, "ok": true, "paused_until": NOW + 3600})
    );
    assert_eq!(
        std::fs::read_to_string(a.data().join("state/pause_until")).unwrap(),
        format!("{}\n", NOW + 3600)
    );
    let ev = events(&a.data(), TODAY);
    for on in [true, false] {
        let want = json!({"at": NOW, "kind": "muted", "sid": "s-1", "on": on});
        assert!(ev.contains(&want), "{want} in {ev:?}");
    }
    assert_eq!(
        a.request(&json!({"op": "resume", "id": 4})),
        json!({"id": 4, "ok": true, "paused_until": null})
    );
    assert!(!a.data().join("state/pause_until").exists());
    for (i, req) in [
        json!({"op": "mute", "sid": "s-9", "on": true}),
        json!({"op": "mute", "sid": "../s-1", "on": true}),
    ]
    .into_iter()
    .enumerate()
    {
        let mut req = req;
        req["id"] = json!(i);
        assert_eq!(
            a.request(&req),
            json!({"id": i, "ok": false, "error": "not_found"})
        );
    }
    assert_eq!(
        a.request(&json!({"op": "pause", "id": 5, "minutes": 0}))["error"],
        "bad_request"
    );
}

#[test]
fn config_set_same_as_cli() {
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        plant(f, "config", "# mine\nnotify=desktop\n")
    });
    let path = a.data().join("config");
    let before = std::fs::read(&path).unwrap();
    assert_eq!(
        a.request(&json!({"op": "config_set", "id": 1, "key": "stale_minutes", "value": "5 6"})),
        json!({"id": 1, "ok": false, "error": "invalid",
            "message": "Use letters, digits and , : + . _ - only (no spaces or #)"})
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(
        a.request(&json!({"op": "config_set", "id": 2, "key": "notify", "value": "slack"})),
        json!({"id": 2, "ok": true, "value": "slack"})
    );
    assert_eq!(conf(a.fakes(), "notify"), "slack");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "# mine\nnotify=slack\n"
    );
    assert_eq!(
        a.request(&json!({"op": "config_get", "id": 3, "key": "notify"})),
        json!({"id": 3, "ok": true, "value": "slack"})
    );
    let list = a.request(&json!({"op": "config_list", "id": 4}));
    let o = a
        .fakes()
        .cmd(&["config", "list", "--json"])
        .output()
        .unwrap();
    let cli: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(list["settings"], cli);
    assert_eq!(
        a.request(&json!({"op": "config_reset", "id": 5, "key": "notify"})),
        json!({"id": 5, "ok": true, "value": "desktop"})
    );
    assert_eq!(conf(a.fakes(), "notify"), "desktop");
    assert_eq!(
        a.request(&json!({"op": "config_get", "id": 6, "key": "nope"})),
        json!({"id": 6, "ok": false, "error": "invalid", "message": "unknown setting: nope"})
    );
}

#[test]
fn rules_roundtrip() {
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        plant(f, "rules", "# my rules\nold never\n")
    });
    let rules = json!([
        {"folder": "infra", "when": "now", "channels": ["desktop", "slack"]},
        {"folder": "site", "when": "never"}
    ]);
    assert_eq!(
        a.request(&json!({"op": "rules_set", "id": 1, "rules": rules})),
        json!({"id": 1, "ok": true})
    );
    assert_eq!(
        a.request(&json!({"op": "rules_get", "id": 2})),
        json!({"id": 2, "ok": true, "rules": [
            {"folder": "infra", "when": "now", "channels": ["desktop", "slack"]},
            {"folder": "site", "when": "never", "channels": null}
        ]})
    );
    assert_eq!(
        std::fs::read_to_string(a.data().join("rules")).unwrap(),
        "# my rules\ninfra now desktop,slack\nsite never\n"
    );
}

#[test]
fn rules_set_refuses() {
    let a = AgentProc::start_with(Some(NOW), true, |f| plant(f, "rules", "site never\n"));
    assert_eq!(
        a.request(&json!({"op": "rules_set", "id": 1,
            "rules": [{"folder": "infra", "when": "now"}, {"folder": "a b", "when": "now"}]})),
        json!({"id": 1, "ok": false, "error": "invalid", "message":
            "Use a folder name or pattern, then now or never, then optional channels like desktop,slack"})
    );
    assert_eq!(
        std::fs::read_to_string(a.data().join("rules")).unwrap(),
        "site never\n"
    );
}

#[test]
fn test_notify_slack_no_link() {
    // Desktop is off in `notify`: a test still goes there.
    let a = AgentProc::start_with(Some(NOW), true, |f| plant(f, "config", "notify=slack\n"));
    assert_eq!(
        a.request(&json!({"op": "test_notify", "id": 1, "channel": "slack"})),
        json!({"id": 1, "ok": false, "error": "no_link"})
    );
    assert!(!a.fakes().calls().join("curl").exists(), "no curl call");
    assert_eq!(
        a.request(&json!({"op": "test_notify", "id": 2, "channel": "desktop"})),
        json!({"id": 2, "ok": true})
    );
    let shown = std::fs::read_to_string(a.fakes().sent_log()).unwrap();
    if cfg!(target_os = "macos") {
        assert!(shown.contains("⚓ Watchkeeper"), "{shown}");
    } else {
        // Spec §3: app name `Watchkeeper`, then summary and body.
        assert!(
            shown.contains("Watchkeeper") && shown.contains("Notifications are working"),
            "{shown}"
        );
        assert!(shown.starts_with("-a Watchkeeper "), "{shown}");
        assert!(
            shown.ends_with(
                "-- Watchkeeper Notifications are working · Test notification: this is how a waiting session will look.\n"
            ),
            "{shown}"
        );
    }
    let tests: Vec<Value> = events(&a.data(), TODAY)
        .into_iter()
        .filter(|e| e["kind"] == "test_sent")
        .collect();
    assert_eq!(
        tests,
        [json!({"at": NOW, "kind": "test_sent", "channel": "desktop", "ok": true})]
    );

    // With a link, the test goes through curl, the link on stdin only.
    let link = "https://hooks.slack.com/services/T0/B0/token";
    plant(a.fakes(), "secrets/slack-webhook", &format!("{link}\n"));
    assert_eq!(
        a.request(&json!({"op": "test_notify", "id": 3, "channel": "slack"})),
        json!({"id": 3, "ok": true})
    );
    let curl = std::fs::read_to_string(a.fakes().calls().join("curl")).unwrap();
    assert!(curl.contains("is connected"), "{curl}");
    let ev = std::fs::read_to_string(a.data().join(format!("events/{TODAY}.jsonl"))).unwrap();
    assert!(!ev.contains("hooks.slack.com"));
    assert!(ev.contains(r#""channel":"slack","ok":true"#), "{ev}");
    assert_eq!(
        a.request(&json!({"op": "test_notify", "id": 4, "channel": "email"}))["error"],
        "bad_request"
    );
}

#[test]
fn notify_now_in_quiet_hours() {
    let stamp = NOW - 600;
    let mut a = AgentProc::start_with(Some(NOW), true, |f| {
        // Quiet 11:00-12:00 UTC, one step: nothing else comes due at the end.
        plant(f, "config", "quiet_hours=11-12\nnotify_steps=10:desktop\n");
        session(f, "s-1", "needs-you", stamp);
    });
    let data = a.data();
    let ledger = |key: &str| data.join(format!("state/pings/s-1@{stamp}@{key}"));
    let n1 = ledger("n1");
    assert!(
        wait_until(Duration::from_secs(5), || {
            std::fs::read_to_string(&n1).is_ok_and(|t| t.contains("quiet_hours"))
        }),
        "step 1 skipped for quiet hours"
    );
    assert_eq!(a.fakes().sends(), 0);
    assert_eq!(
        a.request(&json!({"op": "notify_now", "id": 1, "sid": "s-1"})),
        json!({"id": 1, "ok": true})
    );
    assert_eq!(a.fakes().sends(), 1);
    assert_eq!(
        std::fs::read_to_string(ledger("q1")).unwrap(),
        format!("{NOW} sent:desktop\n")
    );
    let sent: Vec<Value> = events(&data, TODAY)
        .into_iter()
        .filter(|e| e["kind"] == "ping_sent")
        .collect();
    assert_eq!(
        sent,
        [
            json!({"at": NOW, "kind": "ping_sent", "sid": "s-1", "folder": "s-1", "stamp": stamp,
            "level": 1, "minutes": 10, "state": "needs-you", "wait": 600,
            "channels": ["desktop"], "catch_up": true, "notify_now": true})
        ]
    );

    // The end of quiet hours (12:00): the catch-up is taken already.
    a.kill9();
    let quiet_end = NOW + 28 * 60;
    let once = || {
        let o = a
            .fakes()
            .cmd(&["agent", "--once"])
            .env("WATCHKEEPER_NOW", quiet_end.to_string())
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(0), "{o:?}");
        serde_json::from_slice::<Value>(&o.stdout).unwrap()
    };
    let sig = once();
    assert_eq!(a.fakes().sends(), 1, "no catch-up at the end of quiet");
    assert_eq!(sig["quiet_catchup"], json!([]));
    // Ruling R2-3: without the ledger file, the events still count.
    std::fs::remove_file(ledger("q1")).unwrap();
    once();
    assert_eq!(
        a.fakes().sends(),
        1,
        "the event alone keeps it from repeating"
    );
}

#[test]
fn notify_now_before_any_step() {
    // No step taken yet: k is 0, so `q0` is claimed and step 1 still comes.
    let mut a = AgentProc::start_with(Some(NOW), true, |f| session(f, "s-1", "needs-you", NOW));
    assert_eq!(
        a.request(&json!({"op": "notify_now", "id": 1, "sid": "s-1"})),
        json!({"id": 1, "ok": true})
    );
    assert_eq!(a.fakes().sends(), 1);
    let data = a.data();
    assert_eq!(
        std::fs::read_to_string(data.join(format!("state/pings/s-1@{NOW}@q0"))).unwrap(),
        format!("{NOW} sent:desktop\n")
    );
    let sent: Vec<Value> = events(&data, TODAY)
        .into_iter()
        .filter(|e| e["kind"] == "ping_sent")
        .collect();
    assert_eq!(
        sent,
        [
            json!({"at": NOW, "kind": "ping_sent", "sid": "s-1", "folder": "s-1", "stamp": NOW,
            "level": 0, "minutes": 10, "state": "needs-you", "wait": 0,
            "channels": ["desktop"], "catch_up": true, "notify_now": true})
        ]
    );
    a.kill9();
    let once = |at: i64| {
        let o = a
            .fakes()
            .cmd(&["agent", "--once"])
            .env("WATCHKEEPER_NOW", at.to_string())
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(0), "{o:?}");
    };
    once(NOW + 600);
    assert_eq!(a.fakes().sends(), 2, "step 1 is still sent once");
    once(NOW + 601);
    assert_eq!(a.fakes().sends(), 2);
}

#[test]
fn notify_now_claims_before_send() {
    // `q0` is taken already (settled, so a restart keeps it): nothing sends.
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        session(f, "s-1", "needs-you", NOW);
        plant(
            f,
            &format!("state/pings/s-1@{NOW}@q0"),
            &format!("{NOW} sent:desktop\n"),
        );
    });
    assert_eq!(
        a.request(&json!({"op": "notify_now", "id": 1, "sid": "s-1"})),
        json!({"id": 1, "ok": true})
    );
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(a.fakes().sends(), 0);
    assert!(!called(a.fakes())
        .iter()
        .any(|c| c == "osascript" || c == "curl"));
    assert!(!events(&a.data(), TODAY)
        .iter()
        .any(|e| e["kind"] == "ping_sent"));
}

#[test]
fn notify_now_failure_releases_claim() {
    // Slack only, and no link yet: the send fails without running anything.
    let stamp = NOW - 600;
    let mut a = AgentProc::start_with(Some(NOW), true, |f| {
        plant(
            f,
            "config",
            "quiet_hours=11-12\nnotify=slack\nnotify_steps=10:slack\n",
        );
        session(f, "s-1", "needs-you", stamp);
    });
    let data = a.data();
    let ledger = |key: &str| data.join(format!("state/pings/s-1@{stamp}@{key}"));
    assert!(
        wait_until(Duration::from_secs(5), || {
            std::fs::read_to_string(ledger("n1")).is_ok_and(|t| t.contains("quiet_hours"))
        }),
        "step 1 skipped for quiet hours"
    );
    assert_eq!(
        a.request(&json!({"op": "notify_now", "id": 1, "sid": "s-1"})),
        json!({"id": 1, "ok": false, "error": "failed"})
    );
    assert!(!ledger("q1").exists(), "the claim is released");
    assert!(!a.fakes().calls().join("curl").exists());
    assert!(!events(&data, TODAY)
        .iter()
        .any(|e| e["kind"] == "ping_sent"));

    // With a link, the end of quiet hours (12:00) still sends the catch-up.
    a.kill9();
    plant(
        a.fakes(),
        "secrets/slack-webhook",
        "https://hooks.slack.com/services/T0/B0/token\n",
    );
    let o = a
        .fakes()
        .cmd(&["agent", "--once"])
        .env("WATCHKEEPER_NOW", (NOW + 28 * 60).to_string())
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(0), "{o:?}");
    let curl = std::fs::read_to_string(a.fakes().calls().join("curl")).unwrap();
    assert_eq!(
        curl.lines().filter(|l| l.starts_with("-sS")).count(),
        1,
        "{curl}"
    );
    assert_eq!(
        std::fs::read_to_string(ledger("q1")).unwrap(),
        format!("{} sent:slack\n", NOW + 28 * 60)
    );
}

#[test]
fn notify_now_refusals() {
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        session(f, "s-1", "needs-you", NOW);
        session(f, "w-1", "working", NOW);
        plant(f, "state/muted/s-1", "");
    });
    let ask = |i: u32, sid: &str| a.request(&json!({"op": "notify_now", "id": i, "sid": sid}));
    assert_eq!(ask(1, "s-1")["error"], "muted");
    assert_eq!(ask(2, "w-1")["error"], "not_waiting");
    assert_eq!(ask(3, "nope")["error"], "not_found");
    std::fs::remove_file(a.data().join("state/muted/s-1")).unwrap();
    a.request(&json!({"op": "pause", "id": 4, "minutes": 5}));
    assert_eq!(ask(5, "s-1")["error"], "paused");
    assert_eq!(a.fakes().sends(), 0);
}

/// A time on `day` at local noon of this test process (`logbook::write`
/// files by the local date of the process that calls it).
fn local_noon(day: &str, near: i64) -> i64 {
    (-36..36)
        .map(|h| near + h * 3600)
        .find(|&t| {
            let tm = wk_core::localtime::local(t).unwrap();
            wk_core::localtime::ymd(&tm) == day && tm.hour == 12
        })
        .unwrap()
}

#[test]
fn logbook_ops_shapes() {
    let a = AgentProc::start_with(Some(LOGNOW), true, |f| {
        // No `updated_at`: the agent writes no entry of its own for these.
        let l1 = json!({"session_id": "l-1", "cwd": "/home/u/api", "mission": "fix flaky test",
            "next": "add a lock", "state": "done", "started_at": LOGNOW - 7200,
            "turn_ended_at": LOGNOW - 60});
        plant(f, "sessions/l-1.json", &l1.to_string());
        let o = bash(f, "scripts/logbook.sh", &["write", "l-1", "idle"], LOGNOW);
        assert_eq!(o.status.code(), Some(0), "{o:?}");
        let l2 = json!({"session_id": "l-2", "cwd": "/home/u/site", "mission": "ship the page",
            "state": "ended", "started_at": LOGNOW - 3600});
        plant(f, "sessions/l-2.json", &l2.to_string());
        wk_core::logbook::write(
            &f.data(),
            "l-2",
            "ended",
            local_noon(LOGDAY, LOGNOW),
            Some(SUMMARY),
        )
        .unwrap();
        for sid in ["l-1", "l-2"] {
            std::fs::remove_file(f.data().join(format!("sessions/{sid}.json"))).unwrap();
        }
    });
    let raw =
        std::fs::read_to_string(a.data().join(format!("logbook/data/{LOGDAY}/l-1.json"))).unwrap();
    assert!(raw.starts_with(r#"{"session_id":"l-1""#), "{raw}");

    let r = a.request(&json!({"op": "logbook", "id": 1, "date": LOGDAY}));
    assert_eq!((r["id"].clone(), r["ok"].clone()), (json!(1), json!(true)));
    let e = r["entries"].as_array().unwrap();
    assert_eq!(e.len(), 2, "{r}");
    assert_eq!(
        (e[0]["sid"].as_str(), e[1]["sid"].as_str()),
        (Some("l-1"), Some("l-2"))
    );
    assert_eq!(
        e[1]["summary"],
        json!({"goal": "fix the test", "done": "found the race", "next": "add a lock",
            "blocked": "nothing"})
    );
    assert_eq!(e[1]["summary_model"], "Haiku");
    assert!(e[0].get("summary").is_none(), "{}", e[0]);
    assert_eq!(
        (
            e[0]["state"].as_str(),
            e[0]["reason"].as_str(),
            e[0]["folder"].as_str()
        ),
        (Some("done"), Some("idle"), Some("api"))
    );

    assert_eq!(
        a.request(&json!({"op": "logbook_range", "id": 2, "from": LOGDAY, "to": LOGDAY})),
        json!({"id": 2, "ok": true,
            "days": [{"date": LOGDAY, "entries": 2, "done": 1, "open": 1}]})
    );
    let sids = |r: &Value| -> Vec<String> {
        r["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["sid"].as_str().unwrap().to_string())
            .collect()
    };
    let found = a.request(&json!({"op": "logbook_search", "id": 3, "q": "RACE", "days": 7}));
    assert_eq!(sids(&found), ["l-2"], "{found}");
    // `next` is searched too (l-1 has no summary); newest first.
    let found = a.request(&json!({"op": "logbook_search", "id": 4, "q": "lock", "days": 7}));
    assert_eq!(sids(&found), ["l-2", "l-1"], "{found}");

    let md = a.data().join(format!("logbook/{LOGDAY}.md"));
    assert_eq!(
        a.request(&json!({"op": "logbook_path", "id": 5, "date": LOGDAY})),
        json!({"id": 5, "ok": true, "path": md.to_str().unwrap(), "exists": true})
    );
    assert_eq!(
        a.request(&json!({"op": "logbook_path", "id": 6, "date": "2026-12-03"}))["exists"],
        false
    );
    assert_eq!(
        a.request(&json!({"op": "logbook_range", "id": 7, "from": "2026-01-01", "to": LOGDAY}))
            ["error"],
        "bad_request",
        "more than 62 days"
    );
    assert_eq!(
        a.request(&json!({"op": "resume_command", "id": 8, "sid": "l-2"})),
        json!({"id": 8, "ok": true, "command": "cd '/home/u/site' && claude -r l-2"})
    );
    assert_eq!(
        a.request(&json!({"op": "resume_command", "id": 9, "sid": "l-9"}))["error"],
        "not_found"
    );
}

/// Ruling R2-33: a list op over 1 MiB leaves out its oldest items, counts the
/// request's `id` (60 KB here), and says `truncated: true`.
#[test]
fn list_op_over_cap_truncated() {
    let mission = "m".repeat(4000);
    let a = AgentProc::start_with(Some(LOGNOW), true, |f| {
        // 300 entries of about 4.2 KB: `e-000` started first.
        for i in 0..300_i64 {
            let at = LOGNOW - 40_000 + i * 100;
            let e = json!({"session_id": format!("e-{i:03}"), "cwd": "/home/u/api",
                "mission": mission, "state": "done", "reason": "idle",
                "started_at": at, "ended_at": at + 50});
            plant(
                f,
                &format!("logbook/data/{LOGDAY}/e-{i:03}.json"),
                &e.to_string(),
            );
        }
        let one = json!({"session_id": "d-1", "cwd": "/home/u/api", "mission": "one",
            "state": "done", "reason": "idle", "started_at": LOGNOW - 86_400});
        plant(f, "logbook/data/2026-12-03/d-1.json", &one.to_string());
    });
    let id = "i".repeat(60_000);
    let r = a.request(&json!({"op": "logbook", "id": id, "date": LOGDAY}));
    assert_eq!(
        (r["id"].as_str(), r["ok"].clone()),
        (Some(id.as_str()), json!(true))
    );
    assert!(r.to_string().len() <= wk_core::client::REPLY_MAX);
    assert_eq!(r["truncated"], true);
    let kept: Vec<&str> = r["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["sid"].as_str().unwrap())
        .collect();
    assert!(!kept.is_empty() && kept.len() < 300, "{} kept", kept.len());
    let newest: Vec<String> = (300 - kept.len()..300)
        .map(|i| format!("e-{i:03}"))
        .collect();
    assert_eq!(kept, newest, "the oldest go first");

    // A reply that fits says nothing.
    let r = a.request(&json!({"op": "logbook", "id": 2, "date": "2026-12-03"}));
    assert_eq!(r["entries"].as_array().unwrap().len(), 1, "{r}");
    assert!(r.get("truncated").is_none(), "{r}");
}

#[test]
fn history_segments() {
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        let s = json!({"session_id": "s-1", "cwd": "/home/u/api", "state": "working",
            "started_at": NOW - 3600});
        plant(f, "sessions/s-1.json", &s.to_string());
        let ev = |at: i64, sid: &str, state: &str| {
            json!({"at": at, "kind": "state", "sid": sid, "state": state, "reason": ""}).to_string()
        };
        // The day before the session started is not read.
        plant(
            f,
            "events/2025-12-03.jsonl",
            &format!("{}\n", ev(NOW - 86400, "s-1", "blocked")),
        );
        let lines = [
            ev(NOW - 3000, "s-1", "needs-you"),
            json!({"at": NOW - 2500, "kind": "muted", "sid": "s-1", "on": true}).to_string(),
            ev(NOW - 2200, "s-2", "done"),
            ev(NOW - 2000, "s-1", "working"),
            ev(NOW - 1000, "s-1", "done"),
        ];
        plant(
            f,
            &format!("events/{TODAY}.jsonl"),
            &(lines.join("\n") + "\n"),
        );
    });
    assert_eq!(
        a.request(&json!({"op": "history", "id": 1, "sid": "s-1"})),
        json!({"id": 1, "ok": true, "segments": [
            {"state": "needs-you", "from": NOW - 3000, "to": NOW - 2000},
            {"state": "working", "from": NOW - 2000, "to": NOW - 1000},
            {"state": "done", "from": NOW - 1000, "to": null}
        ]})
    );
    assert_eq!(
        a.request(&json!({"op": "history", "id": 2, "sid": "../s-1"}))["error"],
        "not_found"
    );
}

#[test]
fn transcript_tail_reads_not_stores() {
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        let t = f.data().parent().unwrap().join("t.jsonl");
        let lines = [
            json!({"type": "user", "isMeta": true, "timestamp": "2025-12-04T10:59:00.000Z",
                "message": {"content": "<command-name>/clear</command-name>"}}),
            json!({"type": "user", "timestamp": "2025-12-04T11:00:00.000Z",
                "message": {"content": "alpha question words"}}),
            json!({"type": "assistant", "timestamp": "2025-12-04T11:01:00.000Z",
                "message": {"content": [{"type": "text",
                    "text": "beta answer words\n⟦mission: m⟧ ⟦state: needs-you⟧"}]}}),
            json!({"type": "user", "message": {"content": [{"type": "tool_result",
                "tool_use_id": "t1", "content": "ok"}]}}),
            json!({"type": "assistant", "timestamp": "2025-12-04T11:02:00.000Z",
                "message": {"id": "m2", "content": [{"type": "tool_use", "id": "t2",
                    "name": "Bash", "input": {"command": "npm test"}}]}}),
            json!({"type": "user", "message": {"content": [{"type": "tool_result",
                "tool_use_id": "t2", "content": "gamma output words\n12 passed"}]}}),
        ];
        let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
        std::fs::write(&t, text).unwrap();
        let s = json!({"session_id": "s-1", "cwd": "/home/u/api", "state": "needs-you",
            "transcript_path": t});
        plant(f, "sessions/s-1.json", &s.to_string());
    });
    assert_eq!(
        a.request(&json!({"op": "transcript_tail", "id": 1, "sid": "s-1", "turns": 10})),
        json!({"id": 1, "ok": true, "turns": [
            {"role": "user", "text": "alpha question words", "at": NOW - 1920},
            {"role": "assistant", "text": "beta answer words", "at": NOW - 1860}
        ]})
    );
    assert_eq!(
        a.request(&json!({"op": "transcript_tail", "id": 2, "sid": "s-1", "turns": 1}))["turns"],
        json!([{"role": "assistant", "text": "beta answer words", "at": NOW - 1860}])
    );
    // `detail: true` (the terminal app): tool-only turns, results and footers.
    assert_eq!(
        a.request(
            &json!({"op": "transcript_tail", "id": 4, "sid": "s-1", "turns": 10,
            "detail": true})
        )["turns"],
        json!([
            {"role": "user", "text": "alpha question words", "at": NOW - 1920},
            {"role": "assistant", "text": "beta answer words", "at": NOW - 1860,
                "footer": "⟦mission: m⟧ ⟦state: needs-you⟧"},
            {"role": "assistant", "text": "", "at": NOW - 1800,
                "tools": [{"name": "Bash", "input": "npm test", "note": "12 passed"}]}
        ])
    );
    for (i, n) in [0, 51].into_iter().enumerate() {
        assert_eq!(
            a.request(&json!({"op": "transcript_tail", "id": i, "sid": "s-1", "turns": n}))
                ["error"],
            "bad_request"
        );
    }
    assert_eq!(
        a.request(&json!({"op": "transcript_tail", "id": 3, "sid": "s-2"}))["error"],
        "not_found"
    );
    for (p, _) in mtimes(&a.data()) {
        let Ok(b) = std::fs::read(&p) else { continue };
        let text = String::from_utf8_lossy(&b);
        assert!(
            !text.contains("alpha question")
                && !text.contains("beta answer")
                && !text.contains("gamma output"),
            "{} holds transcript text",
            p.display()
        );
    }
}

#[test]
fn data_stats_counts() {
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        // 15 bytes each, and no `updated_at`: the agent writes no events.
        for sid in ["a", "b"] {
            plant(f, &format!("sessions/{sid}.json"), r#"{"x":"working"}"#);
        }
        let line = format!(
            "{{\"at\":1,\"kind\":\"note\",\"pad\":\"{}\"}}\n",
            "x".repeat(68)
        );
        assert_eq!(line.len(), 100);
        plant(f, &format!("events/{TODAY}.jsonl"), &line);
        plant(f, &format!("logbook/data/{TODAY}/x.json"), &"y".repeat(50));
        plant(f, &format!("logbook/{TODAY}.md"), &"z".repeat(30));
    });
    let r = a.request(&json!({"op": "data_stats", "id": 1}));
    let folders = r["folders"].as_array().unwrap();
    assert_eq!(folders.len(), 4, "{r}");
    assert_eq!(
        folders[..3],
        [
            json!({"name": "sessions", "files": 2, "bytes": 30}),
            json!({"name": "events", "files": 1, "bytes": 100}),
            json!({"name": "logbook", "files": 2, "bytes": 80}),
        ]
    );
    assert_eq!(folders[3]["name"], "state");
    assert!(folders[3]["files"].as_u64().unwrap() >= 1, "{r}");
    let sum: u64 = folders.iter().map(|f| f["bytes"].as_u64().unwrap()).sum();
    assert_eq!(r["total_bytes"], sum);
}

#[test]
fn jump_tmux_from_the_agent() {
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        let s = json!({
            "session_id": "s-1",
            "cwd": "/home/u/work",
            "state": "needs-you",
            "reason": "question",
            "updated_at": NOW,
            "turn_ended_at": NOW,
            "terminal": {"program": "tmux", "tmux_pane": "%3", "tty": "/dev/ttys012", "label": "tmux work:3"}
        });
        plant(f, "sessions/s-1.json", &s.to_string());
        f.set_agents(&json!([{"sessionId": "s-1", "id": "ab12", "cwd": "/home/u/work", "status": "waiting"}]));
        f.script(
            "tmux",
            "case \"$*\" in *display-message*) echo /dev/ttys012;; esac",
        );
    });
    assert_eq!(
        a.request(&json!({"op": "refresh", "id": 1})),
        json!({"id": 1, "ok": true})
    );
    assert_eq!(
        a.request(&json!({"op": "jump", "id": 2, "sid": "s-1"})),
        json!({"id": 2, "ok": true, "method": "tmux"})
    );
    assert_eq!(
        a.fakes().calls_of("tmux"),
        [
            "display-message -p -t %3 #{pane_tty}",
            "switch-client -t %3",
            "select-window -t %3",
            "select-pane -t %3",
        ]
    );
    let snap = a.request(&json!({"op": "snapshot", "id": 3}));
    assert_eq!(snap["sessions"][0]["capabilities"]["jump"], "tmux");
}

/// RF-18: on Linux the banner of a session that can jump has a Jump button
/// (`notify-send -A`, when `--help` lists `--action`); a click runs the same
/// `jump` op as the Mac banner's. The Jump half runs on Linux only (a Mac
/// shows the app's banners); every platform checks that the ping went out.
#[test]
fn linux_banner_jump_runs_the_jump_op() {
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        let s = json!({
            "session_id": "s-1",
            "cwd": "/home/u/work",
            "state": "needs-you",
            "reason": "question",
            "updated_at": NOW - 600,
            "turn_ended_at": NOW - 600,
            "transcript_path": "/nonexistent",
            "terminal": {"program": "tmux", "tmux_pane": "%3", "tty": "/dev/ttys012", "label": "tmux work:3"}
        });
        plant(f, "sessions/s-1.json", &s.to_string());
        f.set_agents(&json!([{"sessionId": "s-1", "id": "ab12", "cwd": "/home/u/work", "status": "waiting"}]));
        f.script(
            "tmux",
            "case \"$*\" in *display-message*) echo /dev/ttys012;; esac",
        );
        f.script(
            "notify-send",
            "case \"$1\" in --help) printf '  -A, --action\\n  -p, --print-id\\n  -r, --replace-id\\n'; exit 0;; esac\n\
             case \"$*\" in *'-A jump=Jump'*) echo 7; echo jump;; esac",
        );
    });
    // Every platform: the ping falls due at the agent's start and is sent
    // once (on a Mac without the app, through AppleScript).
    assert!(
        wait_until(Duration::from_secs(5), || a.fakes().sends() == 1),
        "sent: {}",
        a.fakes().sends()
    );
    if cfg!(target_os = "macos") {
        return;
    }
    assert!(
        wait_until(Duration::from_secs(5), || a
            .fakes()
            .calls_of("tmux")
            .iter()
            .any(|c| c == "switch-client -t %3")),
        "tmux: {:?}, notify-send: {:?}",
        a.fakes().calls_of("tmux"),
        a.fakes().calls_of("notify-send")
    );
    let ns = a.fakes().calls_of("notify-send");
    assert_eq!(ns[0], "--help");
    assert_eq!(
        ns[1],
        "-a Watchkeeper -p -A jump=Jump -h string:x-canonical-private-synchronous:wk.s-1 -- work needs you waiting 10m"
    );
    assert_eq!(a.fakes().sends(), 1, "the probe is no send");
}

#[test]
fn jump_fallback_from_the_agent() {
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        let s = json!({
            "session_id": "s-1",
            "cwd": "/home/u/api",
            "state": "needs-you",
            "updated_at": NOW,
            "terminal": {"program": "ghostty", "label": "Ghostty"}
        });
        plant(f, "sessions/s-1.json", &s.to_string());
        f.set_agents(
            &json!([{"sessionId": "s-1", "id": "ab12", "cwd": "/home/u/api", "status": "waiting"}]),
        );
    });
    assert_eq!(
        a.request(&json!({"op": "refresh", "id": 1})),
        json!({"id": 1, "ok": true})
    );
    let r = a.request(&json!({"op": "jump", "id": 2, "sid": "s-1"}));
    #[cfg(target_os = "macos")]
    {
        assert_eq!(
            r,
            json!({
                "id": 2,
                "ok": true,
                "method": "fallback",
                "app": "Ghostty",
                "front": true,
                "command": "claude attach ab12",
                "copied": true
            })
        );
        assert_eq!(
            std::fs::read_to_string(a.fakes().calls().join("pbcopy.in")).unwrap(),
            "claude attach ab12"
        );
    }
    #[cfg(not(target_os = "macos"))]
    {
        assert_eq!(
            r,
            json!({
                "id": 2,
                "ok": true,
                "method": "fallback",
                "app": null,
                "front": false,
                "command": "claude attach ab12",
                "copied": false
            })
        );
        assert_eq!(called(a.fakes()), ["claude"]);
    }
}

#[test]
fn ended_session_is_gone() {
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        let ended = json!({
            "session_id": "e-1",
            "cwd": "/home/u/e",
            "state": "ended",
            "terminal": {"program": "Apple_Terminal", "tty": "/dev/ttys004"}
        });
        plant(f, "sessions/e-1.json", &ended.to_string());
        let live = json!({
            "session_id": "n-1",
            "cwd": "/home/u/n",
            "state": "needs-you",
            "updated_at": NOW,
            "terminal": {"program": "tmux", "tmux_pane": "%3"}
        });
        plant(f, "sessions/n-1.json", &live.to_string());
    });
    assert_eq!(
        a.request(&json!({"op": "jump", "id": 1, "sid": "e-1"})),
        json!({"id": 1, "ok": false, "error": "gone"})
    );
    assert_eq!(called(a.fakes()), Vec::<String>::new());

    assert_eq!(
        a.request(&json!({"op": "refresh", "id": 2})),
        json!({"id": 2, "ok": true})
    );
    assert_eq!(
        a.request(&json!({"op": "jump", "id": 3, "sid": "n-1"})),
        json!({"id": 3, "ok": false, "error": "gone"})
    );
    assert_eq!(called(a.fakes()), ["claude"]);
}

#[cfg(target_os = "macos")]
#[test]
fn jump_terminal_needs_a_listing() {
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        let s = json!({
            "session_id": "t-1",
            "cwd": "/home/u/t",
            "state": "needs-you",
            "updated_at": NOW,
            "terminal": {"program": "Apple_Terminal", "tty": "/dev/ttys004"}
        });
        plant(f, "sessions/t-1.json", &s.to_string());
        f.set_agents(&json!([{"sessionId": "t-1", "cwd": "/home/u/t", "status": "waiting"}]));
        f.script("osascript", "echo ok");
    });
    assert_eq!(
        a.request(&json!({"op": "jump", "id": 1, "sid": "t-1"})),
        json!({
            "id": 1,
            "ok": true,
            "method": "fallback",
            "app": "Terminal",
            "front": true,
            "command": null,
            "copied": false
        })
    );
    assert!(a.fakes().calls_of("osascript").is_empty());

    assert_eq!(
        a.request(&json!({"op": "refresh", "id": 2})),
        json!({"id": 2, "ok": true})
    );
    assert_eq!(
        a.request(&json!({"op": "jump", "id": 3, "sid": "t-1"})),
        json!({"id": 3, "ok": true, "method": "terminal"})
    );
    assert_eq!(a.fakes().calls_of("osascript").len(), 1);
}

#[test]
fn jump_request_errors() {
    let a = AgentProc::start(Some(NOW));
    assert_eq!(
        a.request(&json!({"op": "jump", "id": 1}))["error"],
        "bad_request"
    );
    for (i, sid) in ["../x", "-x", "missing"].into_iter().enumerate() {
        assert_eq!(
            a.request(&json!({"op": "jump", "id": i + 2, "sid": sid}))["error"],
            "not_found",
            "{sid}"
        );
    }
}

#[test]
fn jump_never_blocks_the_loop() {
    use std::io::Write;
    use std::os::unix::net::UnixStream;

    let a = AgentProc::start_with(Some(NOW), true, |f| {
        let s = json!({
            "session_id": "s-1",
            "cwd": "/home/u/s",
            "state": "needs-you",
            "updated_at": NOW,
            // A recorded tty: with no poll, tmux needs one (RF-15b).
            "terminal": {"program": "tmux", "tmux_pane": "%3", "tty": "/dev/ttys012"}
        });
        plant(f, "sessions/s-1.json", &s.to_string());
        f.script("tmux", "sleep 5");
    });
    let mut sock = UnixStream::connect(wk_core::client::sock_path(&a.data())).unwrap();
    sock.write_all(b"{\"op\":\"jump\",\"sid\":\"s-1\",\"id\":1}\n")
        .unwrap();
    sock.flush().unwrap();
    assert!(
        wait_until(Duration::from_secs(5), || !a
            .fakes()
            .calls_of("tmux")
            .is_empty()),
        "terminal worker never started tmux"
    );

    let t = Instant::now();
    let snap = a.request(&json!({"op": "snapshot", "id": 2}));
    assert_eq!(snap["ok"], true);
    assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());

    let t = Instant::now();
    let notify = a.request(&json!({"op": "test_notify", "id": 3, "channel": "desktop"}));
    assert_eq!(notify["ok"], true);
    assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());
}

#[test]
fn open_in_new_tab_ops() {
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        let data = f.data();
        let tmp = data.parent().unwrap();
        let proj = tmp.join("proj");
        std::fs::create_dir_all(&proj).unwrap();
        let gone = tmp.join("gone");
        plant(
            f,
            "sessions/l-2.json",
            &json!({
                "session_id": "l-2",
                "cwd": proj,
                "state": "ended",
                "started_at": NOW - 7200
            })
            .to_string(),
        );
        plant(
            f,
            "sessions/n-1.json",
            &json!({
                "session_id": "n-1",
                "cwd": "/home/u/n",
                "state": "working",
                "started_at": NOW - 60,
                "terminal": {"program": "tmux", "tmux_pane": "%5"}
            })
            .to_string(),
        );
        plant(
            f,
            "sessions/g-3.json",
            &json!({
                "session_id": "g-3",
                "cwd": gone,
                "state": "ended",
                "started_at": NOW - 3600
            })
            .to_string(),
        );
    });
    let proj = a.data().parent().unwrap().join("proj");
    let claude = a.fakes().fakebin().join("claude");

    assert_eq!(
        a.request(&json!({"op": "open_in_new_tab", "id": 1, "sid": "l-2", "check": true})),
        json!({"id": 1, "ok": true, "method": "tmux"})
    );
    assert!(a.fakes().calls_of("tmux").is_empty());

    assert_eq!(
        a.request(&json!({"op": "open_in_new_tab", "id": 2, "sid": "l-2"})),
        json!({"id": 2, "ok": true, "method": "tmux"})
    );
    assert_eq!(
        a.fakes().calls_of("tmux"),
        [format!(
            "new-window -c {} -- {} -r l-2",
            proj.display(),
            claude.display()
        )]
    );

    assert_eq!(
        a.request(&json!({"op": "open_in_new_tab", "id": 3, "sid": "g-3"})),
        json!({"id": 3, "ok": false, "error": "not_found"})
    );
    assert_eq!(
        a.request(&json!({"op": "open_in_new_tab", "id": 4, "sid": "-x"})),
        json!({"id": 4, "ok": false, "error": "not_found"})
    );
    assert_eq!(a.fakes().calls_of("tmux").len(), 1);

    a.fakes()
        .set_agents(&json!([{"sessionId": "l-2", "cwd": proj, "status": "idle"}]));
    assert_eq!(
        a.request(&json!({"op": "refresh", "id": 5})),
        json!({"id": 5, "ok": true})
    );
    assert_eq!(
        a.request(&json!({"op": "open_in_new_tab", "id": 6, "sid": "l-2"})),
        json!({"id": 6, "ok": false, "error": "running"})
    );
    assert_eq!(a.fakes().calls_of("tmux").len(), 1);

    plant(
        a.fakes(),
        "sessions/n-1.json",
        &json!({
            "session_id": "n-1",
            "cwd": "/home/u/n",
            "state": "working",
            "started_at": NOW - 60,
            "terminal": {"program": "iTerm.app", "iterm_session": "w0t0p0:AB12"}
        })
        .to_string(),
    );
    assert_eq!(
        a.request(&json!({"op": "open_in_new_tab", "id": 7, "sid": "l-2"})),
        json!({"id": 7, "ok": false, "error": "unsupported"})
    );
    assert_eq!(a.fakes().calls_of("tmux").len(), 1);
}

struct SubConn {
    r: BufReader<UnixStream>,
    w: UnixStream,
}

impl SubConn {
    fn subscribe(root: &Path) -> Self {
        Self::subscribe_with(root, &json!({"op": "subscribe", "id": 1}))
    }

    /// Subscribes with the request `req` and reads up to its `problems` line.
    fn subscribe_with(root: &Path, req: &Value) -> Self {
        let s = UnixStream::connect(wk_core::client::sock_path(root)).unwrap();
        let mut me = Self {
            w: s.try_clone().unwrap(),
            r: BufReader::new(s),
        };
        writeln!(me.w, "{req}").unwrap();
        let _ = me.read_until(Duration::from_secs(3), |v| {
            v.get("event") == Some(&json!("problems"))
        });
        me
    }

    #[cfg(target_os = "macos")]
    fn send(&mut self, v: &Value) {
        writeln!(self.w, "{v}").unwrap();
    }

    fn read_until(&mut self, limit: Duration, ok: impl Fn(&Value) -> bool) -> Option<Value> {
        let end = Instant::now() + limit;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            let _ = self.r.get_ref().set_read_timeout(Some(left));
            let mut line = String::new();
            match self.r.read_line(&mut line) {
                Ok(n) if n > 0 => {
                    let v: Value = serde_json::from_str(&line).unwrap();
                    if ok(&v) {
                        return Some(v);
                    }
                }
                _ => return None,
            }
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn native_post_notification_ack_and_fallback() {
    let a = AgentProc::start(Some(NOW));
    let mut sub = SubConn::subscribe(&a.data());
    // Ensure initial subscribe settlement reached NativeDeliverer.
    assert_eq!(
        a.request(&json!({"op": "ack", "id": 0})),
        json!({"id": 0, "ok": true})
    );

    // 1. post_notification acked -> no osascript fallback.
    let root = a.data();
    let req_handle = std::thread::spawn(move || {
        wk_core::client::request(
            &root,
            &json!({"op": "demo_notify", "id": 10, "type": "needs-you"}),
            Duration::from_secs(5),
        )
    });
    let ev = sub
        .read_until(Duration::from_secs(3), |v| {
            v.get("event") == Some(&json!("post_notification"))
        })
        .expect("expected post_notification");
    let notif = &ev["post_notification"];
    assert_eq!(notif["id"], "wk.demo-needs-you");
    assert_eq!(notif["thread"], "wk.demo-needs-you");
    // Neutral demo words, never the design's sample data (rule 2).
    assert_eq!(notif["title"], "demo needs you");
    assert_eq!(notif["category"], "WK_SESSION");
    assert!(notif["deadline_ms"].as_u64().is_some(), "{notif}");
    sub.send(&json!({"op": "ack", "id": 11, "notification_id": "wk.demo-needs-you"}));
    let ack_reply = sub
        .read_until(Duration::from_secs(3), |v| v.get("id") == Some(&json!(11)))
        .expect("ack reply");
    assert_eq!(ack_reply, json!({"id": 11, "ok": true}));
    let demo_reply = req_handle.join().unwrap().unwrap();
    assert_eq!(demo_reply["ok"], true);
    assert!(
        a.fakes().calls_of("osascript").is_empty(),
        "acked native banner must not invoke osascript"
    );

    // 2. Unacked post_notification -> 2s timeout falls back to osascript;
    //    the app's late ack is told so, and withdraws its own banner.
    let res = a.request(&json!({"op": "demo_notify", "id": 12, "type": "blocked"}));
    assert_eq!(res["ok"], true);
    assert_eq!(a.fakes().calls_of("osascript").len(), 1);
    sub.send(&json!({"op": "ack", "id": 15, "notification_id": "wk.demo-blocked"}));
    let late = sub
        .read_until(Duration::from_secs(3), |v| v.get("id") == Some(&json!(15)))
        .expect("late ack reply");
    assert_eq!(late, json!({"id": 15, "ok": true, "late": true}));

    // 3. native_notifications=off -> skips post_notification and calls osascript directly.
    assert_eq!(
        a.request(
            &json!({"op": "config_set", "id": 13, "key": "native_notifications", "value": "off"})
        )["ok"],
        true
    );
    let res2 = a.request(&json!({"op": "demo_notify", "id": 14, "type": "finished"}));
    assert_eq!(res2["ok"], true);
    assert_eq!(a.fakes().calls_of("osascript").len(), 2);
}

/// RF-25: a session whose first ping falls due at `NOW`, then a `changed`.
#[cfg(target_os = "macos")]
fn ping_due_now(a: &AgentProc, sid: &str) {
    let s = json!({"session_id": sid, "cwd": format!("/home/u/{sid}"), "state": "needs-you",
        "reason": "question", "mission": "check the footer", "updated_at": NOW - 600,
        "turn_ended_at": NOW - 600, "started_at": NOW - 900, "transcript_path": "/nonexistent"});
    plant(a.fakes(), &format!("sessions/{sid}.json"), &s.to_string());
    assert_eq!(a.request(&json!({"op": "changed", "id": 2}))["ok"], true);
}

/// How long until the fake `osascript` first runs, within 5 s.
#[cfg(target_os = "macos")]
fn until_osascript(a: &AgentProc, from: Instant) -> Duration {
    let end = from + Duration::from_secs(5);
    while a.fakes().calls_of("osascript").is_empty() {
        assert!(Instant::now() < end, "no AppleScript banner");
        std::thread::sleep(Duration::from_millis(10));
    }
    from.elapsed()
}

/// RF-25: a subscriber that shows no banners (`banners: false`, the terminal
/// app) gets no post, so with no other subscriber a due ping goes to
/// AppleScript at once instead of after the 2 s ack wait.
#[cfg(target_os = "macos")]
#[test]
fn a_subscriber_without_banners_costs_no_ack_wait() {
    // A 6 s ack wait: without the fix the banner comes after 6 s, so the
    // 3 s bound below fails it while leaving a loaded machine room.
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        f.set_env("WATCHKEEPER_ACK_TIMEOUT_MS", "6000")
    });
    let mut tui = SubConn::subscribe_with(
        &a.data(),
        &json!({"op": "subscribe", "id": 1, "banners": false}),
    );
    // The subscribe is settled once a later request is answered.
    assert_eq!(a.request(&json!({"op": "ack", "id": 0}))["ok"], true);
    let t0 = Instant::now();
    ping_due_now(&a, "s-site");
    let took = until_osascript(&a, t0);
    assert!(
        took < Duration::from_millis(3000),
        "the AppleScript banner waited {took:?} (the ack wait is 6 s here)"
    );
    assert_eq!(a.fakes().calls_of("osascript").len(), 1);
    assert_eq!(
        tui.read_until(Duration::from_millis(300), |v| {
            v.get("event") == Some(&json!("post_notification"))
        }),
        None,
        "a subscriber without banners gets no post"
    );
}

/// RF-25: a subscriber that leaves `banners` out (an app from before the
/// field) still gets the post and the ack wait, so it never sees an
/// AppleScript double; a `banners: false` one beside it gets no post.
#[cfg(target_os = "macos")]
#[test]
fn a_subscriber_that_leaves_banners_out_still_gets_the_wait() {
    let a = AgentProc::start(Some(NOW));
    let mut tui = SubConn::subscribe_with(
        &a.data(),
        &json!({"op": "subscribe", "id": 1, "banners": false}),
    );
    let mut app = SubConn::subscribe(&a.data());
    assert_eq!(a.request(&json!({"op": "ack", "id": 0}))["ok"], true);
    ping_due_now(&a, "s-site");
    let post = app
        .read_until(Duration::from_secs(5), |v| {
            v.get("event") == Some(&json!("post_notification"))
        })
        .expect("the app gets the post");
    let posted = Instant::now();
    assert_eq!(post["post_notification"]["id"], "wk.s-site");
    assert!(
        a.fakes().calls_of("osascript").is_empty(),
        "no AppleScript while the ack is awaited"
    );
    // No ack: the fallback comes only once the 2 s wait is over.
    let took = until_osascript(&a, posted);
    assert!(
        took >= Duration::from_secs(1),
        "the AppleScript banner came {took:?} after the post, without the ack wait"
    );
    assert_eq!(
        tui.read_until(Duration::from_millis(300), |v| {
            v.get("event") == Some(&json!("post_notification"))
        }),
        None,
        "a subscriber without banners gets no post"
    );
}

/// A transcript whose last assistant turn waits on a `Bash` permission prompt.
#[cfg(target_os = "macos")]
fn pending_bash(f: &Fakes, name: &str, command: &str) -> PathBuf {
    let t = f.data().parent().unwrap().join(name);
    let line = json!({"type": "assistant", "message": {"content": [
        {"type": "tool_use", "id": "t1", "name": "Bash", "input": {"command": command}}]}});
    std::fs::write(&t, format!("{line}\n")).unwrap();
    t
}

/// I2: the banners the agent composes for real pings carry the spec's words:
/// a permission prompt's `{cmd}` from the transcript and a reminder's
/// "Last reminder at {time}" (TZ=UTC). RF-17: two pings that fall due
/// together show one "several at once" banner instead of one each.
#[cfg(target_os = "macos")]
#[test]
fn real_pings_post_spec_words() {
    let a = AgentProc::start(Some(NOW));
    let mut sub = SubConn::subscribe(&a.data());
    assert_eq!(a.request(&json!({"op": "ack", "id": 0}))["ok"], true);
    let f = a.fakes();
    let mut next_id = 100;
    // The posts after one `changed`, each acked as the app does, until
    // none comes for a second.
    let mut posts_after = |sub: &mut SubConn, req: i64| {
        assert_eq!(a.request(&json!({"op": "changed", "id": req}))["ok"], true);
        let mut got = Vec::new();
        let mut wait = Duration::from_secs(5);
        while let Some(ev) = sub.read_until(wait, |v| {
            v.get("event") == Some(&json!("post_notification"))
        }) {
            let n = ev["post_notification"].clone();
            sub.send(&json!({"op": "ack", "id": next_id, "notification_id": n["id"]}));
            next_id += 1;
            got.push(n);
            wait = Duration::from_secs(1);
        }
        got
    };
    let words = |n: &Value| {
        (
            n["title"].clone(),
            n["subtitle"].clone(),
            n["body"].clone(),
            n["category"].clone(),
            n["level"].clone(),
            n["sound"].clone(),
        )
    };

    let t = pending_bash(f, "perm.jsonl", "npm run migrate -- --env=staging");
    let perm = json!({"session_id": "s-perm", "cwd": "/home/u/billing", "state": "needs-you",
        "reason": "permission", "mission": "upgrade Stripe SDK", "updated_at": NOW - 600,
        "notified_at": NOW - 600, "started_at": NOW - 900, "transcript_path": t});
    plant(f, "sessions/s-perm.json", &perm.to_string());
    let posts = posts_after(&mut sub, 2);
    assert_eq!(posts.len(), 1, "{posts:?}");
    assert_eq!(posts[0]["id"], "wk.s-perm");
    assert_eq!(
        words(&posts[0]),
        (
            json!("billing wants to run a command"),
            json!("npm run migrate -- --env=staging"),
            json!("upgrade Stripe SDK · waiting 10m"),
            json!("WK_PERMISSION"),
            json!("active"),
            json!("Glass")
        )
    );
    assert_eq!(posts[0]["state"], "needs-you");

    let rem_at = NOW - 1800;
    let rem = json!({"session_id": "s-rem", "cwd": "/home/u/docs", "state": "needs-you",
        "reason": "question", "mission": "update API reference",
        "next": "approve the new endpoint table", "updated_at": rem_at,
        "turn_ended_at": rem_at, "started_at": rem_at - 600, "transcript_path": "/nonexistent"});
    plant(f, "sessions/s-rem.json", &rem.to_string());
    use wk_core::ledger::{self, Key};
    ledger::claim(&a.data(), "s-rem", rem_at, Key::Step(1), rem_at + 600).unwrap();
    ledger::settle(
        &a.data(),
        "s-rem",
        rem_at,
        Key::Step(1),
        rem_at + 600,
        "sent:desktop",
    )
    .unwrap();
    let posts = posts_after(&mut sub, 3);
    assert_eq!(posts.len(), 1, "{posts:?}");
    assert_eq!(posts[0]["id"], "wk.s-rem");
    // Wait began 11:02 UTC; the last step (90m) falls due at 12:32.
    assert_eq!(
        words(&posts[0]),
        (
            json!("docs is still waiting · 30m"),
            json!("update API reference"),
            json!("Last reminder at 12:32"),
            json!("WK_SESSION"),
            json!("passive"),
            Value::Null
        )
    );

    // Two sessions fall due in the same tick: one banner, not three.
    let infra = json!({"session_id": "s-infra", "cwd": "/home/u/infra", "state": "blocked",
        "mission": "rotate keys", "updated_at": NOW - 900, "turn_ended_at": NOW - 900,
        "started_at": NOW - 1200, "transcript_path": "/nonexistent"});
    let site = json!({"session_id": "s-site", "cwd": "/home/u/site", "state": "needs-you",
        "reason": "question", "mission": "fix the footer", "updated_at": NOW - 600,
        "turn_ended_at": NOW - 600, "started_at": NOW - 900, "transcript_path": "/nonexistent"});
    plant(f, "sessions/s-infra.json", &infra.to_string());
    plant(f, "sessions/s-site.json", &site.to_string());
    let posts = posts_after(&mut sub, 4);
    assert_eq!(posts.len(), 1, "{posts:?}");
    assert_eq!(posts[0]["id"], "wk.several");
    assert_eq!(posts[0]["sid"], Value::Null);
    assert_eq!(
        words(&posts[0]),
        (
            json!("2 sessions need you"),
            Value::Null,
            json!("infra 15m · site 10m"),
            json!("WK_INFO"),
            json!("active"),
            Value::Null
        )
    );
    // Each ping still counts as sent.
    for (sid, stamp) in [("s-infra", NOW - 900), ("s-site", NOW - 600)] {
        let r = ledger::records(&a.data(), sid, stamp, 0);
        assert_eq!(r[0].outcome.as_deref(), Some("sent:desktop"), "{sid}");
    }
    assert!(a.fakes().calls_of("osascript").is_empty());

    // Answering one of them withdraws its banner and the out-of-date summary.
    let mut answered = site.clone();
    answered["state"] = json!("working");
    answered["updated_at"] = json!(NOW);
    plant(f, "sessions/s-site.json", &answered.to_string());
    assert_eq!(a.request(&json!({"op": "changed", "id": 5}))["ok"], true);
    let mut gone = Vec::new();
    while gone.len() < 2 {
        let ev = sub
            .read_until(Duration::from_secs(3), |v| {
                v.get("event") == Some(&json!("withdraw_notification"))
            })
            .unwrap_or_else(|| panic!("withdrawn so far: {gone:?}"));
        gone.push(
            ev["withdraw_notification"]["id"]
                .as_str()
                .unwrap()
                .to_string(),
        );
    }
    gone.sort();
    assert_eq!(gone, ["wk.s-site", "wk.several"]);
}

#[test]
fn withdraw_notification_on_answer() {
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        session(f, "s-1", "needs-you", NOW - 30);
    });
    let mut sub = SubConn::subscribe(&a.data());
    assert_eq!(
        a.request(&json!({"op": "ack", "id": 0})),
        json!({"id": 0, "ok": true})
    );

    // Session transitions from needs-you to working -> withdraw_notification (§3).
    session(a.fakes(), "s-1", "working", NOW);
    let _ = a.request(&json!({"op": "changed", "id": 2}));
    let withdrawn = sub
        .read_until(Duration::from_secs(3), |v| {
            v.get("event") == Some(&json!("withdraw_notification"))
        })
        .expect("expected withdraw_notification");
    assert_eq!(
        withdrawn,
        json!({"event": "withdraw_notification", "withdraw_notification": {"id": "wk.s-1"}})
    );
}

#[test]
fn agent_demo_cli() {
    let owner = common::short_tempdir();
    let f = Fakes::new(owner.path());
    let ok = f.cmd(&["agent", "--demo", "needs-you"]).output().unwrap();
    assert_eq!(
        ok.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let expected_prog = if cfg!(target_os = "macos") {
        "osascript"
    } else {
        "notify-send"
    };
    assert_eq!(f.calls_of(expected_prog).len(), 1);

    let bad = f.cmd(&["agent", "--demo", "bogus"]).output().unwrap();
    assert_eq!(bad.status.code(), Some(1));
}

/// I-3: tmux expands `new-window -c` as a format, so a `#` in the folder
/// goes to tmux as `##`, its literal `#`.
#[test]
fn open_in_new_tab_tmux_folder_is_literal() {
    let folders = ["C#Tools", "#(x)"];
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        let tmp = f.data().parent().unwrap().to_path_buf();
        for (i, name) in folders.iter().enumerate() {
            let dir = tmp.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            plant(
                f,
                &format!("sessions/h-{i}.json"),
                &json!({
                    "session_id": format!("h-{i}"),
                    "cwd": dir,
                    "state": "ended",
                    "started_at": NOW - 7200
                })
                .to_string(),
            );
        }
        plant(
            f,
            "sessions/n-1.json",
            &json!({
                "session_id": "n-1",
                "cwd": "/home/u/n",
                "state": "working",
                "started_at": NOW - 60,
                "terminal": {"program": "tmux", "tmux_pane": "%5"}
            })
            .to_string(),
        );
    });
    let tmp = a.data().parent().unwrap().to_path_buf();
    let claude = a.fakes().fakebin().join("claude");
    for i in 0..folders.len() {
        assert_eq!(
            a.request(&json!({"op": "open_in_new_tab", "id": i, "sid": format!("h-{i}")})),
            json!({"id": i, "ok": true, "method": "tmux"})
        );
    }
    let (tmp, claude) = (tmp.display(), claude.display());
    assert_eq!(
        a.fakes().calls_of("tmux"),
        [
            format!("new-window -c {tmp}/C##Tools -- {claude} -r h-0"),
            format!("new-window -c {tmp}/##(x) -- {claude} -r h-1"),
        ]
    );
}

/// RF-7b: tmux keeps a `#` run before `[` as it is, and splits commands at an
/// argument that ends in `;`. Such a folder can't reach tmux literally, so the
/// op answers `unsupported`, with `check` too, and runs nothing.
#[test]
fn open_in_new_tab_tmux_refuses_unsafe_folders() {
    let folders = ["a#[b]", "x;"];
    let a = AgentProc::start_with(Some(NOW), true, |f| {
        let tmp = f.data().parent().unwrap().to_path_buf();
        for (i, name) in folders.iter().enumerate() {
            let dir = tmp.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            plant(
                f,
                &format!("sessions/h-{i}.json"),
                &json!({
                    "session_id": format!("h-{i}"),
                    "cwd": dir,
                    "state": "ended",
                    "started_at": NOW - 7200
                })
                .to_string(),
            );
        }
        plant(
            f,
            "sessions/n-1.json",
            &json!({
                "session_id": "n-1",
                "cwd": "/home/u/n",
                "state": "working",
                "started_at": NOW - 60,
                "terminal": {"program": "tmux", "tmux_pane": "%5"}
            })
            .to_string(),
        );
    });
    for (i, name) in folders.iter().enumerate() {
        for check in [true, false] {
            assert_eq!(
                a.request(&json!({
                    "op": "open_in_new_tab",
                    "id": i,
                    "sid": format!("h-{i}"),
                    "check": check
                })),
                json!({"id": i, "ok": false, "error": "unsupported"}),
                "{name} check={check}"
            );
        }
    }
    assert!(a.fakes().calls_of("tmux").is_empty());
}
