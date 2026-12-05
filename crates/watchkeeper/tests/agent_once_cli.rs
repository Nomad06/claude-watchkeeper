//! `watchkeeper agent --once`: one tick of the agent, every run behind the
//! test guard (`Fakes`): a temp data folder, a temp `HOME`, file secrets and
//! recording fakes for every sender.
mod common;

use common::{tempdir, Fakes, TempDir};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const S0: i64 = 1_000_000;
const URL: &str = "https://hooks.slack.com/services/T000/B000/secretTOKEN";

/// A guarded folder with `state/agent_since` at 0, so the first tick's
/// baseline doesn't hide the test's sessions.
fn setup(config: &str) -> (TempDir, Fakes) {
    let t = tempdir();
    let f = Fakes::new(t.path());
    plant(&f, "state/agent_since", "0\n");
    plant(&f, "config", config);
    (t, f)
}

fn plant(f: &Fakes, rel: &str, text: &str) {
    let p = f.data().join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// A session file as the hook leaves it after a `Stop` at `S0`, waiting on a question.
fn session(f: &Fakes, sid: &str, extra: Value) {
    let mut v = json!({"session_id": sid, "cwd": "/home/u/api", "state": "needs-you",
        "reason": "question", "updated_at": S0, "turn_ended_at": S0, "started_at": S0 - 600,
        "mission": "fix flaky test", "next": "choose A or B", "transcript_path": "/nonexistent"});
    for (k, x) in extra.as_object().unwrap() {
        v[k] = x.clone();
    }
    plant(f, &format!("sessions/{sid}.json"), &v.to_string());
}

/// One tick at `now`; the printed signals.
fn once(f: &Fakes, now: i64) -> Value {
    let o = f
        .cmd(&["agent", "--once"])
        .env("WATCHKEEPER_NOW", now.to_string())
        .output()
        .unwrap();
    let text = String::from_utf8(o.stdout).unwrap();
    assert_eq!(
        o.status.code(),
        Some(0),
        "{text}{}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert_eq!(text.lines().count(), 1, "{text}");
    serde_json::from_str(&text).unwrap()
}

fn wipe_ledger(f: &Fakes) {
    let _ = std::fs::remove_dir_all(f.data().join("state/pings"));
}

fn files_in(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// Every event line of every day, in file order.
fn events(f: &Fakes) -> Vec<Value> {
    files_in(&f.data().join("events"))
        .iter()
        .flat_map(|p| {
            std::fs::read_to_string(p)
                .unwrap()
                .lines()
                .map(|l| serde_json::from_str::<Value>(l).unwrap())
                .collect::<Vec<_>>()
        })
        .collect()
}

fn of_kind(f: &Fakes, kind: &str) -> Vec<Value> {
    events(f)
        .into_iter()
        .filter(|e| e["kind"] == kind)
        .collect()
}

/// `(sid, level, at)` of the ping rows in `signals.scheduled`.
fn pings(sig: &Value) -> Vec<(String, u64, i64)> {
    sig["scheduled"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["kind"] == "ping")
        .map(|s| {
            (
                s["sid"].as_str().unwrap().to_string(),
                s["level"].as_u64().unwrap(),
                s["at"].as_i64().unwrap(),
            )
        })
        .collect()
}

fn keys(v: &Value) -> Vec<&str> {
    v.as_object().unwrap().keys().map(String::as_str).collect()
}

#[test]
fn junk_agent_since_recovers() {
    // Ruling R2-23: a damaged `agent_since` is a first start again, not silence.
    let (_t, f) = setup("notify=desktop\n");
    plant(&f, "state/agent_since", "");
    session(&f, "s-1", json!({}));
    let t = S0 + 600;
    once(&f, t);
    assert_eq!(f.sends(), 0, "the old stamp is dropped once");
    assert_eq!(
        std::fs::read_to_string(f.data().join("state/agent_since")).unwrap(),
        format!("{t}\n")
    );
    session(
        &f,
        "s-1",
        json!({"updated_at": t + 60, "turn_ended_at": t + 60}),
    );
    let t2 = t + 60 + 600;
    once(&f, t2);
    assert_eq!(f.sends(), 1);
    let sent = of_kind(&f, "ping_sent");
    assert_eq!(
        (sent.len(), &sent[0]["stamp"], &sent[0]["level"]),
        (1, &json!(t + 60), &json!(1))
    );
}

#[test]
fn once_twice_sends_once() {
    let (_t, f) = setup("notify=desktop\n");
    session(&f, "s-1", json!({}));
    once(&f, S0 + 600);
    once(&f, S0 + 600);
    assert_eq!(f.sends(), 1);
    assert_eq!(of_kind(&f, "ping_sent").len(), 1);

    let (_t, f) = setup("notify=desktop\nlogbook_after=1\n");
    session(&f, "s-1", json!({}));
    once(&f, S0 + 60);
    once(&f, S0 + 60);
    let lb = of_kind(&f, "logbook");
    assert_eq!(lb.len(), 1);
    assert_eq!(
        (&lb[0]["sid"], &lb[0]["stamp"], &lb[0]["reason"]),
        (&json!("s-1"), &json!(S0), &json!("idle"))
    );
    let days = files_in(&f.data().join("logbook/data"));
    assert_eq!(days.len(), 1);
    assert_eq!(files_in(&days[0]).len(), 1);
    assert_eq!(f.sends(), 0);
}

#[test]
fn wiped_ledger_never_resends() {
    let (_t, f) = setup("notify=desktop\n");
    session(&f, "s-1", json!({}));
    once(&f, S0 + 600);
    assert_eq!(f.sends(), 1);
    wipe_ledger(&f);
    once(&f, S0 + 600);
    assert_eq!(f.sends(), 1);
    once(&f, S0 + 1800);
    assert_eq!(f.sends(), 2);
    let levels: Vec<Value> = of_kind(&f, "ping_sent")
        .iter()
        .map(|e| e["level"].clone())
        .collect();
    assert_eq!(levels, [json!(1), json!(2)]);

    // The events alone, with the ledger wiped before every run.
    let (_t, f) = setup("notify=desktop\n");
    session(&f, "s-1", json!({}));
    for (now, want) in [
        (S0 + 600, 1),
        (S0 + 600, 1),
        (S0 + 1800, 2),
        (S0 + 1800, 2),
        (S0 + 5400, 3),
        (S0 + 5400, 3),
    ] {
        wipe_ledger(&f);
        once(&f, now);
        assert_eq!(f.sends(), want, "at {now}");
    }
}

#[test]
fn wiped_ledger_across_a_quiet_weekend() {
    // Friday 2025-12-05 23:55 UTC; quiet all Saturday and Sunday.
    let stamp: i64 = 1_764_978_900;
    let (_t, f) = setup("notify=desktop\nquiet_all_day=sat,sun\n");
    session(
        &f,
        "s-1",
        json!({"updated_at": stamp, "turn_ended_at": stamp, "started_at": stamp - 600}),
    );
    // Saturday 00:05, 00:25 and 01:25: each step is skipped for quiet.
    for now in [1_764_979_500, 1_764_980_700, 1_764_984_300] {
        once(&f, now);
    }
    assert_eq!(f.sends(), 0);
    let sat = f.data().join("events/2025-12-06.jsonl");
    let skipped: Vec<Value> = std::fs::read_to_string(&sat)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .filter(|e| e["kind"] == "ping_skipped")
        .collect();
    let got: Vec<(i64, &str)> = skipped
        .iter()
        .map(|e| (e["level"].as_i64().unwrap(), e["why"].as_str().unwrap()))
        .collect();
    assert_eq!(
        got,
        [(1, "quiet_hours"), (2, "quiet_hours"), (3, "quiet_hours")]
    );

    // Monday 2025-12-08 00:00, ledger gone: only the catch-up goes out.
    let monday = 1_765_152_000;
    wipe_ledger(&f);
    let sig = once(&f, monday);
    assert_eq!(f.sends(), 1);
    let sent = of_kind(&f, "ping_sent");
    assert_eq!(sent.len(), 1);
    assert_eq!(
        (&sent[0]["level"], &sent[0]["catch_up"], &sent[0]["at"]),
        (&json!(3), &json!(true), &json!(monday))
    );
    assert!(pings(&sig).is_empty());

    wipe_ledger(&f);
    once(&f, monday);
    assert_eq!(f.sends(), 1);
}

#[test]
fn once_never_polls() {
    let (_t, f) = setup("notify=desktop\n");
    f.set_agents(
        &json!([{"pid": 1, "cwd": "/home/u/api", "sessionId": "s-1", "status": "waiting"}]),
    );
    session(&f, "s-1", json!({}));
    once(&f, S0 + 600);
    assert_eq!(f.sends(), 1);
    assert!(!f.calls().join("claude").exists());
    assert!(!f.data().join("state/status.cache").exists());
}

#[test]
fn fired_step_shows_next() {
    let (_t, f) = setup("notify=desktop\n");
    session(&f, "s-1", json!({}));
    let sig = once(&f, S0 + 600);
    assert_eq!(f.sends(), 1);
    assert_eq!(pings(&sig), [("s-1".to_string(), 2, S0 + 1800)]);
    let sent = of_kind(&f, "ping_sent");
    assert_eq!(sent[0]["level"], 1);
    // Announced once each: level 1 when it fired late, so only level 2.
    let announced: Vec<Value> = of_kind(&f, "ping_scheduled")
        .iter()
        .map(|e| e["level"].clone())
        .collect();
    assert_eq!(announced, [json!(2)]);
    once(&f, S0 + 700);
    assert_eq!(of_kind(&f, "ping_scheduled").len(), 1);
}

#[test]
fn fallback_claim_respected() {
    for content in [format!("{} bash\n", S0 + 600), format!("{}\n", S0 + 600)] {
        let (_t, f) = setup("notify=desktop\n");
        session(&f, "s-1", json!({}));
        plant(&f, &format!("state/pings/s-1@{S0}@n1"), &content);
        let sig = once(&f, S0 + 700);
        assert_eq!(f.sends(), 0, "{content}");
        assert_eq!(
            pings(&sig),
            [("s-1".to_string(), 2, S0 + 1800)],
            "{content}"
        );
        once(&f, S0 + 700);
        assert_eq!(f.sends(), 0, "{content}");
    }
}

#[test]
fn first_start_no_burst() {
    let t = tempdir();
    let f = Fakes::new(t.path());
    plant(&f, "config", "notify=desktop\nlogbook_after=1\n");
    session(&f, "s-1", json!({}));
    let sig = once(&f, S0 + 7200);
    let since = std::fs::read_to_string(f.data().join("state/agent_since")).unwrap();
    assert_eq!(since.trim(), (S0 + 7200).to_string());
    assert_eq!(f.sends(), 0);
    assert!(events(&f).is_empty());
    assert!(files_in(&f.data().join("logbook")).is_empty());
    assert_eq!(sig["scheduled"], json!([]));
    // A second run keeps the first baseline.
    once(&f, S0 + 9000);
    let again = std::fs::read_to_string(f.data().join("state/agent_since")).unwrap();
    assert_eq!(again, since);
}

/// Every file under `dir`, at any depth.
fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for p in files_in(dir) {
        if p.is_dir() {
            walk(&p, out);
        } else {
            out.push(p);
        }
    }
}

#[test]
fn events_hold_no_session_text() {
    let (t, f) = setup("notify=desktop\nlogbook_summary=ai\nlogbook_after=1\n");
    let transcript = t.path().join("transcript.jsonl");
    std::fs::write(
        &transcript,
        "{\"type\":\"user\",\"message\":{\"content\":\"transcript-words-alpha\"}}\n{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"transcript-words-beta\"}]}}\n",
    )
    .unwrap();
    session(
        &f,
        "s-1",
        json!({"mission": "mission-words-gamma", "next": "next-words-delta",
               "mission_guess": "guess-words-epsilon", "transcript_path": transcript}),
    );
    once(&f, S0 + 600);
    assert_eq!(f.sends(), 1);
    let calls = std::fs::read_to_string(f.calls().join("claude")).unwrap();
    assert!(
        calls.starts_with("-p --model haiku --no-session-persistence"),
        "{calls}"
    );
    let mut data = Vec::new();
    walk(&f.data().join("logbook/data"), &mut data);
    assert_eq!(data.len(), 1);
    assert!(std::fs::read_to_string(&data[0])
        .unwrap()
        .contains("Goal: g"));

    let mut files = Vec::new();
    walk(&f.data().join("events"), &mut files);
    walk(&f.data().join("state"), &mut files);
    assert!(files.len() >= 3, "{files:?}");
    for p in files {
        let text = String::from_utf8_lossy(&std::fs::read(&p).unwrap()).into_owned();
        for word in [
            "transcript-words",
            "mission-words",
            "next-words",
            "guess-words",
            "Goal: g",
        ] {
            assert!(!text.contains(word), "{word} in {}", p.display());
        }
    }
}

#[test]
fn signals_shape() {
    let (_t, f) = setup("notify=desktop,slack\n");
    plant(&f, "secrets/slack-webhook", &format!("{URL}\n"));
    session(&f, "s-1", json!({}));
    let sig = once(&f, S0 + 600);
    assert_eq!(
        keys(&sig),
        [
            "paused_until",
            "quiet_until",
            "sent_today",
            "daily_max",
            "channels",
            "slack",
            "last_test_at",
            "scheduled",
            "sent",
            "quiet_catchup"
        ]
    );
    assert_eq!(
        keys(&sig["slack"]),
        ["mode", "connected", "stored_in", "channel_name"]
    );
    assert_eq!(
        sig["slack"],
        json!({"mode": "webhook", "connected": true, "stored_in": "file", "channel_name": null})
    );
    let label = if cfg!(target_os = "macos") {
        "Mac"
    } else {
        "Desktop"
    };
    assert_eq!(
        sig["channels"],
        json!([{"id": "desktop", "label": label, "on": true}, {"id": "slack", "label": "Slack", "on": true}])
    );
    assert_eq!(
        (&sig["sent_today"], &sig["daily_max"]),
        (&json!(1), &json!(20))
    );
    let row = &sig["scheduled"][0];
    assert_eq!(
        keys(row),
        ["at", "sid", "folder", "kind", "level", "minutes", "why"]
    );
    let sent = &sig["sent"][0];
    assert_eq!(
        keys(sent),
        [
            "at",
            "sid",
            "folder",
            "state",
            "wait",
            "channels",
            "answered_at",
            "is_test"
        ]
    );
    assert_eq!(
        *sent,
        json!({"at": S0 + 600, "sid": "s-1", "folder": "api", "state": "needs-you", "wait": 600,
               "channels": ["desktop", "slack"], "answered_at": null, "is_test": false})
    );
    assert!(f.calls().join("curl").exists());

    // No link: not connected, and nothing says where it is kept.
    let (_t, f) = setup("notify=desktop\n");
    let sig = once(&f, S0);
    assert_eq!(
        sig["slack"],
        json!({"mode": "webhook", "connected": false, "stored_in": null, "channel_name": null})
    );
    assert_eq!(sig["channels"][1]["on"], false);
}

#[test]
fn unsafe_ids_are_skipped_like_dispatch_sh() {
    // Ruling R2-22: the bash `safe_id` allowlist; the session next to it still pings.
    let (_t, f) = setup("notify=desktop\n");
    session(&f, "bad id", json!({"state": "ended"}));
    session(&f, "s-1", json!({}));
    let sig = once(&f, S0 + 600);
    assert_eq!(f.sends(), 1);
    assert!(
        events(&f).iter().all(|e| e["sid"] == "s-1"),
        "{:?}",
        events(&f)
    );
    assert!(sig["scheduled"]
        .as_array()
        .unwrap()
        .iter()
        .all(|r| r["sid"] == "s-1"));
    assert!(!f.data().join("logbook").exists());
}

#[test]
fn disabled_does_nothing() {
    let (_t, f) = setup("notify=desktop\n");
    plant(&f, "disabled", "");
    session(&f, "s-1", json!({}));
    let sig = once(&f, S0 + 600);
    assert_eq!(f.sends(), 0);
    assert_eq!(sig["scheduled"], json!([]));
    assert!(of_kind(&f, "ping_skipped").is_empty());
}
