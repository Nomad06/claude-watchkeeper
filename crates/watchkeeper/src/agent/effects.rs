//! Doing a step the tick took: a ping through the senders, or a logbook entry.
//! Each settles its ledger claim and logs its event; no session text is logged.

use super::core::{self, ping_fields, read_session, sent_path, Effect, SlackThread};
use super::server::Outbox;
use super::slack;
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use wk_core::config::Config;
use wk_core::ledger::{self, Key};
use wk_core::localtime;
use wk_core::notify::{self, Banner, BannerOpts, Message, SendCtx};
use wk_core::proc::Runner;
use wk_core::schedule::Watch;
use wk_core::slack_app::{self, DigestEntry};
use wk_core::steps::{self, Channel};
use wk_core::{events, logbook, paths, rules, sessions, transcript};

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
    /// The agent's Socket Mode state; `None` in `agent --once`, which has no socket.
    pub socket: Option<&'a slack::SocketLive>,
}

impl EffectCtx<'_> {
    /// Whether a Mute button would work right now (rule 3): Slack accepted the
    /// app-level token and the socket that receives the click is connected.
    pub fn socket_live(&self) -> bool {
        self.socket.is_some_and(slack::SocketLive::is_live)
    }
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
        Effect::SlackAnswered {
            thread,
            attempt,
            answered_at,
            edit,
            reply,
        } => slack_answered(cx, thread, *attempt, *answered_at, (*edit, *reply), now),
        Effect::SlackDigest {
            date,
            digest_time,
            attempt,
        } => slack_digest(cx, date, digest_time, *attempt, now),
        Effect::SlackMuted {
            sid,
            channel,
            ts,
            original_text,
        } => slack_muted(cx, sid, channel, ts, original_text.as_deref(), now),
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
    let sp = SlackPing {
        sid,
        stamp,
        level,
        file: &file,
        now,
        folder: &w.folder,
        state: &w.state,
        reason: &w.reason,
        legacy_text: &msg.slack,
        socket_live: cx.socket_live(),
    };
    let ok = send_channels(
        &sc,
        cx.native,
        &cfg,
        channels,
        &msg,
        Some(&banner),
        Some(&sp),
    );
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

pub(crate) struct SlackPing<'a> {
    pub sid: &'a str,
    pub stamp: i64,
    pub level: u32,
    pub file: &'a Map<String, Value>,
    pub now: i64,
    pub folder: &'a str,
    pub state: &'a str,
    pub reason: &'a str,
    pub legacy_text: &'a str,
    /// `EffectCtx::socket_live` when the ping was built.
    pub socket_live: bool,
}

/// Sends `channels`, routing macOS `Desktop` pings through `post_notification` + 2s `ack`
/// with AppleScript fallback, and Slack through either app mode or legacy webhook mode.
pub(crate) fn send_channels(
    sc: &SendCtx,
    native: Option<&NativeDeliverer>,
    cfg: &Config,
    channels: &[Channel],
    legacy: &Message,
    banner: Option<&Banner>,
    slack_ping: Option<&SlackPing<'_>>,
) -> Vec<Channel> {
    channels
        .iter()
        .filter_map(|&ch| {
            let ok = match ch {
                Channel::Desktop => send_desktop(sc, native, cfg, legacy, banner),
                Channel::Slack => match slack_ping {
                    Some(sp) => send_slack(sc, cfg, sp),
                    None => notify::slack(sc, &legacy.slack),
                },
            };
            ok.then_some(ch)
        })
        .collect()
}

pub(crate) fn send_slack(sc: &SendCtx, cfg: &Config, sp: &SlackPing<'_>) -> bool {
    if cfg.get("slack_mode") != Some("app") {
        return notify::slack(sc, sp.legacy_text);
    }
    let Some((bot_token, channel)) = notify::slack_app_post_creds(sc) else {
        return false;
    };
    let minimal = cfg.get("notify_detail") == Some("minimal");
    if sp.state != "done" {
        if let Some(thread) = core::find_slack_thread(sc.root, sp.sid, sp.stamp, sp.now) {
            let folder_rules = rules::load(sc.root);
            let rule = rules::find(&folder_rules, sp.folder).filter(|r| r.when == rules::When::Now);
            let steps_list = steps::for_folder(cfg, rule);
            let last_slack = steps_list
                .iter()
                .enumerate()
                .filter(|(_, s)| s.channels.contains(&Channel::Slack))
                .map(|(i, s)| (i as u32 + 1, s))
                .max_by_key(|(lvl, _)| *lvl);
            let last_rem =
                last_slack
                    .filter(|(last_lvl, _)| sp.level < *last_lvl)
                    .map(|(_, last)| {
                        let at = sp.stamp + (last.minutes as i64) * 60;
                        localtime::hhmm(&core::local(at))
                    });
            let payload = slack_app::reminder_payload(
                &thread.channel,
                &thread.ts,
                sp.now.saturating_sub(sp.stamp),
                last_rem.as_deref(),
            );
            return slack::chat_post_message(&bot_token, &payload).is_ok();
        }
    }

    // The Mute button only while it can work (rule 3); its value is a random
    // token, never the session id (rule 4).
    let token = (sp.socket_live && slack_app::takes_mute_button(sp.file))
        .then(slack::mute_token)
        .flatten();
    let payload =
        slack_app::first_ping_payload(&channel, token.as_deref(), sp.file, sp.now, minimal);
    match slack::chat_post_message(&bot_token, &payload) {
        Ok(ts) => {
            let mut f = Map::new();
            f.insert("sid".into(), sp.sid.into());
            f.insert("stamp".into(), sp.stamp.into());
            f.insert("channel".into(), channel.into());
            f.insert("ts".into(), ts.clone().into());
            f.insert("thread_ts".into(), ts.into());
            f.insert("folder".into(), sp.folder.into());
            f.insert("state".into(), sp.state.into());
            f.insert("reason".into(), sp.reason.into());
            f.insert("first_wait".into(), sp.now.saturating_sub(sp.stamp).into());
            if let Some(t) = token {
                f.insert("token".into(), t.into());
            }
            let _ = events::append(sc.root, sp.now, "slack_posted", f);
            true
        }
        Err(_) => false,
    }
}

fn effect_send_ctx<'a>(cx: &'a EffectCtx) -> SendCtx<'a> {
    SendCtx {
        run: cx.run,
        root: cx.root,
        mac: cx.mac,
        keychain: cx.keychain,
    }
}

/// Edits the first message and replies in its thread: the parts in `owed`
/// (`edit`, `reply`). Each part that fails is owed again: the claim settles
/// `core::answered_outcome`, and the tick tries again later (`core::retry`).
/// The chip and the reply show the answer's time and wait, on every try.
fn slack_answered(
    cx: &EffectCtx,
    thread: &SlackThread,
    attempt: u32,
    answered_at: i64,
    owed: (bool, bool),
    now: i64,
) {
    let failed = |edit: bool, reply: bool| {
        let _ = ledger::settle(
            cx.root,
            &thread.sid,
            thread.stamp,
            Key::SlackAnswered,
            now,
            &core::answered_outcome(attempt, answered_at, edit, reply),
        );
    };
    let sc = effect_send_ctx(cx);
    let Some((bot_token, default_channel)) = notify::slack_app_post_creds(&sc) else {
        failed(owed.0, owed.1);
        return;
    };
    let channel = if thread.channel.is_empty() {
        default_channel
    } else {
        thread.channel.clone()
    };
    let cfg = Config::load(cx.root);
    let minimal = cfg.get("notify_detail") == Some("minimal");
    let file = read_session(&session_file(cx.root, &thread.sid));
    let answered_hhmm = localtime::hhmm(&core::local(answered_at));
    let total_wait = answered_at.saturating_sub(thread.stamp);
    let upd = slack_app::answered_update_payload(
        &channel,
        &thread.ts,
        file.as_ref(),
        &thread.folder,
        &thread.state,
        thread.is_permission,
        thread.first_wait,
        &answered_hhmm,
        total_wait,
        minimal,
    );
    let th = slack_app::answered_thread_payload(&channel, &thread.ts, total_wait);
    let edit_left = owed.0 && slack::chat_update(&bot_token, &upd).is_err();
    let reply_left = owed.1 && slack::chat_post_message(&bot_token, &th).is_err();
    if !edit_left && !reply_left {
        let _ = ledger::settle(
            cx.root,
            &thread.sid,
            thread.stamp,
            Key::SlackAnswered,
            now,
            "done",
        );
        let mut f = Map::new();
        f.insert("sid".into(), thread.sid.as_str().into());
        f.insert("stamp".into(), thread.stamp.into());
        f.insert("ts".into(), thread.ts.as_str().into());
        let _ = events::append(cx.root, now, "slack_answered", f);
    } else {
        failed(edit_left, reply_left);
    }
}

fn slack_muted(
    cx: &EffectCtx,
    sid: &str,
    channel: &str,
    ts: &str,
    original_text: Option<&str>,
    now: i64,
) {
    let sc = effect_send_ctx(cx);
    let Some((bot_token, _)) = notify::slack_app_post_creds(&sc) else {
        return;
    };
    let cfg = Config::load(cx.root);
    let minimal = cfg.get("notify_detail") == Some("minimal");
    let file = read_session(&session_file(cx.root, sid));
    let folder = file
        .as_ref()
        .and_then(|f| f.get("cwd").and_then(Value::as_str))
        .and_then(sessions::folder_name)
        .unwrap_or("session");
    let upd = slack_app::muted_update_payload(
        channel,
        ts,
        original_text,
        file.as_ref(),
        folder,
        now,
        minimal,
    );
    let _ = slack::chat_update(&bot_token, &upd);
}

/// Whether a folder's rule lets Slack hear of it: not `never`, and a `now`
/// rule with its own channels must list Slack (I5).
fn slack_allowed(folder_rules: &[rules::FolderRule], folder: &str) -> bool {
    match rules::find(folder_rules, folder) {
        Some(r) if r.when == rules::When::Never => false,
        Some(r) => r
            .channels
            .as_ref()
            .is_none_or(|chs| chs.contains(&Channel::Slack)),
        None => true,
    }
}

/// A day's digest lines: the logbook entries, then the live sessions with no
/// entry yet. An entry is done when the session ended (`reason: ended`) or
/// finished (`state: done`); an idle entry for a session still waiting or
/// working is still open (I2).
fn digest_entries(root: &Path, date: &str) -> Vec<DigestEntry> {
    let folder_rules = rules::load(root);
    let mut entries = Vec::new();
    let mut seen_sids = HashSet::new();
    let data_dir = root.join("logbook/data").join(date);
    if let Ok(rd) = std::fs::read_dir(&data_dir) {
        let mut items: Vec<(i64, String, DigestEntry)> = Vec::new();
        for e in rd.flatten() {
            let Some(m) = read_session(&e.path()) else {
                continue;
            };
            let Some(sid) = m
                .get("sid")
                .or_else(|| m.get("session_id"))
                .and_then(Value::as_str)
            else {
                continue;
            };
            seen_sids.insert(sid.to_string());
            let folder = m
                .get("folder")
                .and_then(Value::as_str)
                .map(String::from)
                .or_else(|| {
                    m.get("cwd")
                        .and_then(Value::as_str)
                        .and_then(sessions::folder_name)
                        .map(String::from)
                })
                .unwrap_or_else(|| "session".into());
            if !slack_allowed(&folder_rules, &folder) {
                continue;
            }
            let state = m
                .get("state")
                .and_then(Value::as_str)
                .unwrap_or("done")
                .to_string();
            let reason = m.get("reason").and_then(Value::as_str).unwrap_or("");
            let still_open = reason == "idle" && state != "done";
            // Privacy: only read status-line `mission`, never `mission_guess`.
            let mission = m
                .get("mission")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let next = m
                .get("next")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(String::from);
            let started = m.get("started_at").and_then(Value::as_i64).unwrap_or(0);
            items.push((
                started,
                sid.to_string(),
                DigestEntry {
                    folder,
                    state,
                    mission,
                    next,
                    still_open,
                },
            ));
        }
        items.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
        entries.extend(items.into_iter().map(|(_, _, e)| e));
    }

    if let Ok(rd) = std::fs::read_dir(root.join("sessions")) {
        let mut live_items: Vec<(i64, String, DigestEntry)> = Vec::new();
        for e in rd.flatten() {
            let Some(name) = e.file_name().into_string().ok() else {
                continue;
            };
            let Some(sid) = name.strip_suffix(".json") else {
                continue;
            };
            if seen_sids.contains(sid) {
                continue;
            }
            let Some(m) = read_session(&e.path()) else {
                continue;
            };
            if m.get("sdk") == Some(&Value::Bool(true)) {
                continue;
            }
            let state = m.get("state").and_then(Value::as_str).unwrap_or("idle");
            if state == "ended" {
                continue;
            }
            let updated = m.get("updated_at").and_then(Value::as_i64).unwrap_or(0);
            if core::day(updated) != date {
                continue;
            }
            let folder = m
                .get("cwd")
                .and_then(Value::as_str)
                .and_then(sessions::folder_name)
                .unwrap_or("session")
                .to_string();
            if !slack_allowed(&folder_rules, &folder) {
                continue;
            }
            let mission = m
                .get("mission")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let next = m
                .get("next")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(String::from);
            live_items.push((
                updated,
                sid.to_string(),
                DigestEntry {
                    folder,
                    state: state.to_string(),
                    mission,
                    next,
                    still_open: state != "done",
                },
            ));
        }
        live_items.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
        entries.extend(live_items.into_iter().map(|(_, _, e)| e));
    }
    entries
}

/// How today's digest claim ended: `sent`, `empty` or `failed:<attempt>`.
fn settle_digest(root: &Path, now: i64, outcome: &str) {
    let _ = std::fs::write(core::digest_path(root, now), format!("{now} {outcome}\n"));
}

fn slack_digest(cx: &EffectCtx, date: &str, digest_time: &str, attempt: u32, now: i64) {
    let entries = digest_entries(cx.root, date);
    if entries.is_empty() {
        settle_digest(cx.root, now, "empty");
        return;
    }
    let sc = effect_send_ctx(cx);
    let Some((bot_token, channel)) = notify::slack_app_post_creds(&sc) else {
        settle_digest(cx.root, now, &format!("failed:{attempt}"));
        return;
    };
    let cfg = Config::load(cx.root);
    let minimal = cfg.get("notify_detail") == Some("minimal");
    let tm = core::local(now);
    let payload = slack_app::digest_payload(&channel, &tm, digest_time, &entries, minimal);
    let ok = slack::chat_post_message(&bot_token, &payload).is_ok();
    let outcome = if ok {
        "sent".to_string()
    } else {
        format!("failed:{attempt}")
    };
    settle_digest(cx.root, now, &outcome);
    let mut f = Map::new();
    f.insert("date".into(), date.into());
    f.insert("count".into(), (entries.len() as u64).into());
    f.insert("ok".into(), ok.into());
    let _ = events::append(cx.root, now, "digest_sent", f);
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
            socket: None,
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

    #[test]
    fn the_digest_counts_ended_as_done_and_keeps_folder_rules() {
        let d = tmp("digest");
        // Ended sessions, written the way the hook and the agent write them.
        for (sid, folder) in [("s-2", "infra"), ("s-3", "billing"), ("s-4", "web")] {
            std::fs::write(
                d.join("sessions").join(format!("{sid}.json")),
                json!({"session_id": sid, "cwd": format!("/home/u/{folder}"), "state": "ended",
                       "mission": format!("{folder} work"), "next": "ship it",
                       "started_at": S0 - 600, "updated_at": S0, "turn_ended_at": S0 - 60})
                .to_string(),
            )
            .unwrap();
            logbook::write(&d, sid, "ended", S0 + 60, None).unwrap();
        }
        std::fs::write(d.join("rules"), "billing never\nweb now desktop\n").unwrap();
        let got = digest_entries(&d, &core::day(S0 + 60));
        let lines: Vec<(&str, &str, bool)> = got
            .iter()
            .map(|e| (e.folder.as_str(), e.state.as_str(), e.still_open))
            .collect();
        assert_eq!(
            lines,
            [("infra", "ended", false), ("api", "needs-you", true)],
            "{got:?}"
        );
        std::fs::remove_dir_all(d).unwrap();
    }

    /// A fake Slack Web API on loopback: records each call; `chat.update`
    /// answers `ok` only while `update_ok` is set.
    struct FakeSlack {
        base: String,
        calls: Arc<Mutex<Vec<(String, Value)>>>,
        update_ok: Arc<std::sync::atomic::AtomicBool>,
    }

    impl FakeSlack {
        fn start() -> FakeSlack {
            use std::io::Read;
            use std::sync::atomic::{AtomicBool, Ordering};
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://127.0.0.1:{}/api", l.local_addr().unwrap().port());
            let calls = Arc::new(Mutex::new(Vec::new()));
            let update_ok = Arc::new(AtomicBool::new(false));
            let (c, u) = (calls.clone(), update_ok.clone());
            std::thread::spawn(move || {
                for s in l.incoming() {
                    let Ok(mut s) = s else { break };
                    let mut raw = Vec::new();
                    let mut buf = [0u8; 4096];
                    let (head, body) = loop {
                        let n = s.read(&mut buf).unwrap_or(0);
                        if n == 0 {
                            break (String::new(), Vec::new());
                        }
                        raw.extend_from_slice(&buf[..n]);
                        let Some(i) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
                            continue;
                        };
                        let head = String::from_utf8_lossy(&raw[..i]).to_string();
                        let len = head
                            .lines()
                            .find_map(|l| {
                                let (k, v) = l.split_once(':')?;
                                k.eq_ignore_ascii_case("content-length")
                                    .then(|| v.trim().parse::<usize>().ok())?
                            })
                            .unwrap_or(0);
                        let mut body = raw[i + 4..].to_vec();
                        while body.len() < len {
                            let n = s.read(&mut buf).unwrap_or(0);
                            if n == 0 {
                                break;
                            }
                            body.extend_from_slice(&buf[..n]);
                        }
                        break (head, body);
                    };
                    let method = head
                        .split_whitespace()
                        .nth(1)
                        .and_then(|p| p.rsplit('/').next())
                        .unwrap_or("")
                        .to_string();
                    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                    c.lock().unwrap().push((method.clone(), v));
                    let reply = if method == "chat.update" && !u.load(Ordering::SeqCst) {
                        r#"{"ok":false,"error":"message_not_found"}"#.to_string()
                    } else {
                        r#"{"ok":true,"ts":"1764850000.0009"}"#.to_string()
                    };
                    let _ = s.write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                            reply.len()
                        )
                        .as_bytes(),
                    );
                }
            });
            FakeSlack {
                base,
                calls,
                update_ok,
            }
        }

        fn methods(&self) -> Vec<String> {
            self.calls
                .lock()
                .unwrap()
                .iter()
                .map(|(m, _)| m.clone())
                .collect()
        }
    }

    #[test]
    fn a_failed_answered_edit_is_tried_again_alone_with_the_answer_time() {
        let srv = FakeSlack::start();
        slack::test_base::set(Some(srv.base.clone()));
        let now = 1_764_850_000;
        let s0 = now - 600;
        let d = tmp("answered-retry");
        std::fs::create_dir_all(d.join("state")).unwrap();
        std::fs::create_dir_all(d.join("secrets")).unwrap();
        std::fs::write(d.join("state/agent_since"), "0\n").unwrap();
        std::fs::write(d.join("config"), "notify=slack\nslack_mode=app\n").unwrap();
        std::fs::write(d.join("secrets/slack-bot-token"), "xoxb-test-000000\n").unwrap();
        std::fs::write(d.join("secrets/slack-channel"), "C0123456789\n").unwrap();
        let mut f = Map::new();
        f.insert("sid".into(), "s-1".into());
        f.insert("stamp".into(), s0.into());
        f.insert("channel".into(), "C0123456789".into());
        f.insert("ts".into(), "1764849400.0001".into());
        f.insert("thread_ts".into(), "1764849400.0001".into());
        f.insert("folder".into(), "api".into());
        f.insert("state".into(), "needs-you".into());
        f.insert("reason".into(), "question".into());
        f.insert("first_wait".into(), 0.into());
        events::append(&d, s0, "slack_posted", f).unwrap();
        // The user answers: the session works again.
        std::fs::write(
            d.join("sessions/s-1.json"),
            json!({"session_id": "s-1", "cwd": "/home/u/api", "state": "working",
                   "mission": "secret mission", "updated_at": now - 5, "turn_ended_at": s0})
            .to_string(),
        )
        .unwrap();
        let answered = |t: &core::Tick| -> Vec<Effect> {
            t.effects
                .iter()
                .filter(|e| matches!(e, Effect::SlackAnswered { .. }))
                .cloned()
                .collect()
        };
        let mut c = core::Core::new(d.clone());

        // The edit fails and the thread reply goes through.
        let first = answered(&c.tick(now));
        assert_eq!(first.len(), 1);
        with(&d, Ok(Vec::new()), |cx| perform(cx, &first[0], now));
        assert_eq!(srv.methods(), ["chat.update", "chat.postMessage"]);
        let done = |d: &Path| day_events(d).iter().any(|e| e["kind"] == "slack_answered");
        assert!(!done(&d), "answered while the edit still failed");

        // Five minutes later only the edit is tried again, and its chip shows
        // the answer's time and wait, not the retry's.
        srv.update_ok
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let later = now + core::SLACK_RETRY;
        let again = answered(&c.tick(later));
        assert_eq!(again.len(), 1, "the edit was not tried again");
        with(&d, Ok(Vec::new()), |cx| perform(cx, &again[0], later));
        assert_eq!(
            srv.methods(),
            ["chat.update", "chat.postMessage", "chat.update"]
        );
        let edit = srv.calls.lock().unwrap()[2].1.clone();
        let chip = wk_core::copy::slack_answered_chip(&localtime::hhmm(&core::local(now)), "10m");
        assert_eq!(edit["blocks"][1]["elements"][0]["text"], chip.as_str());
        let r = ledger::records(&d, "s-1", s0, later);
        assert_eq!(r[0].outcome.as_deref(), Some("done"));
        assert!(done(&d));
        assert!(answered(&c.tick(later + 600)).is_empty());
        slack::test_base::set(None);
        std::fs::remove_dir_all(d).unwrap();
    }
}
