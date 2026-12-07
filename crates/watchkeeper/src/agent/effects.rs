//! Doing a step the tick took: a ping through the senders, or a logbook entry.
//! Each settles its ledger claim and logs its event; no session text is logged.

use super::core::{ping_fields, read_session, sent_path, Effect};
use super::server::Outbox;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use wk_core::config::Config;
use wk_core::ledger::{self, Key};
use wk_core::notify::{self, Banner, BannerOpts, Message, SendCtx};
use wk_core::proc::Runner;
use wk_core::schedule::Watch;
use wk_core::steps::{self, Channel};
use wk_core::{events, logbook, paths, rules, sessions, transcript};

type Sink = Box<dyn Fn(u64, String) + Send + Sync>;

/// Posts waiting for an `ack`, and the acks that came in time.
#[derive(Default)]
struct Acks {
    pending: HashSet<String>,
    acked: HashSet<String>,
}

/// Coordinates `post_notification` delivery and the 2 s `ack` fallback
/// between the sender worker and the socket loop, and keeps what a later
/// banner or a withdraw needs: the Linux notification ids and the sessions
/// the "several at once" banner lists.
pub(crate) struct NativeDeliverer {
    sink: Sink,
    subs: Mutex<Vec<u64>>,
    acks: Mutex<Acks>,
    cv: Condvar,
    linux_ids: Mutex<HashMap<String, u32>>,
    several: Mutex<Vec<String>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn epoch_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis())
}

impl NativeDeliverer {
    pub fn new(out: Arc<Outbox>) -> Self {
        Self::with_sink(Box::new(move |conn, line| out.send(conn, line, false)))
    }

    fn with_sink(sink: Sink) -> Self {
        Self {
            sink,
            subs: Mutex::new(Vec::new()),
            acks: Mutex::new(Acks::default()),
            cv: Condvar::new(),
            linux_ids: Mutex::new(HashMap::new()),
            several: Mutex::new(Vec::new()),
        }
    }

    pub fn set_subscribers(&self, list: &[u64]) {
        *lock(&self.subs) = list.to_vec();
    }

    pub fn broadcast(&self, line: &str) {
        let targets = lock(&self.subs).clone();
        for conn in targets {
            (self.sink)(conn, line.to_string());
        }
    }

    pub fn has_subscribers(&self) -> bool {
        !lock(&self.subs).is_empty()
    }

    /// An `ack` from the app. `false` when nothing waits for it any more:
    /// the agent already fell back, so the app withdraws its banner.
    pub fn ack(&self, notif_id: &str) -> bool {
        let mut g = lock(&self.acks);
        if !g.pending.contains(notif_id) {
            return false;
        }
        g.acked.insert(notif_id.to_string());
        self.cv.notify_all();
        true
    }

    /// `withdraw_notification` (IMPLEMENTATION.md §3) to every subscriber:
    /// `{event, <event>: {id}}`, like every event line.
    pub fn withdraw(&self, id: &str) {
        self.broadcast(
            &json!({"event": "withdraw_notification", "withdraw_notification": {"id": id}})
                .to_string(),
        );
    }

    pub fn post_and_wait(&self, banner: &Banner) -> bool {
        self.post_all_and_wait(&[banner])[0]
    }

    /// Posts every banner, then waits once (at most the ack timeout) for
    /// their acks: which ones the app acknowledged in time. Each post
    /// carries `deadline_ms`, after which the app must not show it.
    pub fn post_all_and_wait(&self, banners: &[&Banner]) -> Vec<bool> {
        self.post_all_within(banners, ack_timeout())
    }

    fn post_all_within(&self, banners: &[&Banner], timeout: Duration) -> Vec<bool> {
        if banners.is_empty() || !self.has_subscribers() {
            return vec![false; banners.len()];
        }
        let deadline = Instant::now() + timeout;
        let deadline_ms = epoch_ms() + timeout.as_millis();
        {
            let mut g = lock(&self.acks);
            for b in banners {
                g.acked.remove(&b.id);
                g.pending.insert(b.id.clone());
            }
        }
        for b in banners {
            let mut n = b.to_json();
            n["deadline_ms"] = json!(deadline_ms as u64);
            self.broadcast(
                &json!({"event": "post_notification", "post_notification": n}).to_string(),
            );
        }
        let mut g = lock(&self.acks);
        loop {
            if banners.iter().all(|b| g.acked.contains(&b.id)) {
                break;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            g = self
                .cv
                .wait_timeout(g, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        let out = banners.iter().map(|b| g.acked.remove(&b.id)).collect();
        for b in banners {
            g.pending.remove(&b.id);
        }
        out
    }

    #[cfg(test)]
    fn acks_pending(&self) -> usize {
        lock(&self.acks).pending.len()
    }

    fn linux_id(&self, id: &str) -> Option<u32> {
        lock(&self.linux_ids).get(id).copied()
    }

    fn set_linux_id(&self, id: &str, nid: Option<u32>) {
        let mut g = lock(&self.linux_ids);
        match nid {
            Some(n) => {
                g.insert(id.to_string(), n);
            }
            None => {
                g.remove(id);
            }
        }
    }

    fn set_several(&self, sids: Vec<String>) {
        *lock(&self.several) = sids;
    }

    /// True once, when a session the "several at once" banner lists is no
    /// longer waiting: that banner is then out of date and gets withdrawn.
    pub fn several_ended(&self, waiting: &HashSet<String>) -> bool {
        let mut g = lock(&self.several);
        if !g.is_empty() && g.iter().any(|s| !waiting.contains(s)) {
            g.clear();
            return true;
        }
        false
    }
}

pub(crate) fn ack_timeout() -> Duration {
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
        Effect::Ping { .. } => {
            ping(cx, e, now);
        }
        Effect::Logbook { sid, stamp, ended } => entry(cx, sid, *stamp, *ended, now),
    }
}

/// The pings one tick took, in order. When the Mac app showed two or more
/// of them, a silent "several at once" banner follows (spec §2), through the
/// app only: AppleScript and `notify-send` can't withdraw it later.
pub fn perform_pings(cx: &EffectCtx, pings: &[Effect], now: i64) {
    let shown: Vec<Sent> = pings
        .iter()
        .filter_map(|e| ping(cx, e, now))
        .filter(|s| s.desktop && s.state != "done")
        .collect();
    let Some(native) = cx.native else {
        return;
    };
    if !cx.mac || Config::load(cx.root).get("native_notifications") == Some("off") {
        return;
    }
    let list: Vec<(String, i64)> = shown.iter().map(|s| (s.folder.clone(), s.wait)).collect();
    if let Some(b) = notify::several_banner(&list) {
        if native.post_and_wait(&b) {
            native.set_several(shown.into_iter().map(|s| s.sid).collect());
        }
    }
}

fn session_file(root: &Path, sid: &str) -> PathBuf {
    root.join("sessions").join(format!("{sid}.json"))
}

/// A ping that went out: what "several at once" lists.
struct Sent {
    sid: String,
    folder: String,
    state: String,
    wait: i64,
    desktop: bool,
}

fn ping(cx: &EffectCtx, e: &Effect, now: i64) -> Option<Sent> {
    let Effect::Ping {
        sid,
        stamp,
        key,
        level,
        minutes,
        channels,
        ..
    } = e
    else {
        return None;
    };
    let (stamp, key, level) = (*stamp, *key, *level);
    let file = read_session(&session_file(cx.root, sid));
    let current = file
        .as_ref()
        .and_then(|m| Watch::from_file(sid, m))
        .filter(|w| w.stamp == stamp);
    let (Some(file), Some(w)) = (file, current) else {
        // The session changed since the tick: this step is moot.
        let _ = ledger::settle(cx.root, sid, stamp, key, now, "skipped");
        return None;
    };
    let cfg = Config::load(cx.root);
    let minimal = cfg.get("notify_detail") == Some("minimal");
    let msg = notify::message(&file, now, minimal);
    let banner = session_banner(cx.root, &cfg, sid, &file, now, level, minimal);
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
        return None;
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
    f.insert("minutes".into(), (*minutes).into());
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
    Some(Sent {
        sid: sid.clone(),
        folder: w.folder.clone(),
        state: w.state.clone(),
        wait: now.saturating_sub(stamp),
        desktop: ok.contains(&Channel::Desktop),
    })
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
            Some(b) => {
                let (ok, nid) = notify::linux_banner(sc, b, native.linux_id(&b.id));
                if ok {
                    native.set_linux_id(&b.id, nid);
                }
                ok
            }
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

/// `{cmd}` of a permission prompt from the transcript's pending tool: the
/// command of a `Bash` call, else the tool's name, so a file path never
/// shows (CLAUDE.md rule 10).
pub(crate) fn permission_cmd(tool: &transcript::PendingTool) -> Option<String> {
    let text = if tool.tool == "Bash" {
        &tool.input
    } else {
        &tool.tool
    };
    (!text.trim().is_empty()).then(|| text.clone())
}

pub(crate) fn session_banner(
    root: &Path,
    cfg: &Config,
    sid: &str,
    file: &Map<String, Value>,
    now: i64,
    level: u32,
    minimal: bool,
) -> Banner {
    let tail = if minimal {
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
        path.map(|p| transcript::read_tail(&p))
    };
    let question = tail.as_ref().and_then(|t| t.question.clone());
    let permission = file.get("reason").and_then(Value::as_str) == Some("permission");
    let cmd = tail
        .as_ref()
        .and_then(|t| t.pending_tool.as_ref())
        .filter(|_| permission)
        .and_then(permission_cmd);
    // The folder's own steps, as the scheduler takes them (`schedule.rs`).
    let cwd = file.get("cwd").and_then(Value::as_str).unwrap_or("");
    let folder = sessions::folder_name(cwd).unwrap_or("session");
    let folder_rules = rules::load(root);
    let rule = rules::find(&folder_rules, folder).filter(|r| r.when == rules::When::Now);
    let list = steps::for_folder(cfg, rule);
    let step = (level as usize).checked_sub(1).and_then(|i| list.get(i));
    let focus = step.is_some_and(|s| s.focus);
    let stamp = Watch::from_file(sid, file).map_or(now, |w| w.stamp);
    let last = notify::last_step_at(stamp, &list, level).and_then(notify::clock);
    notify::banner_for_session(&BannerOpts {
        sid,
        file,
        now,
        level,
        focus,
        minimal,
        sound: cfg.get("notify_sound"),
        last_reminder_time: last.as_deref(),
        question: question.as_deref(),
        permission_cmd: cmd.as_deref(),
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
        // A recorded transcript inside the temp dir: the lookup never
        // scans the real `$HOME/.claude`.
        let transcript = d.join("s-1.jsonl");
        std::fs::write(&transcript, "").unwrap();
        std::fs::write(
            d.join("sessions/s-1.json"),
            json!({"session_id": "s-1", "cwd": "/home/u/api", "state": "needs-you",
                   "mission": "secret mission", "updated_at": S0, "turn_ended_at": S0,
                   "transcript_path": transcript})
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
    /// A deliverer whose broadcasts land in a list.
    fn recording() -> (Arc<NativeDeliverer>, Arc<Mutex<Vec<String>>>) {
        let lines = Arc::new(Mutex::new(Vec::new()));
        let l2 = Arc::clone(&lines);
        let nd = NativeDeliverer::with_sink(Box::new(move |_, line| l2.lock().unwrap().push(line)));
        nd.set_subscribers(&[1]);
        (Arc::new(nd), lines)
    }

    #[test]
    fn linux_replaces_the_sessions_earlier_banner() {
        let d = tmp("linux");
        let (nd, _) = recording();
        let calls = RefCell::new(Vec::new());
        let run = |s: &Spec, _t: Duration| -> Result<Vec<u8>, RunError> {
            calls
                .borrow_mut()
                .push(s.args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
            Ok(b"42\n".to_vec())
        };
        let cx = EffectCtx {
            root: &d,
            run: &run,
            mac: false,
            keychain: false,
            claude: "claude",
            native: Some(&nd),
        };
        for level in [1, 2] {
            ledger::claim(&d, "s-1", S0, Key::Step(level), S0 + 600).unwrap();
            let mut e = ping_effect(Key::Step(level));
            if let Effect::Ping { level: l, .. } = &mut e {
                *l = level;
            }
            perform_pings(&cx, &[e], S0 + 600 * i64::from(level));
        }
        let c = calls.into_inner();
        assert_eq!(c.len(), 2);
        assert_eq!(
            c[0],
            [
                "-a",
                "Watchkeeper",
                "-p",
                "-h",
                "string:x-canonical-private-synchronous:wk.s-1",
                "--",
                "api needs you",
                "secret mission · waiting 10m"
            ]
        );
        assert_eq!(&c[1][..5], ["-a", "Watchkeeper", "-p", "-r", "42"]);
        assert_eq!(c[1][8], "api is still waiting · 20m");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_late_ack_is_reported_and_posts_carry_a_deadline() {
        let (nd, lines) = recording();
        assert!(!nd.ack("wk.x"), "nothing posted: late");
        let b = notify::test_banner(None);
        let shown = nd.post_all_within(&[&b], Duration::from_millis(20));
        assert_eq!(shown, [false], "no ack in time");
        assert!(!nd.ack("wk.test"), "after the fallback: late");
        let posted: Value = serde_json::from_str(&lines.lock().unwrap()[0]).unwrap();
        // IMPLEMENTATION.md §3: the payload sits under the event's own name.
        assert_eq!(posted["event"], "post_notification");
        assert_eq!(posted["post_notification"]["id"], "wk.test");
        assert!(posted["post_notification"]["deadline_ms"].as_u64().unwrap() > 0);
        nd.withdraw("wk.test");
        let gone: Value = serde_json::from_str(&lines.lock().unwrap()[1]).unwrap();
        assert_eq!(
            gone,
            json!({"event": "withdraw_notification", "withdraw_notification": {"id": "wk.test"}})
        );
    }

    /// `--demo all`: every banner is posted first, then one wait covers
    /// them all, so only the unacknowledged ones fall back.
    #[test]
    fn several_posts_wait_once_and_report_each_ack() {
        let (nd, lines) = recording();
        let banners = notify::demo_banners("all", Some("Glass"), S0).unwrap();
        let refs: Vec<&Banner> = banners.iter().collect();
        let ids: Vec<String> = banners.iter().map(|b| b.id.clone()).collect();
        let nd2 = Arc::clone(&nd);
        let acker = std::thread::spawn(move || {
            // Ack all but the last two once every banner is pending; give
            // up (fail, not hang) if that never happens.
            let end = Instant::now() + Duration::from_secs(5);
            while nd2.acks_pending() < ids.len() {
                assert!(Instant::now() < end, "the banners never went out");
                std::thread::yield_now();
            }
            for id in &ids[..ids.len() - 2] {
                assert!(nd2.ack(id));
            }
        });
        let timeout = Duration::from_millis(500);
        let t0 = Instant::now();
        let shown = nd.post_all_within(&refs, timeout);
        let took = t0.elapsed();
        acker.join().unwrap();
        // Two unacknowledged banners: one shared wait, not one each.
        assert!(took < timeout * 2 - Duration::from_millis(50), "{took:?}");
        assert_eq!(
            lines.lock().unwrap().len(),
            banners.len(),
            "each posted once"
        );
        let mut want = vec![true; banners.len()];
        want[banners.len() - 2..].fill(false);
        assert_eq!(shown, want);
    }

    #[test]
    fn several_ends_when_one_of_its_sessions_stops_waiting() {
        let (nd, _) = recording();
        let waiting: HashSet<String> = ["a", "b"].iter().map(|s| s.to_string()).collect();
        assert!(!nd.several_ended(&waiting), "no summary shown");
        nd.set_several(vec!["a".into(), "b".into()]);
        assert!(!nd.several_ended(&waiting));
        let only_a: HashSet<String> = ["a"].iter().map(|s| s.to_string()).collect();
        assert!(nd.several_ended(&only_a));
        assert!(!nd.several_ended(&only_a), "withdrawn once");
    }

    /// Through Focus comes from the folder's own steps: a `now` rule is one
    /// step without focus, even when the global first step has it.
    #[test]
    fn focus_follows_the_folders_rule() {
        let d = tmp("focus-rule");
        std::fs::write(
            d.join("config"),
            "notify_steps=10:desktop+focus,30:desktop\n",
        )
        .unwrap();
        let file: Map<String, Value> =
            serde_json::from_str(&std::fs::read_to_string(d.join("sessions/s-1.json")).unwrap())
                .unwrap();
        let banner = |d: &Path| {
            let cfg = Config::load(d);
            session_banner(d, &cfg, "s-1", &file, S0 + 600, 1, false)
        };
        let global = banner(&d);
        assert_eq!(global.title, "api has waited 10m");
        assert_eq!(global.level, "time-sensitive");
        std::fs::write(d.join("rules"), "api now desktop\n").unwrap();
        let ruled = banner(&d);
        assert_eq!(ruled.title, "api needs you");
        assert_eq!(ruled.level, "active");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn permission_cmd_never_shows_a_path() {
        let t = |tool: &str, input: &str| transcript::PendingTool {
            tool: tool.into(),
            input: input.into(),
        };
        assert_eq!(
            permission_cmd(&t("Bash", "make migrate")).as_deref(),
            Some("make migrate")
        );
        assert_eq!(
            permission_cmd(&t("Edit", "/home/u/api/src/a.rs")).as_deref(),
            Some("Edit")
        );
        assert_eq!(permission_cmd(&t("Bash", " ")), None);
    }
}
