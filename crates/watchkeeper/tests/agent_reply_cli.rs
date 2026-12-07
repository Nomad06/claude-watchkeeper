//! Integration tests for M9 `reply` and `answer` socket ops, opt-in `reply=1` gate,
//! `via: "slack"` refusal, unsupported terminal fallback, atomic `.claude/settings.local.json`,
//! `dismiss_notification` broadcast, and strict privacy (no reply/reason text logged).
mod common;

use common::{AgentProc, Fakes};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

const NOW: i64 = 1_764_847_920;
const TODAY: &str = "2025-12-04";

fn plant(f: &Fakes, rel: &str, text: &str) {
    let p = f.data().join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    let tmp = p.with_extension("planting");
    std::fs::write(&tmp, text).unwrap();
    std::fs::rename(&tmp, &p).unwrap();
}

fn events(root: &Path, day: &str) -> Vec<Value> {
    std::fs::read_to_string(root.join(format!("events/{day}.jsonl")))
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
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

fn plant_tmux_session(f: &Fakes, sid: &str, cwd: &Path, permission: bool) {
    let transcript_path = if permission {
        let tp = f.data().join(format!("transcripts/{sid}.jsonl"));
        std::fs::create_dir_all(tp.parent().unwrap()).unwrap();
        let line = json!({
            "type": "assistant",
            "timestamp": "2025-12-04T11:31:00Z",
            "message": {
                "content": [{
                    "type": "tool_use",
                    "id": "toolu_1",
                    "name": "Bash",
                    "input": {"command": "npm run migrate -- --env=staging"}
                }]
            }
        });
        std::fs::write(&tp, format!("{line}\n")).unwrap();
        tp.to_string_lossy().into_owned()
    } else {
        "/nonexistent".to_string()
    };
    let doc = json!({
        "session_id": sid,
        "cwd": cwd.to_string_lossy(),
        "state": "needs-you",
        "reason": if permission { "permission" } else { "question" },
        "updated_at": NOW - 60,
        "turn_ended_at": NOW - 60,
        "started_at": NOW - 600,
        "mission": "ship migrations",
        "terminal": {
            "program": "tmux",
            "tty": "/dev/ttys004",
            "tmux_pane": "%9",
            "tmux_session": "dev:1"
        },
        "transcript_path": transcript_path
    });
    plant(f, &format!("sessions/{sid}.json"), &doc.to_string());
}

fn plant_ghostty_session(f: &Fakes, sid: &str, cwd: &Path) {
    let doc = json!({
        "session_id": sid,
        "cwd": cwd.to_string_lossy(),
        "state": "needs-you",
        "reason": "question",
        "updated_at": NOW - 60,
        "turn_ended_at": NOW - 60,
        "started_at": NOW - 600,
        "mission": "fix test",
        "terminal": {
            "program": "ghostty",
            "tty": "/dev/ttys007"
        },
        "transcript_path": "/nonexistent"
    });
    plant(f, &format!("sessions/{sid}.json"), &doc.to_string());
}

#[test]
fn reply_is_gated_behind_setting_and_supported_terminal() {
    let agent = AgentProc::start_with(Some(NOW), true, |f| {
        f.script("tmux", "echo /dev/ttys004");
        let work = f.home().join("proj-a");
        std::fs::create_dir_all(&work).unwrap();
        plant_tmux_session(f, "s-tmux", &work, true);
        plant_ghostty_session(f, "s-ghostty", &work);
        f.set_agents(&json!([
            {"sessionId": "s-tmux", "id": "stmx", "name": "proj-a", "cwd": work.to_string_lossy(), "status": "waiting"},
            {"sessionId": "s-ghostty", "id": "sgho", "name": "proj-a", "cwd": work.to_string_lossy(), "status": "waiting"}
        ]));
    });

    // Default reply=0: capabilities false, ops return unsupported, tmux not called.
    let snap0 = agent.request(&json!({"op": "snapshot", "id": 1}));
    let tmux_row0 = snap0["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["sid"] == "s-tmux")
        .unwrap();
    assert_eq!(tmux_row0["capabilities"]["reply"], false);
    assert_eq!(tmux_row0["capabilities"]["answer"], false);

    let r0 = agent.request(&json!({
        "op": "reply", "id": 2, "sid": "s-tmux", "text": "yes", "via": "tui"
    }));
    assert_eq!(r0["ok"], false);
    assert_eq!(r0["error"], "unsupported");

    let a0 = agent.request(&json!({
        "op": "answer", "id": 3, "sid": "s-tmux", "choice": "allow_once", "via": "tui"
    }));
    assert_eq!(a0["ok"], false);
    assert_eq!(a0["error"], "unsupported");
    assert!(agent.fakes().calls_of("tmux").is_empty());

    // Turn on reply=1.
    let set = agent.request(&json!({"op": "config_set", "id": 4, "key": "reply", "value": "1"}));
    assert_eq!(set["ok"], true);

    let snap1 = agent.request(&json!({"op": "snapshot", "id": 5}));
    let rows1 = snap1["sessions"].as_array().unwrap();
    let tmux_row1 = rows1.iter().find(|s| s["sid"] == "s-tmux").unwrap();
    assert_eq!(tmux_row1["capabilities"]["reply"], true);
    assert_eq!(tmux_row1["capabilities"]["answer"], true);
    assert_eq!(
        tmux_row1["permission"]["always_rule"],
        "Bash(npm run migrate:*)"
    );
    assert_eq!(
        tmux_row1["permission"]["rule_file"],
        ".claude/settings.local.json"
    );

    let ghostty_row1 = rows1.iter().find(|s| s["sid"] == "s-ghostty").unwrap();
    assert_eq!(ghostty_row1["capabilities"]["reply"], false);
    assert_eq!(ghostty_row1["capabilities"]["answer"], false);

    // Ghostty stays unsupported even with reply=1.
    let rg = agent.request(&json!({
        "op": "reply", "id": 6, "sid": "s-ghostty", "text": "hello", "via": "tui"
    }));
    assert_eq!(rg["ok"], false);
    assert_eq!(rg["error"], "unsupported");

    // Slack callers may never invoke reply or answer.
    let rs = agent.request(&json!({
        "op": "reply", "id": 7, "sid": "s-tmux", "text": "yes", "via": "slack"
    }));
    assert_eq!(rs["ok"], false);
    assert_eq!(rs["error"], "unsupported");

    let ans = agent.request(&json!({
        "op": "answer", "id": 8, "sid": "s-tmux", "choice": "allow_once", "via": "slack"
    }));
    assert_eq!(ans["ok"], false);
    assert_eq!(ans["error"], "unsupported");
    assert!(agent.fakes().calls_of("tmux").is_empty());
}

#[test]
fn reply_and_answer_inject_literal_tmux_write_rules_dismiss_and_redact_text() {
    let secret_reply = "USE_SECRET_TOKEN_123";
    let secret_reason = "NEVER_LOG_THIS_DENY_REASON";
    let agent = AgentProc::start_with(Some(NOW), true, |f| {
        f.script(
            "tmux",
            "if [ \"$1\" = \"display-message\" ]; then echo /dev/ttys004; fi",
        );
        std::fs::write(f.data().join("config"), "reply=1\n").unwrap();
        let proj = f.home().join("proj-b");
        let dot = proj.join(".claude");
        std::fs::create_dir_all(&dot).unwrap();
        std::fs::write(
            dot.join("settings.local.json"),
            r#"{"env":{"EXISTING":"kept"}}"#,
        )
        .unwrap();
        plant_tmux_session(f, "s-perm", &proj, true);
        plant_tmux_session(f, "s-wait", &proj, false);
        f.set_agents(&json!([
            {"sessionId": "s-perm", "id": "sprm", "name": "proj-b", "cwd": proj.to_string_lossy(), "status": "waiting"},
            {"sessionId": "s-wait", "id": "swat", "name": "proj-b", "cwd": proj.to_string_lossy(), "status": "waiting"}
        ]));
    });

    // Subscribe so we observe automatic dismiss_notification broadcasts.
    let mut sub = UnixStream::connect(wk_core::client::sock_path(&agent.data())).unwrap();
    sub.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    writeln!(sub, r#"{{"op":"subscribe","id":100}}"#).unwrap();
    sub.flush().unwrap();
    let mut sub_reader = BufReader::new(sub);
    let mut line = String::new();
    sub_reader.read_line(&mut line).unwrap();
    let sub_ack: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(sub_ack["ok"], true);

    // 1. Send reply to waiting session.
    let r = agent.request(&json!({
        "op": "reply",
        "id": 10,
        "sid": "s-wait",
        "text": secret_reply,
        "via": "tui"
    }));
    assert_eq!(r, json!({"id": 10, "ok": true, "method": "tmux"}));

    // Read subscriber events until dismiss_notification for wk.s-wait arrives.
    let mut got_dismiss_wait = false;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && !got_dismiss_wait {
        let mut ev_line = String::new();
        if sub_reader.read_line(&mut ev_line).unwrap_or(0) == 0 {
            break;
        }
        if let Ok(v) = serde_json::from_str::<Value>(&ev_line) {
            if v["event"] == "dismiss_notification" && v["id"] == "wk.s-wait" {
                got_dismiss_wait = true;
            }
        }
    }
    assert!(
        got_dismiss_wait,
        "expected dismiss_notification for wk.s-wait"
    );

    let tmux_calls = agent.fakes().calls_of("tmux");
    assert_eq!(
        tmux_calls,
        vec![
            "display-message -p -t %9 #{pane_tty}".to_string(),
            format!("send-keys -t %9 -l -- {secret_reply}"),
            "send-keys -t %9 Enter".to_string(),
        ]
    );

    // 2. Send always_allow answer to permission session -> writes .claude/settings.local.json + injects "1".
    let aa = agent.request(&json!({
        "op": "answer",
        "id": 11,
        "sid": "s-perm",
        "choice": "always_allow",
        "via": "app"
    }));
    assert_eq!(
        aa,
        json!({
            "id": 11,
            "ok": true,
            "method": "tmux",
            "rule": "Bash(npm run migrate:*)",
            "rule_file": ".claude/settings.local.json"
        })
    );
    let settings_local: Value = serde_json::from_str(
        &std::fs::read_to_string(
            agent
                .fakes()
                .home()
                .join("proj-b/.claude/settings.local.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(settings_local["env"]["EXISTING"], "kept");
    assert_eq!(
        settings_local["permissions"]["allow"],
        json!(["Bash(npm run migrate:*)"])
    );

    // 3. Send deny with reason -> injects "3" + Enter then sanitized reason + Enter.
    let dn = agent.request(&json!({
        "op": "answer",
        "id": 12,
        "sid": "s-perm",
        "choice": "deny",
        "reason": secret_reason,
        "via": "banner"
    }));
    assert_eq!(dn, json!({"id": 12, "ok": true, "method": "tmux"}));

    // Events file must contain reply_sent and prompt_answered with NO reply/reason text.
    assert!(wait_until(Duration::from_secs(2), || {
        events(&agent.data(), TODAY)
            .iter()
            .filter(|e| matches!(e["kind"].as_str(), Some("reply_sent" | "prompt_answered")))
            .count()
            == 3
    }));
    let raw_events =
        std::fs::read_to_string(agent.data().join(format!("events/{TODAY}.jsonl"))).unwrap();
    assert!(
        !raw_events.contains(secret_reply),
        "reply text must NEVER be logged: {raw_events}"
    );
    assert!(
        !raw_events.contains(secret_reason),
        "deny reason must NEVER be logged: {raw_events}"
    );
    let evs = events(&agent.data(), TODAY);
    let r_ev = evs.iter().find(|e| e["kind"] == "reply_sent").unwrap();
    assert_eq!(r_ev["sid"], "s-wait");
    assert_eq!(r_ev["via"], "tui");
    let choices: Vec<&str> = evs
        .iter()
        .filter(|e| e["kind"] == "prompt_answered")
        .filter_map(|e| e["choice"].as_str())
        .collect();
    assert_eq!(choices, vec!["always_allow", "deny"]);
}
