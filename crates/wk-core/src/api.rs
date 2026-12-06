//! The agent's JSON shapes: `signals` (IMPLEMENTATION.md §3) and a session
//! with the agent's `logbook_due_at` and `pings` (spec states-and-data §4).

use crate::schedule::{Chain, Scheduled};
use crate::sessions::Session;
use crate::steps::Channel;
use serde_json::{json, Map, Value};

/// One row of `signals.channels`.
#[derive(Debug, Clone, PartialEq)]
pub struct ChannelRow {
    pub id: &'static str,
    pub label: &'static str,
    pub on: bool,
}

/// `signals.slack`. `connected` means the link exists; it is never read for this.
#[derive(Debug, Clone, PartialEq)]
pub struct Slack {
    pub mode: &'static str,
    pub connected: bool,
    pub stored_in: Option<&'static str>,
    pub channel_name: Option<String>,
}

/// One row of `signals.sent`. A test row has no `sid`, `folder`, `state` or `wait`.
#[derive(Debug, Clone, PartialEq)]
pub struct Sent {
    pub at: i64,
    pub sid: Option<String>,
    pub folder: Option<String>,
    pub state: Option<String>,
    pub wait: Option<i64>,
    pub channels: Vec<String>,
    pub answered_at: Option<i64>,
    pub is_test: bool,
}

/// The §3 `signals` fields.
#[derive(Debug, Clone, PartialEq)]
pub struct Signals {
    pub paused_until: Option<i64>,
    pub quiet_until: Option<i64>,
    pub sent_today: u64,
    pub daily_max: u64,
    pub channels: Vec<ChannelRow>,
    pub slack: Slack,
    pub last_test_at: Option<i64>,
    pub scheduled: Vec<Scheduled>,
    pub sent: Vec<Sent>,
    pub quiet_catchup: Vec<Scheduled>,
}

fn words(chs: &[Channel]) -> Vec<&'static str> {
    chs.iter().map(|c| c.word()).collect()
}

/// `signals` in the §3 key order.
pub fn signals_json(s: &Signals) -> Value {
    let scheduled: Vec<Value> = s
        .scheduled
        .iter()
        .map(|r| {
            json!({"at": r.at, "sid": r.sid, "folder": r.folder, "kind": r.kind,
                   "level": r.level, "minutes": r.minutes, "why": r.why})
        })
        .collect();
    let sent: Vec<Value> = s
        .sent
        .iter()
        .map(|r| {
            json!({"at": r.at, "sid": r.sid, "folder": r.folder, "state": r.state,
                   "wait": r.wait, "channels": r.channels, "answered_at": r.answered_at,
                   "is_test": r.is_test})
        })
        .collect();
    let catchup: Vec<Value> = s
        .quiet_catchup
        .iter()
        .map(|r| json!({"at": r.at, "sid": r.sid, "folder": r.folder}))
        .collect();
    let mut m = Map::new();
    m.insert("paused_until".into(), s.paused_until.into());
    m.insert("quiet_until".into(), s.quiet_until.into());
    m.insert("sent_today".into(), s.sent_today.into());
    m.insert("daily_max".into(), s.daily_max.into());
    m.insert(
        "channels".into(),
        s.channels
            .iter()
            .map(|c| json!({"id": c.id, "label": c.label, "on": c.on}))
            .collect(),
    );
    m.insert(
        "slack".into(),
        json!({"mode": s.slack.mode, "connected": s.slack.connected,
               "stored_in": s.slack.stored_in, "channel_name": s.slack.channel_name}),
    );
    m.insert("last_test_at".into(), s.last_test_at.into());
    m.insert("scheduled".into(), scheduled.into());
    m.insert("sent".into(), sent.into());
    m.insert("quiet_catchup".into(), catchup.into());
    Value::Object(m)
}

/// A session's `pings`: `sent`, `next` and `steps`; `sent_at` only on a sent step.
pub fn pings_json(c: &Chain) -> Value {
    let sent: Vec<Value> = c
        .sent
        .iter()
        .map(|(level, at, chs)| json!({"level": level, "at": at, "channels": words(chs)}))
        .collect();
    let steps: Vec<Value> = c
        .steps
        .iter()
        .map(|s| {
            let mut o = json!({"level": s.level, "minutes": s.minutes, "due": s.due,
                               "channels": words(&s.channels)});
            if let Some(at) = s.sent_at {
                o["sent_at"] = at.into();
            }
            o
        })
        .collect();
    json!({
        "sent": sent,
        "next": c.next.map(|(level, due)| json!({"level": level, "due": due})),
        "steps": steps,
    })
}

/// The spec §4 object, with `logbook_due_at` after `stamp` (where `stamp`
/// would be, when it is absent) and `pings` after `capabilities`.
pub fn session_json(s: &Session, chain: Option<&Chain>, logbook_due_at: Option<i64>) -> Value {
    let Value::Object(base) = s.to_json() else {
        return s.to_json();
    };
    let due_after = if base.contains_key("stamp") {
        "stamp"
    } else {
        "started_at"
    };
    let mut m = Map::new();
    for (k, v) in base {
        let (due_here, pings_here) = (k == due_after, k == "capabilities");
        m.insert(k, v);
        if due_here {
            if let Some(at) = logbook_due_at {
                m.insert("logbook_due_at".into(), at.into());
            }
        }
        if pings_here {
            if let Some(c) = chain {
                m.insert("pings".into(), pings_json(c));
            }
        }
    }
    Value::Object(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schedule::ChainStep;
    use crate::sessions::State;
    use crate::transcript::Tail;
    use Channel::{Desktop, Slack as S};

    fn keys(v: &Value) -> Vec<&str> {
        v.as_object().unwrap().keys().map(String::as_str).collect()
    }

    fn row(at: i64, why: &'static str) -> Scheduled {
        Scheduled {
            at,
            sid: "s-1".into(),
            folder: "docs".into(),
            kind: "ping",
            level: 2,
            minutes: 30,
            why,
        }
    }

    fn signals() -> Signals {
        Signals {
            paused_until: None,
            quiet_until: Some(1_764_918_000),
            sent_today: 7,
            daily_max: 20,
            channels: vec![
                ChannelRow {
                    id: "desktop",
                    label: "Mac",
                    on: true,
                },
                ChannelRow {
                    id: "slack",
                    label: "Slack",
                    on: false,
                },
            ],
            slack: Slack {
                mode: "webhook",
                connected: false,
                stored_in: None,
                channel_name: None,
            },
            last_test_at: Some(1_764_838_920),
            scheduled: vec![row(1_764_849_000, "question")],
            sent: vec![
                Sent {
                    at: 1_764_847_800,
                    sid: Some("s-1".into()),
                    folder: Some("docs".into()),
                    state: Some("needs-you".into()),
                    wait: Some(600),
                    channels: vec!["desktop".into()],
                    answered_at: Some(1_764_848_400),
                    is_test: false,
                },
                Sent {
                    at: 1_764_838_920,
                    sid: None,
                    folder: None,
                    state: None,
                    wait: None,
                    channels: vec!["slack".into()],
                    answered_at: None,
                    is_test: true,
                },
            ],
            quiet_catchup: vec![row(1_764_918_000, "catch_up")],
        }
    }

    #[test]
    fn signals_in_spec_order() {
        let v = signals_json(&signals());
        assert_eq!(
            keys(&v),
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
            v["slack"],
            json!({"mode": "webhook", "connected": false, "stored_in": null, "channel_name": null})
        );
        assert_eq!(
            keys(&v["slack"]),
            ["mode", "connected", "stored_in", "channel_name"]
        );
        assert_eq!(
            v["scheduled"],
            json!([{"at": 1_764_849_000, "sid": "s-1", "folder": "docs", "kind": "ping",
                    "level": 2, "minutes": 30, "why": "question"}])
        );
        assert_eq!(
            keys(&v["scheduled"][0]),
            ["at", "sid", "folder", "kind", "level", "minutes", "why"]
        );
        assert_eq!(
            v["sent"][1],
            json!({"at": 1_764_838_920, "sid": null, "folder": null, "state": null, "wait": null,
                   "channels": ["slack"], "answered_at": null, "is_test": true})
        );
        assert_eq!(
            keys(&v["sent"][0]),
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
            v["quiet_catchup"],
            json!([{"at": 1_764_918_000, "sid": "s-1", "folder": "docs"}])
        );
        assert_eq!(v["paused_until"], Value::Null);
    }

    fn chain() -> Chain {
        let step = |level: u32, minutes: u64, sent_at| ChainStep {
            level,
            minutes,
            due: 1_764_847_200 + minutes as i64 * 60,
            channels: vec![Desktop, S],
            sent_at,
        };
        Chain {
            steps: vec![
                step(1, 10, Some(1_764_847_800)),
                step(2, 30, None),
                step(3, 90, None),
            ],
            next: Some((2, 1_764_849_000)),
            sent: vec![(1, 1_764_847_800, vec![Desktop, S])],
        }
    }

    #[test]
    fn pings_like_the_spec_example() {
        assert_eq!(
            pings_json(&chain()),
            json!({
                "sent": [{"level": 1, "at": 1_764_847_800, "channels": ["desktop", "slack"]}],
                "next": {"level": 2, "due": 1_764_849_000},
                "steps": [
                    {"level": 1, "minutes": 10, "due": 1_764_847_800, "channels": ["desktop", "slack"], "sent_at": 1_764_847_800},
                    {"level": 2, "minutes": 30, "due": 1_764_849_000, "channels": ["desktop", "slack"]},
                    {"level": 3, "minutes": 90, "due": 1_764_852_600, "channels": ["desktop", "slack"]}
                ]
            })
        );
        let mut c = chain();
        c.next = None;
        assert_eq!(pings_json(&c)["next"], Value::Null);
        // A bash step (`dispatch.sh`) was sent on unknown channels.
        c.sent = vec![(1, 5, vec![])];
        assert_eq!(pings_json(&c)["sent"][0]["channels"], json!([]));
    }

    fn session(stamp: Option<i64>) -> Session {
        Session {
            sid: "s-1".into(),
            short: None,
            name: "docs".into(),
            folder: "docs".into(),
            cwd: "/home/u/docs".into(),
            state: State::NeedsYou,
            reason: "question",
            mission: "update API reference".into(),
            next: None,
            since: Some(1_764_847_200),
            stale: false,
            muted: false,
            started_at: Some(1_764_845_400),
            stamp,
            terminal: None,
            has_file: true,
            ended: false,
            target: None,
            listed: true,
            jump: None,
            reply_capable: false,
            answer_capable: false,
            tail: Tail::default(),
        }
    }

    #[test]
    fn session_keys_in_spec_order() {
        let v = session_json(
            &session(Some(1_764_847_200)),
            Some(&chain()),
            Some(1_764_850_800),
        );
        assert_eq!(
            keys(&v),
            [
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
                "pings"
            ]
        );
        assert_eq!(v["logbook_due_at"], 1_764_850_800);
        assert_eq!(v["pings"]["next"]["level"], 2);

        let v = session_json(&session(None), None, Some(9));
        let k = keys(&v);
        let at = k.iter().position(|k| *k == "logbook_due_at").unwrap();
        assert_eq!(k[at - 1], "started_at");
        assert!(!k.contains(&"pings"));

        let plain = session_json(&session(Some(5)), None, None);
        assert_eq!(plain, session(Some(5)).to_json());
    }
}
