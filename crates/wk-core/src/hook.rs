//! Hook state transitions: a port of the jq program in `scripts/watchkeeper.sh`.

use crate::footer::{clip, field, state_of};
use serde_json::{Map, Value};

/// A session id is safe as a file name: not empty, no `/`, no leading `.`.
pub fn safe_sid(s: &str) -> bool {
    !s.is_empty() && !s.contains('/') && !s.starts_with('.')
}

/// jq truthiness: everything except null and false.
fn truthy(v: &Value) -> bool {
    !matches!(v, Value::Null | Value::Bool(false))
}

/// jq `a // b` for optional lookups: right side when the left is missing, null or false.
fn alt(a: Option<&Value>, b: Option<&Value>) -> Value {
    match a {
        Some(v) if truthy(v) => v.clone(),
        _ => b.cloned().unwrap_or(Value::Null),
    }
}

fn clip_value(v: Value, n: usize) -> Value {
    match v {
        Value::String(s) => Value::String(clip(&s, n)),
        other => other,
    }
}

fn s(v: &str) -> Value {
    Value::String(v.to_string())
}

/// Apply one hook event to the old session object and return the new one.
pub fn apply(old: &Map<String, Value>, input: &Value, event: &str, now: i64) -> Map<String, Value> {
    let get = |k: &str| input.get(k);

    let mut b = old.clone();
    b.insert(
        "session_id".into(),
        get("session_id").cloned().unwrap_or(Value::Null),
    );
    b.insert("cwd".into(), alt(get("cwd"), old.get("cwd")));
    b.insert(
        "transcript_path".into(),
        alt(get("transcript_path"), old.get("transcript_path")),
    );
    b.insert("updated_at".into(), now.into());

    match event {
        "SessionStart" => {
            b.insert("state".into(), alt(old.get("state"), Some(&s("idle"))));
            b.insert(
                "started_at".into(),
                alt(old.get("started_at"), Some(&now.into())),
            );
            b.insert(
                "source".into(),
                get("source").cloned().unwrap_or(Value::Null),
            );
            b.shift_remove("reason");
            b
        }
        "UserPromptSubmit" => {
            b.insert("state".into(), s("working"));
            b.insert("turn_started_at".into(), now.into());
            if !old.get("mission_guess").is_some_and(|v| !v.is_null()) {
                let p = get("prompt").cloned().unwrap_or(Value::Null);
                b.insert("mission_guess".into(), clip_value(p, 60));
            }
            b.shift_remove("reason");
            b
        }
        "Notification" => {
            let ntype = get("notification_type").and_then(Value::as_str);
            let msg = get("message").and_then(Value::as_str).unwrap_or("");
            if ntype == Some("permission_prompt") || msg.to_ascii_lowercase().contains("permission")
            {
                b.insert("state".into(), s("needs-you"));
                b.insert("reason".into(), s("permission"));
                b.insert("notified_at".into(), now.into());
                b
            } else {
                old.clone()
            }
        }
        "PostToolUse" => {
            if old.get("reason").and_then(Value::as_str) == Some("permission") {
                b.insert("state".into(), s("working"));
                b.shift_remove("reason");
                b
            } else {
                old.clone()
            }
        }
        "Stop" => {
            let msg = get("last_assistant_message")
                .and_then(Value::as_str)
                .unwrap_or("");
            let st = state_of(msg);
            b.insert("turn_ended_at".into(), now.into());
            b.insert("footer".into(), st.is_some().into());
            if let Some(m) = field(msg, "mission") {
                b.insert("mission".into(), Value::String(clip(&m, 60)));
            }
            if let Some(n) = field(msg, "next") {
                b.insert("next".into(), Value::String(n));
            }
            let state = st.filter(|x| *x != "unknown").unwrap_or("idle");
            b.insert("state".into(), s(state));
            b.shift_remove("reason");
            b
        }
        "SessionEnd" => {
            b.insert("state".into(), s("ended"));
            b.insert(
                "ended_reason".into(),
                get("reason").cloned().unwrap_or(Value::Null),
            );
            b.shift_remove("reason");
            b
        }
        _ => old.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn keys(m: &Map<String, Value>) -> Vec<&str> {
        m.keys().map(String::as_str).collect()
    }

    fn start() -> Map<String, Value> {
        apply(
            &Map::new(),
            &json!({"session_id":"s-1","cwd":"/tmp/demo-project","transcript_path":"/dev/null","source":"startup"}),
            "SessionStart",
            100,
        )
    }

    #[test]
    fn permission_then_tool_ran() {
        let s = apply(
            &Map::new(),
            &json!({"session_id":"s-1","cwd":"/tmp/demo-project"}),
            "SessionStart",
            100,
        );
        assert_eq!(s["state"], "idle");
        assert_eq!(s["started_at"], 100);
        let s = apply(
            &s,
            &json!({"session_id":"s-1","message":"Claude needs your permission to use Bash","notification_type":"permission_prompt"}),
            "Notification",
            110,
        );
        assert_eq!(
            (s["state"].as_str(), s["reason"].as_str()),
            (Some("needs-you"), Some("permission"))
        );
        assert_eq!(s["notified_at"], 110);
        let s = apply(
            &s,
            &json!({"session_id":"s-1","tool_name":"Bash"}),
            "PostToolUse",
            120,
        );
        assert_eq!(s["state"], "working");
        assert!(s.get("reason").is_none());
        let same = apply(
            &s,
            &json!({"session_id":"s-1","notification_type":"idle_prompt","message":"waiting"}),
            "Notification",
            130,
        );
        assert_eq!(same, s);
    }

    #[test]
    fn permission_by_message_text_case_insensitive() {
        let s = apply(
            &start(),
            &json!({"message":"Needs PERMISSION"}),
            "Notification",
            5,
        );
        assert_eq!(s["state"], "needs-you");
    }

    #[test]
    fn tool_hook_noop_when_nothing_waits() {
        let s = start();
        assert_eq!(apply(&s, &json!({"tool_name":"Read"}), "PostToolUse", 9), s);
    }

    #[test]
    fn unsafe_ids() {
        for id in ["", "../escape", ".x", "a/b"] {
            assert!(!safe_sid(id));
        }
        assert!(safe_sid("7c2e91f0-4b1d"));
    }

    #[test]
    fn mission_guess_first_prompt_only() {
        let s = apply(
            &start(),
            &json!({"prompt":"Fix the   login\nredirect bug"}),
            "UserPromptSubmit",
            200,
        );
        assert_eq!(s["state"], "working");
        assert_eq!(s["turn_started_at"], 200);
        assert_eq!(s["mission_guess"], "Fix the login redirect bug");
        let s = apply(
            &s,
            &json!({"prompt":"second prompt"}),
            "UserPromptSubmit",
            210,
        );
        assert_eq!(s["mission_guess"], "Fix the login redirect bug");
    }

    #[test]
    fn mission_guess_clipped_to_60() {
        let p = "x".repeat(100);
        let s = apply(&start(), &json!({ "prompt": p }), "UserPromptSubmit", 1);
        assert_eq!(s["mission_guess"].as_str().unwrap().chars().count(), 60);
    }

    #[test]
    fn prompt_missing_sets_null_then_later_fills() {
        let s = apply(&start(), &json!({}), "UserPromptSubmit", 1);
        assert_eq!(s["mission_guess"], Value::Null);
        let s = apply(&s, &json!({"prompt":"later"}), "UserPromptSubmit", 2);
        assert_eq!(s["mission_guess"], "later");
    }

    #[test]
    fn stop_footer_last_wins() {
        let msg = "Done.\n\nExample in text: ⟦state: done⟧\n⟦mission: fix login redirect⟧ ⟦state: Needs-you (pick one)⟧ ⟦next: choose option A or B⟧";
        let s = apply(
            &start(),
            &json!({"last_assistant_message": msg}),
            "Stop",
            300,
        );
        assert_eq!(s["state"], "needs-you");
        assert_eq!(s["mission"], "fix login redirect");
        assert_eq!(s["next"], "choose option A or B");
        assert_eq!(s["footer"], true);
        assert_eq!(s["turn_ended_at"], 300);
    }

    #[test]
    fn stop_without_footer_is_idle_and_keeps_mission() {
        let s = apply(
            &start(),
            &json!({"last_assistant_message":"⟦mission: m1⟧ ⟦state: done⟧"}),
            "Stop",
            1,
        );
        let s = apply(&s, &json!({"last_assistant_message":"ok"}), "Stop", 2);
        assert_eq!(s["state"], "idle");
        assert_eq!(s["footer"], false);
        assert_eq!(s["mission"], "m1");
        let s = apply(&s, &json!({}), "Stop", 3);
        assert_eq!(s["state"], "idle");
    }

    #[test]
    fn stop_unknown_state_is_idle_but_footer_true() {
        let s = apply(
            &start(),
            &json!({"last_assistant_message":"⟦state: weird⟧"}),
            "Stop",
            1,
        );
        assert_eq!(
            (s["state"].as_str(), s["footer"].as_bool()),
            (Some("idle"), Some(true))
        );
    }

    #[test]
    fn stop_empty_mission_is_set() {
        let s = apply(
            &start(),
            &json!({"last_assistant_message":"⟦mission: ⟧ ⟦state: done⟧"}),
            "Stop",
            1,
        );
        assert_eq!(s["mission"], "");
    }

    #[test]
    fn session_end() {
        let s = apply(
            &start(),
            &json!({"reason":"prompt_input_exit"}),
            "SessionEnd",
            1,
        );
        assert_eq!(s["state"], "ended");
        assert_eq!(s["ended_reason"], "prompt_input_exit");
        let s = apply(&start(), &json!({}), "SessionEnd", 1);
        assert_eq!(s["ended_reason"], Value::Null);
    }

    #[test]
    fn unknown_event_returns_old() {
        let s = start();
        assert_eq!(
            apply(&s, &json!({"session_id":"s-1"}), "PreCompact", 999),
            s
        );
    }

    #[test]
    fn key_order_kept_after_reason_removed() {
        // `reason` is followed by two more keys, so swap_remove would reorder them.
        let mut old = Map::new();
        for (k, v) in [
            ("session_id", json!("s-1")),
            ("reason", json!("permission")),
            ("state", json!("needs-you")),
            ("notified_at", json!(1)),
        ] {
            old.insert(k.into(), v);
        }
        let s = apply(&old, &json!({"session_id":"s-1"}), "PostToolUse", 3);
        assert_eq!(
            keys(&s),
            [
                "session_id",
                "state",
                "notified_at",
                "cwd",
                "transcript_path",
                "updated_at"
            ]
        );
        assert_eq!(
            keys(&start()),
            [
                "session_id",
                "cwd",
                "transcript_path",
                "updated_at",
                "state",
                "started_at",
                "source"
            ]
        );
    }

    #[test]
    fn session_start_keeps_started_at_and_state() {
        let mut old = Map::new();
        old.insert("state".into(), json!("working"));
        old.insert("started_at".into(), json!(5));
        old.insert("cwd".into(), json!("/old"));
        let s = apply(&old, &json!({"session_id":"s-1"}), "SessionStart", 100);
        assert_eq!(s["started_at"], 5);
        assert_eq!(s["state"], "working");
        assert_eq!(s["cwd"], "/old");
        assert_eq!(s["source"], Value::Null);
    }
}
