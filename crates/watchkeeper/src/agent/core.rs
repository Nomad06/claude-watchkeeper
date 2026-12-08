//! One tick of the agent: read the files, plan, take each step in the ledger,
//! log the skips, plan again. Sending and writing are the caller's (`effects`).

use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use wk_core::api::{ChannelRow, Sent, Signals, Slack};
use wk_core::config::Config;
use wk_core::ledger::{self, Key, Record};
use wk_core::localtime::{self, Tm};
use wk_core::proc::{self, Runner};
use wk_core::schedule::{self, Action, Inputs, Plan, Trigger, Watch};
use wk_core::steps::{self, Channel};
use wk_core::{events, logbook, notify, paths, rules, settings};

/// The scheduler ignores stamps older than this (`schedule::plan`).
const WEEK: i64 = 604_800;
/// The most bytes read from one session file.
const MAX_FILE: u64 = 1 << 20;
/// A failed Slack edit or digest is tried again after this long ...
pub(crate) const SLACK_RETRY: i64 = 300;
/// ... at most this many times in all.
pub(crate) const SLACK_ATTEMPTS: u32 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SlackThread {
    pub sid: String,
    pub stamp: i64,
    pub channel: String,
    pub ts: String,
    pub posted_at: i64,
    pub first_wait: i64,
    pub folder: String,
    pub state: String,
    pub is_permission: bool,
}

/// What a tick leaves to `effects::perform`: a step taken, not yet done.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    Ping {
        sid: String,
        stamp: i64,
        key: Key,
        level: u32,
        minutes: u64,
        trigger: Trigger,
        channels: Vec<Channel>,
    },
    Logbook {
        sid: String,
        stamp: i64,
        ended: bool,
    },
    /// `attempt` counts from 1. `answered_at` is when the agent first saw the
    /// answer: the chip and the reply show it on every try. `edit` and `reply`
    /// are the parts still owed; a failure settles them with `answered_outcome`.
    SlackAnswered {
        thread: SlackThread,
        attempt: u32,
        answered_at: i64,
        edit: bool,
        reply: bool,
    },
    SlackDigest {
        date: String,
        digest_time: String,
        attempt: u32,
    },
    SlackMuted {
        sid: String,
        channel: String,
        ts: String,
        original_text: Option<String>,
    },
}

pub struct Tick {
    /// The plan after this tick's steps were taken: what comes next.
    pub plan: Plan,
    /// The steps this tick took, to perform now.
    pub effects: Vec<Effect>,
    /// The session files read: the service's poll decides on them.
    pub watches: Vec<Watch>,
}

pub struct Core {
    pub root: PathBuf,
    /// `(sid, stamp, level)` already logged as `ping_scheduled`.
    announced: HashSet<(String, i64, u32)>,
    /// The local day housekeeping last ran.
    housekept: Option<String>,
}

/// Local time; UTC when the C library can't convert.
pub(crate) fn local(at: i64) -> Tm {
    localtime::local(at).unwrap_or_else(|| localtime::utc(at))
}

pub(crate) fn day(at: i64) -> String {
    localtime::ymd(&local(at))
}

pub(crate) fn compact_day(at: i64) -> String {
    localtime::ymd_compact(&local(at))
}

fn is_day(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b.iter().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
}

/// Digits only, else `None`.
pub(crate) fn read_epoch(p: &Path) -> Option<i64> {
    let text = std::fs::read_to_string(p).ok()?;
    let t = text.trim();
    if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    t.parse().ok()
}

/// `state/agent_since`: written with `now` at the first tick, then kept. A
/// missing, empty or unreadable file is written again with `now` (ruling
/// R2-23), so that tick drops older stamps like a first start, and the agent
/// pings from then on. Always a temp file and a rename: never an empty file.
fn agent_since(root: &Path, now: i64) -> i64 {
    let p = root.join("state/agent_since");
    if let Some(at) = read_epoch(&p) {
        return at;
    }
    let state = root.join("state");
    let _ = std::fs::create_dir_all(&state);
    let tmp = state.join(format!(".agent_since.{}", std::process::id()));
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o644)
        .open(&tmp)
        .and_then(|mut f| f.write_all(format!("{now}\n").as_bytes()))
        .and_then(|()| std::fs::rename(&tmp, &p));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    now
}

pub(crate) fn sent_path(root: &Path, now: i64) -> PathBuf {
    root.join(format!("state/sent-{}", compact_day(now)))
}

/// Lines in today's `state/sent-YYYYMMDD`, as `wc -l` counts them.
pub(crate) fn sent_today(root: &Path, now: i64) -> u64 {
    std::fs::read(sent_path(root, now))
        .map_or(0, |b| b.iter().filter(|c| **c == b'\n').count() as u64)
}

/// The session files the scheduler can use: ids `dispatch.sh` accepts, and an
/// `updated_at` it can read.
pub(crate) fn read_watches(root: &Path) -> Vec<Watch> {
    let Ok(rd) = std::fs::read_dir(root.join("sessions")) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let name = e.file_name();
        let Some(sid) = name.to_str().and_then(|n| n.strip_suffix(".json")) else {
            continue;
        };
        if !logbook::safe_id(sid) {
            continue;
        }
        if let Some(w) = read_session(&e.path()).and_then(|m| Watch::from_file(sid, &m)) {
            out.push(w);
        }
    }
    out.sort_by(|a, b| a.sid.cmp(&b.sid));
    out
}

pub(crate) fn read_session(p: &Path) -> Option<Map<String, Value>> {
    let mut bytes = Vec::new();
    std::fs::File::open(p)
        .ok()?
        .take(MAX_FILE)
        .read_to_end(&mut bytes)
        .ok()?;
    match serde_json::from_slice(&bytes) {
        Ok(Value::Object(m)) => Some(m),
        _ => None,
    }
}

/// What the agent's own events say was taken (ruling R2-3), and which steps
/// were already announced.
#[derive(Default)]
struct Seen {
    records: HashMap<(String, i64), Vec<Record>>,
    announced: Vec<(String, i64, u32)>,
    slack_threads: HashMap<(String, i64), SlackThread>,
    slack_answered: HashSet<(String, i64)>,
}

impl Seen {
    /// Adds a record unless its key is already there (the first one stands).
    fn push(&mut self, sid: &str, stamp: i64, r: Record) {
        let v = self.records.entry((sid.to_string(), stamp)).or_default();
        if !v.iter().any(|x| x.key == r.key) {
            v.push(r);
        }
    }

    fn add(&mut self, e: &Value) -> Option<()> {
        let kind = e.get("kind")?.as_str()?;
        let sid = e.get("sid")?.as_str()?;
        let stamp = e.get("stamp")?.as_i64()?;
        let at = e.get("at")?.as_i64()?;
        let level = || u32::try_from(e.get("level")?.as_u64()?).ok();
        let catch_up = e.get("catch_up") == Some(&Value::Bool(true));
        let step = |n| {
            if catch_up {
                Key::CatchUp(n)
            } else {
                Key::Step(n)
            }
        };
        let (key, outcome) = match kind {
            "ping_scheduled" => {
                self.announced.push((sid.to_string(), stamp, level()?));
                return Some(());
            }
            "slack_posted" => {
                let ts = e.get("ts")?.as_str()?.to_string();
                let channel = e
                    .get("channel")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let folder = e
                    .get("folder")
                    .and_then(Value::as_str)
                    .unwrap_or("session")
                    .to_string();
                let state = e
                    .get("state")
                    .and_then(Value::as_str)
                    .unwrap_or("needs-you")
                    .to_string();
                let is_permission = e.get("reason").and_then(Value::as_str) == Some("permission");
                let first_wait = e
                    .get("first_wait")
                    .and_then(Value::as_i64)
                    .unwrap_or_else(|| at.saturating_sub(stamp));
                self.slack_threads.insert(
                    (sid.to_string(), stamp),
                    SlackThread {
                        sid: sid.to_string(),
                        stamp,
                        channel,
                        ts,
                        posted_at: at,
                        first_wait,
                        folder,
                        state,
                        is_permission,
                    },
                );
                return Some(());
            }
            "slack_answered" => {
                self.slack_answered.insert((sid.to_string(), stamp));
                (Key::SlackAnswered, "done".to_string())
            }
            "ping_sent" => {
                let chs: Vec<&str> = e
                    .get("channels")?
                    .as_array()?
                    .iter()
                    .filter_map(Value::as_str)
                    .collect();
                (step(level()?), format!("sent:{}", chs.join("+")))
            }
            "ping_skipped" => (step(level()?), e.get("why")?.as_str()?.to_string()),
            "logbook" if e.get("reason").and_then(Value::as_str) == Some("ended") => {
                (Key::Ended, "done".to_string())
            }
            "logbook" => (Key::Logbook, "done".to_string()),
            _ => return None,
        };
        self.push(
            sid,
            stamp,
            Record {
                key,
                at,
                outcome: Some(outcome),
            },
        );
        Some(())
    }
}

/// The `events/YYYY-MM-DD.jsonl` files from `from` through `to`, oldest first.
fn event_files(root: &Path, from: &str, to: &str) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(root.join("events")) else {
        return Vec::new();
    };
    let mut v: Vec<PathBuf> = rd
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_str()
                .and_then(|n| n.strip_suffix(".jsonl"))
                .is_some_and(|d| is_day(d) && d >= from && d <= to)
        })
        .map(|e| e.path())
        .collect();
    v.sort();
    v
}

fn lines(p: &Path) -> Vec<Value> {
    std::fs::read_to_string(p)
        .map(|t| {
            t.lines()
                .filter_map(|l| serde_json::from_str(l).ok())
                .collect()
        })
        .unwrap_or_default()
}

/// Reads every daily events file from the oldest stamp the scheduler keeps
/// through today (at most 8, given the 7-day cutoff).
fn read_seen(root: &Path, now: i64, watches: &[Watch], since: i64, app_mode: bool) -> Seen {
    let mut seen = Seen::default();
    let oldest = watches
        .iter()
        .filter(|w| !w.sdk && w.stamp >= since && now.saturating_sub(w.stamp) <= WEEK)
        .map(|w| w.stamp)
        .min();
    let from = if app_mode {
        let week_back = now.saturating_sub(WEEK).max(since);
        Some(oldest.map_or(week_back, |o| o.min(week_back)))
    } else {
        oldest
    };
    if let Some(start) = from {
        for p in event_files(root, &day(start), &day(now)) {
            for e in lines(&p) {
                seen.add(&e);
            }
        }
    }
    seen
}

/// The session a Mute button's token was posted for: a `slack_posted` event
/// of the last week that carries it. Slack only ever sees the token (rule 4).
pub(crate) fn sid_for_mute_token(root: &Path, token: &str, now: i64) -> Option<String> {
    let from = day(now.saturating_sub(WEEK));
    event_files(root, &from, &day(now))
        .iter()
        .rev()
        .flat_map(|p| lines(p).into_iter().rev())
        .find(|e| {
            e.get("kind").and_then(Value::as_str) == Some("slack_posted")
                && e.get("token").and_then(Value::as_str) == Some(token)
        })
        .and_then(|e| e.get("sid").and_then(Value::as_str).map(String::from))
        .filter(|sid| logbook::safe_id(sid))
}

/// `failed:<n>` (or the older plain `failed`, one attempt): `n`.
pub(crate) fn failed_attempts(outcome: &str) -> Option<u32> {
    match outcome {
        "failed" => Some(1),
        o => o.strip_prefix("failed:")?.split(':').next()?.parse().ok(),
    }
}

/// An `sa` claim's outcome after a failed try:
/// `failed:<attempt>:<answered_at>:<left>`, `left` being the parts still owed
/// (`edit`, `reply` or `edit+reply`). No spaces: the ledger keeps one word.
pub(crate) fn answered_outcome(attempt: u32, answered_at: i64, edit: bool, reply: bool) -> String {
    let left = match (edit, reply) {
        (true, false) => "edit",
        (false, true) => "reply",
        _ => "edit+reply",
    };
    format!("failed:{attempt}:{answered_at}:{left}")
}

/// What a failed `sa` claim still owes: `(answered_at, edit, reply)`. A bare
/// `failed:<n>` owes both, answered at the claim's `at`.
pub(crate) fn answer_left(at: i64, outcome: &str) -> (i64, bool, bool) {
    let mut it = outcome.split(':').skip(2);
    let answered_at = it.next().and_then(|a| a.parse().ok()).unwrap_or(at);
    match it.next() {
        Some("edit") => (answered_at, true, false),
        Some("reply") => (answered_at, false, true),
        _ => (answered_at, true, true),
    }
}

/// What to do about a Slack step already claimed: try it again (the next
/// attempt), wait until a retry is due, or nothing (done, or out of tries).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Retry {
    Now(u32),
    At(i64),
    No,
}

/// `at` and `outcome` of a claim: a failure with tries left retries
/// `SLACK_RETRY` after it; anything else stays as it is.
pub(crate) fn retry(at: i64, outcome: Option<&str>, now: i64) -> Retry {
    match outcome.and_then(failed_attempts) {
        Some(n) if n < SLACK_ATTEMPTS && now >= at.saturating_add(SLACK_RETRY) => Retry::Now(n + 1),
        Some(n) if n < SLACK_ATTEMPTS => Retry::At(at.saturating_add(SLACK_RETRY)),
        _ => Retry::No,
    }
}

/// Finds the `slack_posted` thread metadata for `(sid, stamp)` if present.
pub(crate) fn find_slack_thread(
    root: &Path,
    sid: &str,
    stamp: i64,
    now: i64,
) -> Option<SlackThread> {
    let mut seen = Seen::default();
    for p in event_files(root, &day(stamp), &day(now)) {
        for e in lines(&p) {
            seen.add(&e);
        }
    }
    seen.slack_threads.remove(&(sid.to_string(), stamp))
}

/// The ledger's records of `(sid, stamp)` and the events', the ledger's
/// winning for a key both hold. Read again on every call.
fn records(root: &Path, now: i64, seen: &Seen, sid: &str, stamp: i64) -> Vec<Record> {
    let mut v = ledger::records(root, sid, stamp, now);
    if let Some(ev) = seen.records.get(&(sid.to_string(), stamp)) {
        for r in ev {
            if !v.iter().any(|x| x.key == r.key) {
                v.push(r.clone());
            }
        }
    }
    v
}

/// The latest step taken for `(sid, stamp)`, from the ledger and the agent's
/// own events (ruling R2-3); 0 when none is.
pub(crate) fn taken_level(root: &Path, now: i64, sid: &str, stamp: i64) -> u32 {
    let mut seen = Seen::default();
    for p in event_files(root, &day(stamp), &day(now)) {
        for e in lines(&p) {
            seen.add(&e);
        }
    }
    records(root, now, &seen, sid, stamp)
        .iter()
        .filter_map(|r| match r.key {
            Key::Step(n) => Some(n),
            _ => None,
        })
        .max()
        .unwrap_or(0)
}

/// A claim file that holds `{at}` alone: taken, never settled.
fn unsettled(p: &Path) -> bool {
    std::fs::read_to_string(p).is_ok_and(|t| {
        let t = t.trim();
        !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit())
    })
}

/// At service start, holding the lock (Decision 2): removes the agent's own
/// claims that never settled (content `{at}` alone), so the first tick takes
/// them again: the steps of live sessions, every Slack "answered" claim
/// (`sa`, whatever its stamp) and the daily summaries (`state/digest-*`).
/// `dispatch.sh`'s (`{at} bash`) and settled claims stay. Returns how many went.
pub(crate) fn drop_unsettled(root: &Path, now: i64) -> usize {
    let mut n = 0;
    for w in read_watches(root) {
        for r in ledger::records(root, &w.sid, w.stamp, now) {
            let p = ledger::path(root, &w.sid, w.stamp, r.key);
            if r.outcome.is_none() && unsettled(&p) && std::fs::remove_file(&p).is_ok() {
                n += 1;
            }
        }
    }
    let claims = |dir: &Path, keep: &dyn Fn(&str) -> bool| -> Vec<PathBuf> {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_name().to_str().is_some_and(keep))
            .map(|e| e.path())
            .collect()
    };
    let answered = claims(&root.join("state/pings"), &|name| {
        !name.starts_with('.') && name.ends_with("@sa")
    });
    let digests = claims(&root.join("state"), &|name| name.starts_with("digest-"));
    for p in answered.into_iter().chain(digests) {
        if unsettled(&p) && std::fs::remove_file(&p).is_ok() {
            n += 1;
        }
    }
    n
}

/// Takes a step. A ledger that can't be written fails open, as in
/// `dispatch.sh` (rule 6): the events still keep the step from repeating.
fn take(root: &Path, sid: &str, stamp: i64, key: Key, now: i64) -> bool {
    match ledger::claim(root, sid, stamp, key, now) {
        Ok(taken) => taken,
        Err(_) => !ledger::path(root, sid, stamp, key).exists(),
    }
}

pub(crate) fn ping_fields(sid: &str, folder: &str, stamp: i64, level: u32) -> Map<String, Value> {
    let mut f = Map::new();
    f.insert("sid".into(), sid.into());
    f.insert("folder".into(), folder.into());
    f.insert("stamp".into(), stamp.into());
    f.insert("level".into(), level.into());
    f
}

impl Core {
    pub fn new(root: PathBuf) -> Core {
        Core {
            root,
            announced: HashSet::new(),
            housekept: None,
        }
    }

    pub fn tick(&mut self, now: i64) -> Tick {
        let root = self.root.clone();
        let root = root.as_path();
        // 1. the inputs
        let since = agent_since(root, now);
        let disabled = root.join("disabled").exists();
        let cfg = Config::load(root);
        let app_mode = cfg.get("slack_mode") == Some("app");
        let folder_rules = rules::load(root);
        let paused_until = read_epoch(&root.join("state/pause_until"));
        let sent = sent_today(root, now);
        let watches = read_watches(root);
        // 2. what was taken: the ledger and the events
        let mut seen = read_seen(root, now, &watches, since, app_mode);
        let muted = |sid: &str| paths::mute_path(root, sid).exists();
        let local_fn = |at: i64| local(at);
        let plan_now = |seen: &Seen| {
            let recs = |sid: &str, stamp: i64| records(root, now, seen, sid, stamp);
            schedule::plan(
                &Inputs {
                    now,
                    cfg: &cfg,
                    rules: &folder_rules,
                    disabled,
                    paused_until,
                    sent_today: sent,
                    agent_since: since,
                    local: &local_fn,
                    muted: &muted,
                    records: &recs,
                },
                &watches,
            )
        };
        // 3. the plan
        let first = plan_now(&seen);
        let folder = |sid: &str| {
            watches
                .iter()
                .find(|w| w.sid == sid)
                .map_or("session", |w| w.folder.as_str())
        };
        // 4-6. take each step; log the skips; the rest is for `effects`
        let mut effects = Vec::new();
        for a in first.actions {
            let (sid, stamp, key) = match &a {
                Action::Ping {
                    sid, stamp, key, ..
                }
                | Action::Skip {
                    sid, stamp, key, ..
                } => (sid.clone(), *stamp, *key),
                Action::Logbook { sid, stamp, ended } => (
                    sid.clone(),
                    *stamp,
                    if *ended { Key::Ended } else { Key::Logbook },
                ),
            };
            if !take(root, &sid, stamp, key, now) {
                continue;
            }
            let mut outcome = None;
            match a {
                Action::Skip { level, why, .. } => {
                    let _ = ledger::settle(root, &sid, stamp, key, now, why.word());
                    let mut f = ping_fields(&sid, folder(&sid), stamp, level);
                    f.insert("why".into(), why.word().into());
                    if matches!(key, Key::CatchUp(_)) {
                        f.insert("catch_up".into(), true.into());
                    }
                    let _ = events::append(root, now, "ping_skipped", f);
                    outcome = Some(why.word().to_string());
                }
                Action::Ping {
                    sid,
                    stamp,
                    key,
                    level,
                    minutes,
                    trigger,
                    channels,
                } => effects.push(Effect::Ping {
                    sid,
                    stamp,
                    key,
                    level,
                    minutes,
                    trigger,
                    channels,
                }),
                Action::Logbook { sid, stamp, ended } => {
                    effects.push(Effect::Logbook { sid, stamp, ended })
                }
            }
            // The ledger holds it too; this covers a ledger that couldn't be written.
            seen.push(
                &sid,
                stamp,
                Record {
                    key,
                    at: now,
                    outcome,
                },
            );
        }
        // 7. plan again: what comes after the steps just taken (ruling R2-8)
        let mut plan = plan_now(&seen);
        self.announce(&plan, &watches, &seen, now);
        // 7b. Slack app mode: detect answered threads and schedule daily digest.
        if app_mode && !disabled {
            let mut open_threads: Vec<&SlackThread> = seen
                .slack_threads
                .values()
                .filter(|t| {
                    matches!(t.state.as_str(), "needs-you" | "blocked")
                        && t.stamp >= since
                        && now.saturating_sub(t.stamp) <= WEEK
                        && !seen.slack_answered.contains(&(t.sid.clone(), t.stamp))
                })
                .collect();
            open_threads.sort_by(|a, b| a.sid.cmp(&b.sid).then(a.stamp.cmp(&b.stamp)));
            let mut retry_at: Option<i64> = None;
            for t in open_threads {
                let w = watches.iter().find(|w| w.sid == t.sid);
                let waiting = w.is_some_and(|w| {
                    w.stamp == t.stamp && matches!(w.state.as_str(), "needs-you" | "blocked")
                });
                // A session that ended, or whose file is gone, was not
                // answered: its thread gets nothing (M6), and nothing is claimed.
                let answered = w.is_some_and(|w| w.state != "ended");
                if waiting || !answered {
                    continue;
                }
                let (attempt, (answered_at, edit, reply)) =
                    if take(root, &t.sid, t.stamp, Key::SlackAnswered, now) {
                        (1, (now, true, true))
                    } else {
                        let Some(rec) = ledger::records(root, &t.sid, t.stamp, now)
                            .into_iter()
                            .find(|r| r.key == Key::SlackAnswered)
                        else {
                            continue;
                        };
                        let outcome = rec.outcome.as_deref().unwrap_or("");
                        match retry(rec.at, rec.outcome.as_deref(), now) {
                            Retry::Now(n)
                                if ledger::release(root, &t.sid, t.stamp, Key::SlackAnswered)
                                    .is_ok()
                                    && take(root, &t.sid, t.stamp, Key::SlackAnswered, now) =>
                            {
                                (n, answer_left(rec.at, outcome))
                            }
                            Retry::At(at) => {
                                retry_at = Some(retry_at.map_or(at, |r| r.min(at)));
                                continue;
                            }
                            _ => continue,
                        }
                    };
                effects.push(Effect::SlackAnswered {
                    thread: t.clone(),
                    attempt,
                    answered_at,
                    edit,
                    reply,
                });
            }

            if steps::channels(&cfg).contains(&Channel::Slack) {
                if let Some((hh, mm)) = cfg.get("digest").and_then(settings::parse_digest) {
                    let tm = local(now);
                    let into_day = i64::from(tm.hour) * 3600
                        + i64::from(tm.minute) * 60
                        + i64::from(tm.second);
                    let digest_due = (now - into_day) + i64::from(hh) * 3600 + i64::from(mm) * 60;
                    if now < digest_due {
                        retry_at = Some(retry_at.map_or(digest_due, |r| r.min(digest_due)));
                    } else if digest_due >= since {
                        match claim_digest(root, now) {
                            Retry::Now(attempt) => effects.push(Effect::SlackDigest {
                                date: day(now),
                                digest_time: format!("{hh:02}:{mm:02}"),
                                attempt,
                            }),
                            Retry::At(at) => retry_at = Some(retry_at.map_or(at, |r| r.min(at))),
                            Retry::No => {}
                        }
                    }
                }
            }
            if let Some(at) = retry_at {
                plan.wake_at = Some(plan.wake_at.map_or(at, |w| w.min(at)));
            }
        }
        // 8. housekeeping, once per local day
        let today = day(now);
        if self.housekept.as_deref() != Some(today.as_str()) {
            let threads: HashSet<(String, i64)> = seen.slack_threads.keys().cloned().collect();
            housekeep(root, now, &cfg, &watches, &threads);
            self.housekept = Some(today);
        }
        Tick {
            plan,
            effects,
            watches,
        }
    }

    /// Logs `ping_scheduled` once per `(sid, stamp, level)`, across restarts.
    fn announce(&mut self, plan: &Plan, watches: &[Watch], seen: &Seen, now: i64) {
        self.announced.extend(seen.announced.iter().cloned());
        self.announced
            .retain(|(sid, stamp, _)| watches.iter().any(|w| &w.sid == sid && w.stamp == *stamp));
        for (sid, chain) in &plan.chains {
            let (Some((level, due)), Some(w)) =
                (chain.next, watches.iter().find(|w| &w.sid == sid))
            else {
                continue;
            };
            if !self.announced.insert((sid.clone(), w.stamp, level)) {
                continue;
            }
            let chs: Vec<Value> = chain
                .steps
                .iter()
                .find(|s| s.level == level)
                .map(|s| s.channels.iter().map(|c| c.word().into()).collect())
                .unwrap_or_default();
            let mut f = ping_fields(sid, &w.folder, w.stamp, level);
            f.insert("due".into(), due.into());
            f.insert("channels".into(), chs.into());
            let _ = events::append(&self.root, now, "ping_scheduled", f);
        }
    }
}

/// `state/digest-YYYYMMDD`: today's digest claim. It holds `{at}` while
/// the send is under way, then `{at} sent`, `{at} empty` or
/// `{at} failed:<n>` (`effects::settle_digest`).
pub(crate) fn digest_path(root: &Path, now: i64) -> PathBuf {
    root.join("state")
        .join(format!("digest-{}", compact_day(now)))
}

/// Takes today's digest (`Retry::Now(1)`), or takes it again once a failed
/// send is due for a retry.
fn claim_digest(root: &Path, now: i64) -> Retry {
    if std::fs::create_dir_all(root.join("state")).is_err() {
        return Retry::No;
    }
    let path = digest_path(root, now);
    let fresh = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o644)
        .open(&path);
    match fresh {
        Ok(mut f) => {
            let _ = f.write_all(format!("{now}\n").as_bytes());
            return Retry::Now(1);
        }
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Retry::No,
        Err(_) => {}
    }
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let mut it = text.split_whitespace();
    let Some(at) = it.next().and_then(|a| a.parse::<i64>().ok()) else {
        return Retry::No;
    };
    match retry(at, it.next(), now) {
        Retry::Now(n) if std::fs::write(&path, format!("{now}\n")).is_ok() => Retry::Now(n),
        Retry::Now(_) => Retry::No,
        other => other,
    }
}

/// Old events, logbook days, daily counts, digest claims and dead ledger files.
/// The ledger keeps the claims of a live session's stamp, and those of a
/// Slack thread of the last week (`threads`): its `sa` claim is all that stops
/// a second "Answered" while the first is under way or due for a retry.
fn housekeep(
    root: &Path,
    now: i64,
    cfg: &Config,
    watches: &[Watch],
    threads: &HashSet<(String, i64)>,
) {
    let days = cfg.num("logbook_days", 30);
    // The events dedup reads up to 8 days back (Decision 2).
    events::prune(root, now, days.max(8));
    logbook::prune(root, now, days);
    let sent_cutoff = compact_day(now.saturating_sub(3 * 86400));
    let digest_cutoff = compact_day(now.saturating_sub(8 * 86400));
    if let Ok(rd) = std::fs::read_dir(root.join("state")) {
        for e in rd.flatten() {
            let name = e.file_name();
            let Some(name_str) = name.to_str() else {
                continue;
            };
            let expired = if let Some(date) = name_str.strip_prefix("sent-") {
                date.len() == 8
                    && date.bytes().all(|b| b.is_ascii_digit())
                    && date < sent_cutoff.as_str()
            } else if let Some(date) = name_str.strip_prefix("digest-") {
                date.len() == 8
                    && date.bytes().all(|b| b.is_ascii_digit())
                    && date < digest_cutoff.as_str()
            } else {
                false
            };
            if expired {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let live = |sid: &str, stamp: i64| {
        watches.iter().any(|w| w.sid == sid && w.stamp == stamp)
            || threads.contains(&(sid.to_string(), stamp))
    };
    ledger::prune(root, &live, std::time::SystemTime::now());
}

/// `signals` for `now`, after this tick's effects. The Slack link is checked,
/// never read.
pub fn signals(root: &Path, now: i64, cfg: &Config, plan: &Plan) -> Signals {
    let env = |k: &str| std::env::var(k).ok();
    let mac = cfg!(target_os = "macos");
    let run = proc::real_runner();
    signals_with(
        root,
        now,
        cfg,
        plan,
        mac,
        notify::use_keychain(mac, &env),
        &run,
    )
}

pub(crate) fn signals_with(
    root: &Path,
    now: i64,
    cfg: &Config,
    plan: &Plan,
    mac: bool,
    keychain: bool,
    run: Runner,
) -> Signals {
    let on = steps::channels(cfg);
    let app_mode = cfg.get("slack_mode") == Some("app");
    let connected = if app_mode {
        notify::slack_app_linked(run, root, keychain)
    } else {
        notify::slack_linked(run, root, keychain)
    };
    Signals {
        paused_until: read_epoch(&root.join("state/pause_until")).filter(|p| *p > now),
        quiet_until: plan.quiet_until,
        sent_today: sent_today(root, now),
        daily_max: cfg.num("notify_daily_max", 20),
        channels: vec![
            ChannelRow {
                id: "desktop",
                label: if mac { "Mac" } else { "Desktop" },
                on: on.contains(&Channel::Desktop),
            },
            ChannelRow {
                id: "slack",
                label: "Slack",
                on: on.contains(&Channel::Slack),
            },
        ],
        slack: Slack {
            mode: if app_mode { "app" } else { "webhook" },
            connected,
            stored_in: connected.then_some(if keychain { "keychain" } else { "file" }),
            channel_name: None,
        },
        last_test_at: last_test_at(root),
        scheduled: plan.scheduled.clone(),
        sent: sent_rows(&lines(&root.join(format!("events/{}.jsonl", day(now))))),
        quiet_catchup: plan.catchups.clone(),
    }
}

fn text(e: &Value, k: &str) -> Option<String> {
    e.get(k).and_then(Value::as_str).map(str::to_string)
}

/// Today's `ping_sent` and `test_sent` rows. `answered_at` is the first hook
/// `state` event for that sid at or after the ping with another state.
fn sent_rows(today: &[Value]) -> Vec<Sent> {
    let at = |e: &Value| e.get("at").and_then(Value::as_i64);
    let mut out = Vec::new();
    for e in today {
        let Some(when) = at(e) else {
            continue;
        };
        match e.get("kind").and_then(Value::as_str) {
            Some("ping_sent") => {
                let sid = text(e, "sid");
                let state = text(e, "state");
                let answered_at = today
                    .iter()
                    .filter(|s| s.get("kind").and_then(Value::as_str) == Some("state"))
                    .filter(|s| text(s, "sid") == sid && text(s, "state") != state)
                    .filter_map(at)
                    .find(|t| *t >= when);
                out.push(Sent {
                    at: when,
                    sid,
                    folder: text(e, "folder"),
                    state,
                    wait: e.get("wait").and_then(Value::as_i64),
                    channels: e
                        .get("channels")
                        .and_then(Value::as_array)
                        .map(|a| {
                            a.iter()
                                .filter_map(Value::as_str)
                                .map(String::from)
                                .collect()
                        })
                        .unwrap_or_default(),
                    answered_at,
                    is_test: false,
                });
            }
            Some("test_sent") if e.get("ok") == Some(&Value::Bool(true)) => out.push(Sent {
                at: when,
                sid: None,
                folder: None,
                state: None,
                wait: None,
                channels: text(e, "channel").into_iter().collect(),
                answered_at: None,
                is_test: true,
            }),
            _ => {}
        }
    }
    out
}

/// The newest `test_sent`, from the newest events file that has one.
fn last_test_at(root: &Path) -> Option<i64> {
    let mut files = event_files(root, "0000-00-00", "9999-99-99");
    files.reverse();
    files.iter().find_map(|p| {
        lines(p)
            .iter()
            .filter(|e| e.get("kind").and_then(Value::as_str) == Some("test_sent"))
            .filter_map(|e| e.get("at").and_then(Value::as_i64))
            .max()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wk-agent-core-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn rec(key: Key, at: i64, outcome: &str) -> Record {
        Record {
            key,
            at,
            outcome: Some(outcome.into()),
        }
    }

    #[test]
    fn events_count_as_taken_steps() {
        let mut s = Seen::default();
        for e in [
            json!({"at": 10, "kind": "ping_sent", "sid": "a", "stamp": 5, "level": 1, "channels": ["desktop", "slack"]}),
            json!({"at": 11, "kind": "ping_skipped", "sid": "a", "stamp": 5, "level": 2, "why": "quiet_hours"}),
            json!({"at": 12, "kind": "ping_sent", "sid": "a", "stamp": 5, "level": 2, "catch_up": true, "channels": ["desktop"]}),
            json!({"at": 13, "kind": "logbook", "sid": "a", "stamp": 5, "reason": "idle"}),
            json!({"at": 14, "kind": "logbook", "sid": "a", "stamp": 5, "reason": "ended"}),
            json!({"at": 15, "kind": "ping_scheduled", "sid": "a", "stamp": 5, "level": 3}),
            json!({"at": 16, "kind": "ping_sent", "sid": "a", "stamp": 5, "level": 1, "channels": ["slack"]}),
            json!({"at": 17, "kind": "state", "sid": "a", "state": "working"}),
            json!({"at": 18, "kind": "ping_sent", "sid": "b", "level": 1}),
        ] {
            s.add(&e);
        }
        assert_eq!(
            s.records[&("a".to_string(), 5)],
            [
                rec(Key::Step(1), 10, "sent:desktop+slack"),
                rec(Key::Step(2), 11, "quiet_hours"),
                rec(Key::CatchUp(2), 12, "sent:desktop"),
                rec(Key::Logbook, 13, "done"),
                rec(Key::Ended, 14, "done"),
            ]
        );
        assert_eq!(s.announced, [("a".to_string(), 5, 3)]);
        assert_eq!(s.records.len(), 1);
    }

    #[test]
    fn the_ledger_wins_over_the_events() {
        let d = tmp("wins");
        let mut s = Seen::default();
        s.push("a", 5, rec(Key::Step(1), 10, "sent:desktop"));
        s.push("a", 5, rec(Key::Step(2), 20, "muted"));
        ledger::claim(&d, "a", 5, Key::Step(1), 9).unwrap();
        ledger::settle(&d, "a", 5, Key::Step(1), 9, "bash").unwrap();
        let got = records(&d, 99, &s, "a", 5);
        assert_eq!(
            got,
            [rec(Key::Step(1), 9, "bash"), rec(Key::Step(2), 20, "muted")]
        );
        assert!(records(&d, 99, &s, "a", 6).is_empty());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn only_the_days_from_the_oldest_stamp() {
        let d = tmp("days");
        std::fs::create_dir_all(d.join("events")).unwrap();
        for name in [
            "2025-12-04.jsonl",
            "2025-12-05.jsonl",
            "2025-12-08.jsonl",
            "2025-12-09.jsonl",
            "notes.jsonl",
        ] {
            std::fs::write(d.join("events").join(name), "{}\n").unwrap();
        }
        let names: Vec<String> = event_files(&d, "2025-12-05", "2025-12-08")
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["2025-12-05.jsonl", "2025-12-08.jsonl"]);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn sent_rows_with_answers_and_tests() {
        let today = [
            json!({"at": 100, "kind": "ping_sent", "sid": "a", "folder": "docs", "stamp": 1, "level": 1,
                   "state": "needs-you", "wait": 600, "channels": ["desktop"]}),
            json!({"at": 90, "kind": "state", "sid": "a", "state": "working"}),
            json!({"at": 150, "kind": "state", "sid": "b", "state": "working"}),
            json!({"at": 160, "kind": "state", "sid": "a", "state": "needs-you"}),
            json!({"at": 170, "kind": "state", "sid": "a", "state": "working"}),
            json!({"at": 200, "kind": "test_sent", "channel": "slack", "ok": true}),
            json!({"at": 210, "kind": "test_sent", "channel": "desktop", "ok": false}),
        ];
        let rows = sent_rows(&today);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].answered_at, Some(170));
        assert_eq!(rows[0].channels, ["desktop"]);
        assert_eq!((rows[0].wait, rows[0].is_test), (Some(600), false));
        assert_eq!(
            (
                rows[1].sid.clone(),
                rows[1].channels.clone(),
                rows[1].is_test
            ),
            (None, vec!["slack".to_string()], true)
        );
    }

    #[test]
    fn keychain_link_checked_with_security_only() {
        let d = tmp("keychain");
        let calls = std::cell::RefCell::new(Vec::new());
        let run = |s: &proc::Spec, _t: std::time::Duration| -> Result<Vec<u8>, proc::RunError> {
            calls
                .borrow_mut()
                .push((s.program.to_string(), s.args.join(" ")));
            Ok(Vec::new())
        };
        let s = signals_with(
            &d,
            0,
            &Config::parse("notify=slack\n"),
            &Plan::default(),
            true,
            true,
            &run,
        );
        assert_eq!(
            (s.slack.connected, s.slack.stored_in),
            (true, Some("keychain"))
        );
        assert_eq!(
            *calls.borrow(),
            [(
                "security".to_string(),
                "find-generic-password -s claude-watchkeeper -a slack-webhook".to_string()
            )]
        );
        assert_eq!(s.channels[0].label, "Mac");
        assert_eq!((s.channels[0].on, s.channels[1].on), (false, true));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn agent_since_is_written_once() {
        let d = tmp("since");
        assert_eq!(agent_since(&d, 50), 50);
        assert_eq!(agent_since(&d, 70), 50);
        // Damaged (ruling R2-23): written again with `now`, then kept.
        let read = || std::fs::read_to_string(d.join("state/agent_since")).unwrap();
        std::fs::write(d.join("state/agent_since"), "junk\n").unwrap();
        assert_eq!(agent_since(&d, 90), 90);
        assert_eq!(read(), "90\n");
        assert_eq!(agent_since(&d, 110), 90);
        std::fs::write(d.join("state/agent_since"), "").unwrap();
        assert_eq!(agent_since(&d, 130), 130);
        assert_eq!(read(), "130\n");
        let names: Vec<_> = std::fs::read_dir(d.join("state"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().into_string().unwrap())
            .collect();
        assert_eq!(names, ["agent_since"], "no temp file left behind");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn only_unsettled_claims_of_live_sessions_go() {
        let d = tmp("unsettled");
        std::fs::create_dir_all(d.join("sessions")).unwrap();
        std::fs::write(
            d.join("sessions/s-1.json"),
            json!({"session_id": "s-1", "state": "needs-you", "updated_at": 500}).to_string(),
        )
        .unwrap();
        let pings = d.join("state/pings");
        std::fs::create_dir_all(&pings).unwrap();
        for (name, text) in [
            ("s-1@500@n1", "495\n"),
            ("s-1@500@q1", "495"),
            ("s-1@500@n2", "495 bash\n"),
            ("s-1@500@l", "495 done\n"),
            ("s-1@500@e", "junk\n"),
            ("s-1@400@n1", "395\n"),
            ("s-2@500@n1", "495\n"),
        ] {
            std::fs::write(pings.join(name), text).unwrap();
        }
        assert_eq!(drop_unsettled(&d, 600), 2);
        let mut left: Vec<String> = std::fs::read_dir(&pings)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(
            left,
            [
                "s-1@400@n1",
                "s-1@500@e",
                "s-1@500@l",
                "s-1@500@n2",
                "s-2@500@n1"
            ]
        );
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn old_daily_counts_go_by_name() {
        let d = tmp("sent");
        std::fs::create_dir_all(d.join("state")).unwrap();
        // 2025-12-08 12:00 UTC (the zone of the test process may differ: use its day).
        let now = 1_765_195_200;
        let back = |n: i64| format!("sent-{}", compact_day(now - n * 86400));
        for n in [0, 3, 4, 9] {
            std::fs::write(d.join("state").join(back(n)), "1\n").unwrap();
        }
        std::fs::write(d.join("state/sent-x"), "1\n").unwrap();
        housekeep(&d, now, &Config::default(), &[], &HashSet::new());
        for (n, kept) in [(0, true), (3, true), (4, false), (9, false)] {
            assert_eq!(d.join("state").join(back(n)).exists(), kept, "{n}");
        }
        assert!(d.join("state/sent-x").exists());
        std::fs::remove_dir_all(d).unwrap();
    }

    /// An app-mode data folder with one Slack thread per `(sid, stamp)`.
    fn app_root(name: &str, threads: &[(&str, i64)], now: i64) -> PathBuf {
        let d = tmp(name);
        std::fs::create_dir_all(d.join("sessions")).unwrap();
        std::fs::create_dir_all(d.join("state")).unwrap();
        std::fs::write(d.join("state/agent_since"), "0\n").unwrap();
        std::fs::write(d.join("config"), "notify=slack\nslack_mode=app\n").unwrap();
        for (i, (sid, stamp)) in threads.iter().enumerate() {
            let mut f = Map::new();
            f.insert("sid".into(), (*sid).into());
            f.insert("stamp".into(), (*stamp).into());
            f.insert("channel".into(), "C0123456789".into());
            f.insert("ts".into(), format!("1764850000.000{i}").into());
            f.insert("thread_ts".into(), format!("1764850000.000{i}").into());
            f.insert("folder".into(), "docs".into());
            f.insert("state".into(), "needs-you".into());
            f.insert("reason".into(), "question".into());
            f.insert("token".into(), format!("{i:032x}").into());
            events::append(&d, now - 60, "slack_posted", f).unwrap();
        }
        d
    }

    fn put(d: &Path, sid: &str, state: &str, stamp: i64) {
        std::fs::write(
            d.join("sessions").join(format!("{sid}.json")),
            json!({"session_id": sid, "cwd": "/u/docs", "state": state,
                   "updated_at": stamp, "turn_ended_at": stamp})
            .to_string(),
        )
        .unwrap();
    }

    fn answered(t: &Tick) -> Vec<(String, u32)> {
        t.effects
            .iter()
            .filter_map(|e| match e {
                Effect::SlackAnswered {
                    thread, attempt, ..
                } => Some((thread.sid.clone(), *attempt)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn answered_only_on_a_real_answer() {
        let now = 1_764_850_000;
        let s0 = now - 600;
        let d = app_root("answered", &[("s-1", s0), ("s-2", s0), ("s-3", s0)], now);
        put(&d, "s-1", "working", now - 5); // answered
        put(&d, "s-2", "ended", now - 5); // left without an answer
                                          // s-3: its file is gone
        let mut core = Core::new(d.clone());
        assert_eq!(answered(&core.tick(now)), [("s-1".to_string(), 1)]);
        assert!(!ledger::path(&d, "s-2", s0, Key::SlackAnswered).exists());
        assert!(!ledger::path(&d, "s-3", s0, Key::SlackAnswered).exists());
        // The first tick's housekeeping keeps the thread's claim: no second post.
        assert!(ledger::path(&d, "s-1", s0, Key::SlackAnswered).exists());
        assert!(answered(&core.tick(now + 1)).is_empty());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_failed_answer_is_tried_again_after_five_minutes_three_times_in_all() {
        let now = 1_764_850_000;
        let s0 = now - 600;
        let d = app_root("retry", &[("s-1", s0)], now);
        put(&d, "s-1", "working", now - 5);
        let mut core = Core::new(d.clone());
        assert_eq!(answered(&core.tick(now)), [("s-1".to_string(), 1)]);
        ledger::settle(&d, "s-1", s0, Key::SlackAnswered, now, "failed:1").unwrap();
        let t = core.tick(now + 60);
        assert!(answered(&t).is_empty(), "retried at once");
        assert!(t.plan.wake_at.is_some_and(|w| w <= now + SLACK_RETRY));
        assert_eq!(
            answered(&core.tick(now + SLACK_RETRY)),
            [("s-1".to_string(), 2)]
        );
        ledger::settle(&d, "s-1", s0, Key::SlackAnswered, now, "failed:3").unwrap();
        assert!(answered(&core.tick(now + 3600)).is_empty(), "a fourth try");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_failed_digest_is_tried_again_after_five_minutes() {
        let now = 1_764_850_000;
        let d = app_root("digest", &[], now);
        // 00:00: due all day, whatever the test's time zone.
        std::fs::write(
            d.join("config"),
            "notify=slack\nslack_mode=app\ndigest=00:00\n",
        )
        .unwrap();
        let digests = |t: &Tick| {
            t.effects
                .iter()
                .filter_map(|e| match e {
                    Effect::SlackDigest { attempt, .. } => Some(*attempt),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let mut core = Core::new(d.clone());
        assert_eq!(digests(&core.tick(now)), [1]);
        assert!(digests(&core.tick(now + 1)).is_empty(), "claimed once");
        std::fs::write(digest_path(&d, now), format!("{now} failed:1\n")).unwrap();
        let t = core.tick(now + 60);
        assert!(digests(&t).is_empty(), "retried at once");
        assert!(t.plan.wake_at.is_some_and(|w| w <= now + SLACK_RETRY));
        assert_eq!(digests(&core.tick(now + SLACK_RETRY)), [2]);
        std::fs::write(digest_path(&d, now), format!("{now} failed:3\n")).unwrap();
        assert!(digests(&core.tick(now + 3600)).is_empty(), "a fourth try");
        std::fs::write(digest_path(&d, now), format!("{now} sent\n")).unwrap();
        assert!(digests(&core.tick(now + 7200)).is_empty());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_kill_mid_send_loses_neither_the_digest_nor_the_answered_edit() {
        let now = 1_764_850_000;
        let s0 = now - 600;
        let d = app_root("killed", &[("s-1", s0)], now);
        std::fs::write(
            d.join("config"),
            "notify=slack\nslack_mode=app\ndigest=00:00\n",
        )
        .unwrap();
        put(&d, "s-1", "working", now - 5);
        let mut core = Core::new(d.clone());
        let t = core.tick(now);
        assert_eq!(answered(&t), [("s-1".to_string(), 1)]);
        assert!(t
            .effects
            .iter()
            .any(|e| matches!(e, Effect::SlackDigest { attempt: 1, .. })));
        // The agent is killed before either send settles. A settled claim
        // elsewhere must stay as it is.
        let pings = d.join("state/pings");
        std::fs::write(pings.join("s-2@400@sa"), "395 done\n").unwrap();
        std::fs::write(pings.join("s-3@400@sa"), "395 failed:1:390:edit\n").unwrap();
        drop(core);
        drop_unsettled(&d, now + 1);
        assert!(pings.join("s-2@400@sa").exists());
        assert!(pings.join("s-3@400@sa").exists());

        let mut core = Core::new(d.clone());
        let t = core.tick(now + 2);
        assert_eq!(answered(&t), [("s-1".to_string(), 1)], "the edit was lost");
        assert!(
            t.effects
                .iter()
                .any(|e| matches!(e, Effect::SlackDigest { attempt: 1, .. })),
            "the day's digest was lost"
        );
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_mute_token_names_only_the_session_it_was_posted_for() {
        let now = 1_764_850_000;
        let d = app_root("token", &[("s-1", now - 600), ("s-2", now - 600)], now);
        let t1 = format!("{:032x}", 1);
        assert_eq!(sid_for_mute_token(&d, &t1, now).as_deref(), Some("s-2"));
        assert_eq!(sid_for_mute_token(&d, &format!("{:032x}", 7), now), None);
        // Older than a week: forgotten.
        assert_eq!(sid_for_mute_token(&d, &t1, now + 8 * 86_400), None);
        std::fs::remove_dir_all(d).unwrap();
    }
}
