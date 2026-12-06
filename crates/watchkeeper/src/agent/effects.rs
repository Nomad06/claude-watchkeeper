//! Doing a step the tick took: a ping through the senders, or a logbook entry.
//! Each settles its ledger claim and logs its event; no session text is logged.

use super::core::{ping_fields, read_session, sent_path, Effect};
use super::server::Outbox;
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use wk_core::config::Config;
use wk_core::ledger::{self, Key};
use wk_core::notify::{self, Banner, BannerOpts, Message, SendCtx};
use wk_core::proc::Runner;
use wk_core::schedule::Watch;
use wk_core::steps::{self, Channel};
use wk_core::{events, logbook, paths, transcript};

/// Coordinates `post_notification` delivery and 2s `ack` fallback between worker threads
/// and the socket loop thread.
pub(crate) struct NativeDeliverer {
    out: Arc<Outbox>,
    subs: Mutex<Vec<u64>>,
    acked: Mutex<HashSet<String>>,
    cv: Condvar,
}

impl NativeDeliverer {
    pub fn new(out: Arc<Outbox>) -> Self {
        Self {
            out,
            subs: Mutex::new(Vec::new()),
            acked: Mutex::new(HashSet::new()),
            cv: Condvar::new(),
        }
    }

    pub fn set_subscribers(&self, list: &[u64]) {
        if let Ok(mut g) = self.subs.lock() {
            *g = list.to_vec();
        }
    }

    pub fn broadcast(&self, line: &str) {
        let targets: Vec<u64> = self.subs.lock().map(|g| g.clone()).unwrap_or_default();
        for conn in targets {
            self.out.send(conn, line.to_string(), false);
        }
    }

    pub fn has_subscribers(&self) -> bool {
        self.subs.lock().is_ok_and(|g| !g.is_empty())
    }

    pub fn ack(&self, notif_id: &str) {
        if let Ok(mut g) = self.acked.lock() {
            g.insert(notif_id.to_string());
            self.cv.notify_all();
        }
    }

    pub fn post_and_wait(&self, banner: &Banner) -> bool {
        if !self.has_subscribers() {
            return false;
        }
        let timeout = ack_timeout();
        if let Ok(mut g) = self.acked.lock() {
            g.remove(&banner.id);
        }
        let line = json!({
            "event": "post_notification",
            "notification": banner.to_json(),
        })
        .to_string();
        self.broadcast(&line);

        let Ok(mut g) = self.acked.lock() else {
            return false;
        };
        let deadline = Instant::now() + timeout;
        loop {
            if g.remove(&banner.id) {
                return true;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            let (guard, res) = self.cv.wait_timeout(g, left).unwrap_or_else(|e| {
                // Recover inner guard if poisoned
                e.into_inner()
            });
            g = guard;
            if res.timed_out() && !g.contains(&banner.id) {
                return false;
            }
        }
    }
}

fn ack_timeout() -> Duration {
    if let Ok(raw) = std::env::var("WATCHKEEPER_ACK_TIMEOUT_MS") {
        if let Ok(ms) = raw.parse::<u64>() {
            return Duration::from_millis(ms.clamp(10, 10_000));
        }
    }
    Duration::from_millis(2000)
}

pub struct EffectCtx<'a> {
    pub root: &'a Path,
    pub run: Runner<'a>,
    pub mac: bool,
    pub keychain: bool,
    /// The program for `claude -p` (the AI logbook summary).
    pub claude: &'a str,
    pub native: Option<&'a NativeDeliverer>,
}

pub fn perform(cx: &EffectCtx, e: &Effect, now: i64) {
    match e {
        Effect::Ping {
            sid,
            stamp,
            key,
            level,
            minutes,
            channels,
            ..
        } => ping(cx, sid, *stamp, *key, *level, *minutes, channels, now),
        Effect::Logbook { sid, stamp, ended } => entry(cx, sid, *stamp, *ended, now),
    }
}

fn session_file(root: &Path, sid: &str) -> PathBuf {
    root.join("sessions").join(format!("{sid}.json"))
}

#[allow(clippy::too_many_arguments)]
fn ping(
    cx: &EffectCtx,
    sid: &str,
    stamp: i64,
    key: Key,
    level: u32,
    minutes: u64,
    channels: &[Channel],
    now: i64,
) {
    let file = read_session(&session_file(cx.root, sid));
    let current = file
        .as_ref()
        .and_then(|m| Watch::from_file(sid, m))
        .filter(|w| w.stamp == stamp);
    let (Some(file), Some(w)) = (file, current) else {
        // The session changed since the tick: this step is moot.
        let _ = ledger::settle(cx.root, sid, stamp, key, now, "skipped");
        return;
    };
    let cfg = Config::load(cx.root);
    let minimal = cfg.get("notify_detail") == Some("minimal");
    let msg = notify::message(&file, now, minimal);
    let banner = session_banner(&cfg, sid, &file, now, level, minimal);
    let sc = SendCtx {
        run: cx.run,
        root: cx.root,
        mac: cx.mac,
        keychain: cx.keychain,
    };
    let ok = send_channels(&sc, cx.native, &cfg, channels, &msg, Some(&banner));
    let mut f = ping_fields(sid, &w.folder, stamp, level);
    let catch_up = matches!(key, Key::CatchUp(_));
    if ok.is_empty() {
        let _ = ledger::settle(cx.root, sid, stamp, key, now, "failed");
        f.insert("why".into(), "failed".into());
        if catch_up {
            f.insert("catch_up".into(), true.into());
        }
        let _ = events::append(cx.root, now, "ping_skipped", f);
        return;
    }
    let _ = record_send(cx.root, now);
    let _ = ledger::settle(
        cx.root,
        sid,
        stamp,
        key,
        now,
        &format!("sent:{}", steps::join(&ok)),
    );
    f.insert("minutes".into(), minutes.into());
    f.insert("state".into(), w.state.as_str().into());
    f.insert("wait".into(), now.saturating_sub(stamp).into());
    f.insert(
        "channels".into(),
        ok.iter().map(|c| Value::from(c.word())).collect(),
    );
    if catch_up {
        f.insert("catch_up".into(), true.into());
    }
    let _ = events::append(cx.root, now, "ping_sent", f);
}

/// Sends `channels`, routing macOS `Desktop` pings through `post_notification` + 2s `ack`
/// with AppleScript fallback, and live Linux daemon pings through `notify-send` banner format.
pub(crate) fn send_channels(
    sc: &SendCtx,
    native: Option<&NativeDeliverer>,
    cfg: &Config,
    channels: &[Channel],
    legacy: &Message,
    banner: Option<&Banner>,
) -> Vec<Channel> {
    channels
        .iter()
        .filter_map(|&ch| {
            let ok = match ch {
                Channel::Desktop => send_desktop(sc, native, cfg, legacy, banner),
                Channel::Slack => notify::slack(sc, &legacy.slack),
            };
            ok.then_some(ch)
        })
        .collect()
}

pub(crate) fn send_desktop(
    sc: &SendCtx,
    native: Option<&NativeDeliverer>,
    cfg: &Config,
    legacy: &Message,
    banner: Option<&Banner>,
) -> bool {
    let sound = cfg.get("notify_sound");
    let native_pref = cfg.get("native_notifications").unwrap_or("auto");
    let Some(native) = native else {
        // `agent --once` keeps legacy message output for bash parity in `tests/run.sh`.
        return notify::desktop(sc, &legacy.title, &legacy.body);
    };
    if !sc.mac {
        return match banner {
            Some(b) => notify::linux_banner(sc, b),
            None => notify::desktop(sc, &legacy.title, &legacy.body),
        };
    }
    if native_pref != "off" {
        if let Some(b) = banner {
            if native.post_and_wait(b) {
                return true;
            }
        }
    }
    notify::desktop_with_sound(sc, &legacy.title, &legacy.body, sound)
}

pub(crate) fn session_banner(
    cfg: &Config,
    sid: &str,
    file: &Map<String, Value>,
    now: i64,
    level: u32,
    minimal: bool,
) -> Banner {
    let question = if minimal {
        None
    } else {
        let recorded = file
            .get("transcript_path")
            .and_then(Value::as_str)
            .map(String::from);
        let path = match paths::claude_home() {
            Some(home) => transcript::locate(&home, sid, recorded.as_deref()),
            None => recorded.map(PathBuf::from).filter(|p| p.is_file()),
        };
        path.and_then(|p| transcript::read_tail(&p).question)
    };
    let steps_list = steps::for_folder(cfg, None);
    let step_idx = (level.max(1) as usize).saturating_sub(1);
    let step = steps_list.get(step_idx).or_else(|| steps_list.last());
    let focus = step.is_some_and(|s| s.focus);
    let sound = cfg.get("notify_sound");
    notify::banner_for_session(&BannerOpts {
        sid,
        file,
        now,
        level,
        focus,
        minimal,
        sound,
        last_reminder_time: None,
        question: question.as_deref(),
        permission_cmd: None,
    })
}

/// One line in today's `state/sent-YYYYMMDD`, the daily cap `dispatch.sh` shares.
pub(crate) fn record_send(root: &Path, now: i64) -> std::io::Result<()> {
    std::fs::create_dir_all(root.join("state"))?;
    std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(sent_path(root, now))?
        .write_all(format!("{now}\n").as_bytes())
}

fn entry(cx: &EffectCtx, sid: &str, stamp: i64, ended: bool, now: i64) {
    let (key, reason) = if ended {
        (Key::Ended, "ended")
    } else {
        (Key::Logbook, "idle")
    };
    let summary = if Config::load(cx.root).get("logbook_summary") == Some("ai") {
        read_session(&session_file(cx.root, sid))
            .and_then(|m| m.get("transcript_path")?.as_str().map(PathBuf::from))
            .and_then(|t| logbook::ai_summary(cx.run, cx.root, cx.claude, &t))
    } else {
        None
    };
    match logbook::write(cx.root, sid, reason, now, summary.as_deref()) {
        Ok(()) => {
            let _ = ledger::settle(cx.root, sid, stamp, key, now, "done");
            let mut f = serde_json::Map::new();
            f.insert("sid".into(), sid.into());
            f.insert("stamp".into(), stamp.into());
            f.insert("reason".into(), reason.into());
            let _ = events::append(cx.root, now, "logbook", f);
        }
        Err(_) => {
            let _ = ledger::settle(cx.root, sid, stamp, key, now, "failed");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::RefCell;
    use std::time::Duration;
    use wk_core::proc::{RunError, Spec};
    use wk_core::schedule::Trigger;

    const S0: i64 = 1_000_000;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wk-agent-fx-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("sessions")).unwrap();
        std::fs::write(
            d.join("sessions/s-1.json"),
            json!({"session_id": "s-1", "cwd": "/home/u/api", "state": "needs-you",
                   "mission": "secret mission", "updated_at": S0, "turn_ended_at": S0})
            .to_string(),
        )
        .unwrap();
        d
    }

    fn ping_effect(key: Key) -> Effect {
        Effect::Ping {
            sid: "s-1".into(),
            stamp: S0,
            key,
            level: 1,
            minutes: 10,
            trigger: Trigger::Question,
            channels: vec![Channel::Desktop],
        }
    }

    fn day_events(d: &Path) -> Vec<Value> {
        let dir = d.join("events");
        let mut out = Vec::new();
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            for l in std::fs::read_to_string(e.path()).unwrap().lines() {
                out.push(serde_json::from_str(l).unwrap());
            }
        }
        out
    }

    fn with<R>(
        d: &Path,
        answer: Result<Vec<u8>, RunError>,
        f: impl FnOnce(&EffectCtx) -> R,
    ) -> (R, Vec<String>) {
        let calls = RefCell::new(Vec::new());
        let run = |s: &Spec, _t: Duration| -> Result<Vec<u8>, RunError> {
            calls.borrow_mut().push(s.program.to_string());
            match &answer {
                Ok(v) => Ok(v.clone()),
                Err(_) => Err(RunError::Failed),
            }
        };
        let cx = EffectCtx {
            root: d,
            run: &run,
            mac: true,
            keychain: false,
            claude: "claude",
            native: None,
        };
        let r = f(&cx);
        (r, calls.into_inner())
    }

    #[test]
    fn no_channel_accepted_is_a_failed_skip() {
        let d = tmp("failed");
        ledger::claim(&d, "s-1", S0, Key::CatchUp(1), S0 + 600).unwrap();
        let (_, calls) = with(&d, Err(RunError::Failed), |cx| {
            perform(cx, &ping_effect(Key::CatchUp(1)), S0 + 600)
        });
        assert_eq!(calls, ["osascript"]);
        let r = ledger::records(&d, "s-1", S0, 0);
        assert_eq!(r[0].outcome.as_deref(), Some("failed"));
        assert_eq!(
            day_events(&d),
            [
                json!({"at": S0 + 600, "kind": "ping_skipped", "sid": "s-1", "folder": "api",
                    "stamp": S0, "level": 1, "why": "failed", "catch_up": true})
            ]
        );
        assert!(!sent_path(&d, S0 + 600).exists());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_sent_ping_counts_settles_and_logs() {
        let d = tmp("sent");
        ledger::claim(&d, "s-1", S0, Key::Step(1), S0 + 600).unwrap();
        let (_, calls) = with(&d, Ok(Vec::new()), |cx| {
            perform(cx, &ping_effect(Key::Step(1)), S0 + 600)
        });
        assert_eq!(calls, ["osascript"]);
        let r = ledger::records(&d, "s-1", S0, 0);
        assert_eq!(r[0].outcome.as_deref(), Some("sent:desktop"));
        assert_eq!(
            std::fs::read_to_string(sent_path(&d, S0 + 600)).unwrap(),
            format!("{}\n", S0 + 600)
        );
        let ev = day_events(&d);
        assert_eq!(
            ev,
            [
                json!({"at": S0 + 600, "kind": "ping_sent", "sid": "s-1", "folder": "api",
                    "stamp": S0, "level": 1, "minutes": 10, "state": "needs-you", "wait": 600,
                    "channels": ["desktop"]})
            ]
        );
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_changed_session_is_skipped_without_a_send() {
        let d = tmp("changed");
        ledger::claim(&d, "s-1", S0 - 5, Key::Step(1), S0 + 600).unwrap();
        let mut e = ping_effect(Key::Step(1));
        if let Effect::Ping { stamp, .. } = &mut e {
            *stamp = S0 - 5;
        }
        let (_, calls) = with(&d, Ok(Vec::new()), |cx| perform(cx, &e, S0 + 600));
        assert!(calls.is_empty());
        let r = ledger::records(&d, "s-1", S0 - 5, 0);
        assert_eq!(r[0].outcome.as_deref(), Some("skipped"));
        assert!(!d.join("events").exists());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_logbook_entry_is_done_once_written() {
        let d = tmp("logbook");
        ledger::claim(&d, "s-1", S0, Key::Ended, S0 + 60).unwrap();
        let e = Effect::Logbook {
            sid: "s-1".into(),
            stamp: S0,
            ended: true,
        };
        let (_, calls) = with(&d, Ok(Vec::new()), |cx| perform(cx, &e, S0 + 60));
        assert!(calls.is_empty(), "basic summaries run nothing");
        assert_eq!(
            ledger::records(&d, "s-1", S0, 0)[0].outcome.as_deref(),
            Some("done")
        );
        assert_eq!(
            day_events(&d),
            [
                json!({"at": S0 + 60, "kind": "logbook", "sid": "s-1", "stamp": S0, "reason": "ended"})
            ]
        );
        assert!(d.join("logbook/data").is_dir());
        std::fs::remove_dir_all(d).unwrap();
    }
}
