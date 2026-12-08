//! Doing a step the tick took: a ping through the senders, or a logbook entry.
//! Each settles its ledger claim and logs its event; no session text is logged.

use super::core::{self, ping_fields, read_session, sent_path, Effect, SlackThread};
use super::server::Outbox;
use super::slack;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use wk_core::config::Config;
use wk_core::jump;
use wk_core::ledger::{self, Key};
use wk_core::localtime;
use wk_core::notify::{self, Banner, BannerOpts, LinuxCaps, Message, SendCtx};
use wk_core::proc::Runner;
use wk_core::schedule::Watch;
use wk_core::slack_app::{self, DigestEntry};
use wk_core::steps::{self, Channel};
use wk_core::{events, logbook, paths, rules, sessions, transcript};

type Sink = Box<dyn Fn(u64, String) + Send + Sync>;

/// Starts `notify-send` with these arguments, stdout piped.
type Spawn = Box<dyn Fn(&[String]) -> std::io::Result<Child> + Send + Sync>;

/// What a Linux banner's Jump button does with the session id: the agent
/// hands it to the loop, which runs the same `jump` op as the Mac banner.
pub(crate) type BannerJump = Arc<dyn Fn(String) + Send + Sync>;

/// How long the sender waits for a Jump banner's id. `notify-send` prints
/// it as soon as the banner shows; if it holds it back until it exits, the
/// banner counts as shown once this passes with `notify-send` still running,
/// and later banners go without the button for the rest of the run (C1):
/// without the id the session's next banner couldn't replace this one.
const LINUX_ID_WAIT: Duration = Duration::from_secs(1);

/// The stack of a thread that reads one `notify-send`'s output.
const WAITER_STACK: usize = 64 * 1024;

/// A Linux notification on screen: its id, so the session's next banner
/// replaces it, and the `notify-send` that waits for its Jump button.
struct Shown {
    sid: String,
    nid: Option<u32>,
    /// A needs-you or blocked banner, not a finished one.
    waiting: bool,
    /// Which banner of the session this is: a reader writes the id only
    /// while its own banner is still the current one (C4).
    gen: u64,
    waiter: Option<Child>,
}

type Registry = Arc<Mutex<HashMap<String, Shown>>>;

/// What a Jump banner's reader saw, in order.
enum Seen {
    /// The banner's id came (the reader keeps it in the registry).
    Id,
    /// `notify-send` exited: did it succeed? (Ended by the agent counts as yes.)
    Exited(bool),
}

fn real_spawn(args: &[String]) -> std::io::Result<Child> {
    Command::new("notify-send")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
}

/// Ends a waiter: its `notify-send` is killed and reaped. The banner stays
/// on screen; its button no longer does anything.
fn end(child: Option<Child>) {
    if let Some(mut c) = child {
        let _ = c.kill();
        let _ = c.wait();
    }
}

/// The entry of `id` while it is still banner `gen`.
fn current<'a>(
    g: &'a mut MutexGuard<'_, HashMap<String, Shown>>,
    id: &str,
    gen: u64,
) -> Option<&'a mut Shown> {
    g.get_mut(id).filter(|e| e.gen == gen)
}

/// Takes the waiter of `id` while it is still banner `gen`.
fn take_waiter(reg: &Registry, id: &str, gen: u64) -> Option<Child> {
    current(&mut lock(reg), id, gen)?.waiter.take()
}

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
    linux: Registry,
    linux_caps: OnceLock<LinuxCaps>,
    /// A Jump banner's id came too late once: no more buttons this run.
    jump_off: AtomicBool,
    spawn: Spawn,
    gen: AtomicU64,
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
        let mut nd = Self::with_sink(Box::new(move |conn, line| out.send(conn, line, false)));
        nd.spawn = Box::new(real_spawn);
        nd
    }

    /// A deliverer whose lines go to `sink`. It starts no `notify-send`
    /// until given a spawner (tests use their own).
    fn with_sink(sink: Sink) -> Self {
        Self {
            sink,
            subs: Mutex::new(Vec::new()),
            acks: Mutex::new(Acks::default()),
            cv: Condvar::new(),
            linux: Arc::new(Mutex::new(HashMap::new())),
            linux_caps: OnceLock::new(),
            jump_off: AtomicBool::new(false),
            spawn: Box::new(|_| Err(std::io::ErrorKind::Unsupported.into())),
            gen: AtomicU64::new(0),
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
    /// `{event, <event>: {id}}`, like every event line. On Linux, where a
    /// notification can't be taken back, the Jump waiter of a waiting
    /// session's banner ends (RF-18); its id stays until the session is gone,
    /// so the session's next banner (or its "finished" one) replaces it.
    pub fn withdraw(&self, id: &str) {
        let waiter = {
            let mut g = lock(&self.linux);
            g.get_mut(id)
                .filter(|e| e.waiting)
                .and_then(|e| e.waiter.take())
        };
        end(waiter);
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

    /// Forgets the Linux banners of sessions that are gone (ended, or no
    /// file any more) and ends their waiters: what is kept stays bounded by
    /// the live sessions.
    pub fn forget_gone(&self, live: &HashSet<String>) {
        let gone: Vec<Shown> = {
            let mut g = lock(&self.linux);
            let ids: Vec<String> = g
                .iter()
                .filter(|(_, e)| !live.contains(&e.sid))
                .map(|(id, _)| id.clone())
                .collect();
            ids.iter().filter_map(|id| g.remove(id)).collect()
        };
        for e in gone {
            end(e.waiter);
        }
    }

    /// A Linux banner (spec §3). With `jump` (the session can jump right
    /// now, rule 3) and a `notify-send` that lists `--action`, it has a Jump
    /// button; otherwise it is the plain banner. Either replaces the
    /// session's earlier one, and ends that one's waiter first.
    pub(crate) fn linux_send(&self, sc: &SendCtx, b: &Banner, jump: Option<&BannerJump>) -> bool {
        let replace = {
            let mut g = lock(&self.linux);
            g.get_mut(&b.id).map(|e| (e.nid, e.waiter.take()))
        };
        let replace = replace.and_then(|(nid, waiter)| {
            end(waiter);
            nid
        });
        if let (Some(on_jump), Some(sid)) = (jump, b.sid.as_deref()) {
            let caps = *self.linux_caps.get_or_init(|| LinuxCaps::probe(sc.run));
            if caps.action
                && !self.jump_off.load(Ordering::Relaxed)
                && self.linux_jump_banner(b, sid, caps, replace, on_jump)
            {
                return true;
            }
        }
        let (ok, nid) = notify::linux_banner(sc, b, replace);
        if ok {
            self.remember(b, nid, self.next_gen(), None);
        }
        ok
    }

    fn next_gen(&self) -> u64 {
        self.gen.fetch_add(1, Ordering::Relaxed)
    }

    /// Notes a Linux banner of a session, banner `gen`, and its waiter.
    fn remember(&self, b: &Banner, nid: Option<u32>, gen: u64, waiter: Option<Child>) {
        let Some(sid) = b.sid.clone() else {
            end(waiter);
            return;
        };
        lock(&self.linux).insert(
            b.id.clone(),
            Shown {
                sid,
                nid,
                waiting: b.state != "done",
                gen,
                waiter,
            },
        );
    }

    /// Shows `b` with a Jump button through a `notify-send` that keeps
    /// running, and a thread that reads what it prints, line by line in any
    /// order: a number is the banner's id, `jump` a click (handed to
    /// `on_jump`). `false` when `notify-send` failed: the caller then sends
    /// the plain banner.
    fn linux_jump_banner(
        &self,
        b: &Banner,
        sid: &str,
        caps: LinuxCaps,
        replace: Option<u32>,
        on_jump: &BannerJump,
    ) -> bool {
        let Ok(mut child) = (self.spawn)(&notify::linux_jump_args(b, caps, replace)) else {
            return false;
        };
        let Some(out) = child.stdout.take() else {
            end(Some(child));
            return false;
        };
        let gen = self.next_gen();
        // `-r` keeps the old id; a printed one replaces this when it comes.
        let kept = replace.filter(|_| caps.replace_id);
        self.remember(b, kept, gen, Some(child));
        let (tx, rx) = mpsc::channel::<Seen>();
        let (reg, id, sid, on_jump) = (
            Arc::clone(&self.linux),
            b.id.clone(),
            sid.to_string(),
            Arc::clone(on_jump),
        );
        let started = std::thread::Builder::new()
            .name("banner".into())
            .stack_size(WAITER_STACK)
            .spawn(move || {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    let line = line.trim();
                    if line == notify::LINUX_JUMP {
                        on_jump(sid.clone());
                    } else if let Ok(nid) = line.parse::<u32>() {
                        // Only while this banner is still the session's
                        // current one: a replaced banner's id is stale.
                        if let Some(e) = current(&mut lock(&reg), &id, gen) {
                            e.nid = Some(nid);
                        }
                        let _ = tx.send(Seen::Id);
                    }
                }
                // The banner closed, was clicked, or the agent ended it.
                let ok = match take_waiter(&reg, &id, gen) {
                    Some(mut c) => c.wait().is_ok_and(|s| s.success()),
                    None => true,
                };
                let _ = tx.send(Seen::Exited(ok));
            });
        if started.is_err() {
            end(take_waiter(&self.linux, &b.id, gen));
            return false;
        }
        match rx.recv_timeout(LINUX_ID_WAIT) {
            Ok(Seen::Id | Seen::Exited(true)) => true,
            Err(RecvTimeoutError::Timeout) => {
                // Asked for the id and it didn't come: plain banners from now
                // on, so `-p`/`-r` keep replacing (C1).
                if caps.print_id {
                    self.jump_off.store(true, Ordering::Relaxed);
                }
                true
            }
            Ok(Seen::Exited(false)) | Err(RecvTimeoutError::Disconnected) => {
                end(take_waiter(&self.linux, &b.id, gen));
                false
            }
        }
    }

    #[cfg(test)]
    fn linux_shown(&self, id: &str) -> Option<(Option<u32>, Option<u32>)> {
        lock(&self.linux)
            .get(id)
            .map(|e| (e.nid, e.waiter.as_ref().map(Child::id)))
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
    /// Where a Linux banner's Jump button sends its session (the agent only).
    pub banner_jump: Option<&'a BannerJump>,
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

/// Whether the session in `file` can jump right now: a focus method, not the
/// fallback. Stricter than `capabilities.jump`: it never counts on Claude
/// Code's session list (`listed = false`), so a tmux or WezTerm session with
/// no recorded tty gets no Linux Jump button, since the click's reply is dropped.
pub(crate) fn can_jump(file: &Map<String, Value>, host: &jump::Host) -> bool {
    file.get("terminal")
        .and_then(Value::as_object)
        .map(jump::Target::from_terminal)
        .is_some_and(|t| jump::method(&t, host, false).is_some())
}

/// The Jump handler for a Linux banner of the session in `file`, when it can
/// jump right now (rule 3).
pub(crate) fn linux_jump<'a>(
    cx: &EffectCtx<'a>,
    file: &Map<String, Value>,
) -> Option<&'a BannerJump> {
    cx.banner_jump
        .filter(|_| !cx.mac && can_jump(file, &jump::Host::here()))
}

pub fn perform(cx: &EffectCtx, e: &Effect, now: i64) {
    match e {
        Effect::Ping { .. } => {
            if let Some(p) = ready(cx, e, now) {
                let cfg = Config::load(cx.root);
                let ok = send_channels(
                    &send_ctx(cx),
                    cx.native,
                    &cfg,
                    &p.channels,
                    &p.outgoing(cx, &p.slack(cx, now)),
                );
                settle(cx, &p, &ok, now);
            }
        }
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

/// The pings one tick took, in order. On a Mac, when two or more of them
/// would show a banner for a waiting session, one "several at once" banner
/// (spec §2) shows instead of theirs (RF-17); each ping still counts as sent,
/// so steps, the daily cap and later reminders go on per session. Linux
/// keeps one notification per session (spec §3 has no such row).
pub fn perform_pings(cx: &EffectCtx, pings: &[Effect], now: i64) {
    let list: Vec<Ready> = pings.iter().filter_map(|e| ready(cx, e, now)).collect();
    let cfg = Config::load(cx.root);
    let sc = send_ctx(cx);
    let together: Vec<bool> = list
        .iter()
        .map(|p| {
            cx.mac
                && cx.native.is_some()
                && p.state != "done"
                && p.channels.contains(&Channel::Desktop)
        })
        .collect();
    let joined: Vec<&Ready> = list
        .iter()
        .zip(&together)
        .filter_map(|(p, t)| t.then_some(p))
        .collect();
    let waits: Vec<(String, i64)> = joined
        .iter()
        .map(|p| (p.folder.clone(), now.saturating_sub(p.stamp)))
        .collect();
    let shown = notify::several_banner(&waits).map(|b| {
        let sids = joined.iter().map(|p| p.sid.clone()).collect();
        send_several(cx, &sc, &cfg, &b, sids)
    });
    for (p, t) in list.iter().zip(&together) {
        let ok = match shown {
            Some(desktop) if *t => p
                .channels
                .iter()
                .copied()
                .filter(|ch| match ch {
                    Channel::Desktop => desktop,
                    Channel::Slack => send_slack(&sc, &cfg, &p.slack(cx, now)),
                })
                .collect(),
            _ => send_channels(
                &sc,
                cx.native,
                &cfg,
                &p.channels,
                &p.outgoing(cx, &p.slack(cx, now)),
            ),
        };
        settle(cx, p, &ok, now);
    }
}

/// The "several at once" banner: through the app when it acknowledges it,
/// else AppleScript (title and body, no sound). Only the app's banner can be
/// withdrawn later, so only then are its sessions kept.
fn send_several(cx: &EffectCtx, sc: &SendCtx, cfg: &Config, b: &Banner, sids: Vec<String>) -> bool {
    if let Some(native) = cx.native {
        if cfg.get("native_notifications") != Some("off") && native.post_and_wait(b) {
            native.set_several(sids);
            return true;
        }
    }
    notify::desktop_banner_fallback(sc, b)
}

/// The senders' view of an effect's context.
pub(crate) fn send_ctx<'a>(cx: &'a EffectCtx) -> SendCtx<'a> {
    SendCtx {
        run: cx.run,
        root: cx.root,
        mac: cx.mac,
        keychain: cx.keychain,
    }
}

fn session_file(root: &Path, sid: &str) -> PathBuf {
    root.join("sessions").join(format!("{sid}.json"))
}

/// A ping whose session is still where the tick saw it, with its words.
struct Ready {
    sid: String,
    stamp: i64,
    key: Key,
    level: u32,
    minutes: u64,
    channels: Vec<Channel>,
    folder: String,
    state: String,
    msg: Message,
    banner: Banner,
    /// A Linux banner of this session may have a Jump button (rule 3).
    can_jump: bool,
    reason: String,
    /// The session file the tick's step was taken for (Slack app mode).
    file: Map<String, Value>,
}

impl Ready {
    fn jump<'a>(&self, cx: &EffectCtx<'a>) -> Option<&'a BannerJump> {
        cx.banner_jump.filter(|_| self.can_jump)
    }

    /// What this ping sends on each channel.
    fn outgoing<'a>(&'a self, cx: &EffectCtx<'a>, slack: &'a SlackPing<'a>) -> Outgoing<'a> {
        Outgoing {
            legacy: &self.msg,
            banner: Some(&self.banner),
            jump: self.jump(cx),
            slack: Some(slack),
        }
    }

    /// What Slack (app or webhook mode) needs to send this ping.
    fn slack<'a>(&'a self, cx: &EffectCtx, now: i64) -> SlackPing<'a> {
        SlackPing {
            sid: &self.sid,
            stamp: self.stamp,
            level: self.level,
            file: &self.file,
            now,
            folder: &self.folder,
            state: &self.state,
            reason: &self.reason,
            legacy_text: &self.msg.slack,
            socket_live: cx.socket_live(),
        }
    }
}

/// Reads the ping's session. `None`, settled `skipped`, when it changed
/// since the tick: the step is moot.
fn ready(cx: &EffectCtx, e: &Effect, now: i64) -> Option<Ready> {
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
    let file = read_session(&session_file(cx.root, sid));
    let current = file
        .as_ref()
        .and_then(|m| Watch::from_file(sid, m))
        .filter(|w| w.stamp == *stamp);
    let (Some(file), Some(w)) = (file, current) else {
        let _ = ledger::settle(cx.root, sid, *stamp, *key, now, "skipped");
        return None;
    };
    let cfg = Config::load(cx.root);
    let minimal = cfg.get("notify_detail") == Some("minimal");
    Some(Ready {
        msg: notify::message(&file, now, minimal),
        banner: session_banner(cx.root, &cfg, sid, &file, now, *level, minimal),
        can_jump: linux_jump(cx, &file).is_some(),
        sid: sid.clone(),
        stamp: *stamp,
        key: *key,
        level: *level,
        minutes: *minutes,
        channels: channels.clone(),
        folder: w.folder.clone(),
        state: w.state.clone(),
        reason: w.reason.clone(),
        file,
    })
}

/// Settles the ping's claim and logs it: `sent:<channels>`, or `failed`
/// when no channel took it.
fn settle(cx: &EffectCtx, p: &Ready, ok: &[Channel], now: i64) {
    let mut f = ping_fields(&p.sid, &p.folder, p.stamp, p.level);
    let catch_up = matches!(p.key, Key::CatchUp(_));
    if ok.is_empty() {
        let _ = ledger::settle(cx.root, &p.sid, p.stamp, p.key, now, "failed");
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
        &p.sid,
        p.stamp,
        p.key,
        now,
        &format!("sent:{}", steps::join(ok)),
    );
    f.insert("minutes".into(), p.minutes.into());
    f.insert("state".into(), p.state.as_str().into());
    f.insert("wait".into(), now.saturating_sub(p.stamp).into());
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

/// What one ping sends on each channel.
pub(crate) struct Outgoing<'a> {
    /// The words for AppleScript, `agent --once` and the Slack webhook.
    pub legacy: &'a Message,
    /// The banner for the Mac app or `notify-send`.
    pub banner: Option<&'a Banner>,
    /// A Linux banner's Jump button, when the session can jump (rule 3).
    pub jump: Option<&'a BannerJump>,
    /// What Slack needs: app mode, else the webhook with `legacy`'s words.
    pub slack: Option<&'a SlackPing<'a>>,
}

/// Sends `channels` and returns the ones that took the ping. Desktop: on a
/// Mac the app's banner (`post_notification`, 2 s ack) with the AppleScript
/// fallback; on Linux a `notify-send` banner, with a Jump button when
/// `out.jump` is given; with no deliverer (`agent --once`) the legacy words.
/// Slack: app mode (a first message, or a reminder in the session's thread),
/// else the webhook.
pub(crate) fn send_channels(
    sc: &SendCtx,
    native: Option<&NativeDeliverer>,
    cfg: &Config,
    channels: &[Channel],
    out: &Outgoing,
) -> Vec<Channel> {
    channels
        .iter()
        .filter_map(|&ch| {
            let ok = match ch {
                Channel::Desktop => send_desktop(sc, native, cfg, out.legacy, out.banner, out.jump),
                Channel::Slack => match out.slack {
                    Some(sp) => send_slack(sc, cfg, sp),
                    None => notify::slack(sc, &out.legacy.slack),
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

    // The Mute button only while it can work (rule 3), and never under
    // minimal (RF-27b); its value is a random token, never the session id
    // (rule 4).
    let token = (sp.socket_live && !minimal && slack_app::takes_mute_button(sp.file))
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
    let sc = send_ctx(cx);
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
    let sc = send_ctx(cx);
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
    let sc = send_ctx(cx);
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
    jump: Option<&BannerJump>,
) -> bool {
    let sound = cfg.get("notify_sound");
    let native_pref = cfg.get("native_notifications").unwrap_or("auto");
    let Some(native) = native else {
        // `agent --once` keeps legacy message output for bash parity in `tests/run.sh`.
        return notify::desktop(sc, &legacy.title, &legacy.body);
    };
    if !sc.mac {
        return match banner {
            Some(b) => native.linux_send(sc, b, jump),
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
    // The banner's sound is the one to play (spec §2: the first ping or a
    // Through Focus step); `None` there is a silent reminder.
    let sound = banner.map_or(sound, |b| Some(b.sound.as_deref().unwrap_or("none")));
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
            banner_jump: None,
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

    /// RF-27b: with `notify_detail=minimal` an app-mode first ping is n3's
    /// "Folder only" sample, the header line only, even with the socket up;
    /// no Mute token is made or kept.
    #[test]
    fn minimal_posts_the_header_only_and_keeps_no_token() {
        let srv = FakeSlack::start();
        slack::test_base::set(Some(srv.base.clone()));
        let d = tmp("minimal-app");
        std::fs::create_dir_all(d.join("secrets")).unwrap();
        std::fs::write(
            d.join("config"),
            "notify=slack\nslack_mode=app\nnotify_detail=minimal\n",
        )
        .unwrap();
        std::fs::write(d.join("secrets/slack-bot-token"), "xoxb-test-000000\n").unwrap();
        std::fs::write(d.join("secrets/slack-channel"), "C0123456789\n").unwrap();
        let file = json!({"session_id": "s-1", "cwd": "/home/u/api", "state": "needs-you",
                          "reason": "question", "mission": "secret mission",
                          "next": "secret next", "updated_at": S0, "turn_ended_at": S0,
                          "terminal": {"label": "iTerm2 · tab 3"}});
        let file = file.as_object().unwrap().clone();
        let cfg = Config::load(&d);
        let msg = notify::message(&file, S0 + 600, true);
        let sp = SlackPing {
            sid: "s-1",
            stamp: S0,
            level: 1,
            file: &file,
            now: S0 + 600,
            folder: "api",
            state: "needs-you",
            reason: "question",
            legacy_text: &msg.slack,
            socket_live: true,
        };
        let (ok, calls) = with(&d, Ok(Vec::new()), |cx| {
            send_slack(&send_ctx(cx), &cfg, &sp)
        });
        slack::test_base::set(None);
        assert!(ok);
        assert!(calls.is_empty(), "{calls:?}");
        let sent = srv.calls.lock().unwrap().clone();
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert_eq!(sent[0].0, "chat.postMessage");
        assert_eq!(
            sent[0].1["blocks"],
            json!([{"type": "section",
                    "text": {"type": "mrkdwn", "text": "✋ *api* — needs you, waiting 10m"}}]),
            "{:?}",
            sent[0].1
        );
        let posted: Vec<Value> = day_events(&d)
            .into_iter()
            .filter(|e| e["kind"] == "slack_posted")
            .collect();
        assert_eq!(posted.len(), 1, "{posted:?}");
        assert!(posted[0].get("token").is_none(), "{posted:?}");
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
            banner_jump: None,
            socket: None,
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

    /// A second waiting session, `docs`, whose wait began 20 minutes before `S0 + 600`.
    fn add_docs(d: &Path) {
        std::fs::write(
            d.join("sessions/s-2.json"),
            json!({"session_id": "s-2", "cwd": "/home/u/docs", "state": "blocked",
                   "mission": "other mission", "updated_at": S0 - 600, "turn_ended_at": S0 - 600,
                   "transcript_path": d.join("s-1.jsonl")})
            .to_string(),
        )
        .unwrap();
    }

    /// Runs `perform_pings` for `s-1` and `s-2`, both due now, on a Mac or
    /// on Linux; the deliverer has the app as a subscriber when `app`.
    fn two_due(
        name: &str,
        mac: bool,
        app: bool,
        docs_channels: Vec<Channel>,
    ) -> (PathBuf, Vec<Vec<String>>, Vec<Value>) {
        two_due_in(tmp(name), mac, app, vec![Channel::Desktop], docs_channels)
    }

    /// `two_due` in a prepared folder, with `api`'s channels too.
    fn two_due_in(
        d: PathBuf,
        mac: bool,
        app: bool,
        api_channels: Vec<Channel>,
        docs_channels: Vec<Channel>,
    ) -> (PathBuf, Vec<Vec<String>>, Vec<Value>) {
        add_docs(&d);
        ledger::claim(&d, "s-1", S0, Key::Step(1), S0 + 600).unwrap();
        ledger::claim(&d, "s-2", S0 - 600, Key::Step(2), S0 + 600).unwrap();
        let (nd, lines) = recording();
        if !app {
            nd.set_subscribers(&[]);
        }
        // The app: acks every banner it is sent, until the pings are done.
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let acker = {
            let (nd, done) = (Arc::clone(&nd), Arc::clone(&done));
            std::thread::spawn(move || {
                while app && !done.load(std::sync::atomic::Ordering::Relaxed) {
                    for id in [notify::SEVERAL_ID, "wk.s-1", "wk.s-2"] {
                        nd.ack(id);
                    }
                    std::thread::yield_now();
                }
            })
        };
        let calls = RefCell::new(Vec::new());
        let run = |s: &Spec, _t: Duration| -> Result<Vec<u8>, RunError> {
            let mut c = vec![s.program.to_string()];
            c.extend(s.args.iter().map(|a| a.to_string()));
            calls.borrow_mut().push(c);
            // A webhook post that Slack took: curl prints the HTTP status.
            Ok(if s.program == "curl" {
                b"200".to_vec()
            } else {
                Vec::new()
            })
        };
        let cx = EffectCtx {
            root: &d,
            run: &run,
            mac,
            keychain: false,
            claude: "claude",
            native: Some(&nd),
            banner_jump: None,
            socket: None,
        };
        let docs = Effect::Ping {
            sid: "s-2".into(),
            stamp: S0 - 600,
            key: Key::Step(2),
            level: 2,
            minutes: 30,
            trigger: Trigger::Blocked,
            channels: docs_channels,
        };
        let mut api = ping_effect(Key::Step(1));
        if let Effect::Ping { channels, .. } = &mut api {
            *channels = api_channels;
        }
        perform_pings(&cx, &[api, docs], S0 + 600);
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        acker.join().unwrap();
        let posts = lines
            .lock()
            .unwrap()
            .iter()
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
            .collect();
        (d, calls.into_inner(), posts)
    }

    fn outcome(d: &Path, sid: &str, stamp: i64) -> Option<String> {
        ledger::records(d, sid, stamp, 0)[0].outcome.clone()
    }

    /// RF-17: on a Mac, pings that fall due together show one "several at
    /// once" banner instead of one each, and each still counts as sent.
    #[test]
    fn pings_due_together_show_one_banner_on_a_mac() {
        let (d, calls, posts) = two_due("several-app", true, true, vec![Channel::Desktop]);
        assert_eq!(posts.len(), 1, "{posts:?}");
        let n = &posts[0]["post_notification"];
        assert_eq!(n["id"], "wk.several");
        assert_eq!(n["title"], "2 sessions need you");
        assert_eq!(n["body"], "docs 20m · api 10m");
        assert_eq!(n["category"], "WK_INFO");
        assert_eq!(n["sound"], Value::Null);
        assert_eq!(n["level"], "active");
        assert!(calls.is_empty(), "no AppleScript: {calls:?}");
        assert_eq!(outcome(&d, "s-1", S0).as_deref(), Some("sent:desktop"));
        assert_eq!(
            outcome(&d, "s-2", S0 - 600).as_deref(),
            Some("sent:desktop")
        );
        let sent: Vec<Value> = day_events(&d)
            .into_iter()
            .filter(|e| e["kind"] == "ping_sent")
            .collect();
        assert_eq!(sent.len(), 2, "{sent:?}");
        assert_eq!(
            std::fs::read_to_string(sent_path(&d, S0 + 600))
                .unwrap()
                .lines()
                .count(),
            2,
            "both count toward the daily cap"
        );
        std::fs::remove_dir_all(d).unwrap();
    }

    /// RF-17 with Slack app mode: the Mac shows one banner, and Slack still
    /// gets each session's own message, with its thread recorded.
    #[test]
    fn pings_due_together_still_post_each_to_the_slack_app() {
        let srv = FakeSlack::start();
        slack::test_base::set(Some(srv.base.clone()));
        let d = tmp("several-slack-app");
        std::fs::create_dir_all(d.join("secrets")).unwrap();
        std::fs::write(d.join("config"), "notify=desktop,slack\nslack_mode=app\n").unwrap();
        std::fs::write(d.join("secrets/slack-bot-token"), "xoxb-test-000000\n").unwrap();
        std::fs::write(d.join("secrets/slack-channel"), "C0123456789\n").unwrap();
        let both = vec![Channel::Desktop, Channel::Slack];
        let (d, calls, posts) = two_due_in(d, true, true, both.clone(), both);
        slack::test_base::set(None);
        assert_eq!(posts.len(), 1, "{posts:?}");
        assert_eq!(posts[0]["post_notification"]["id"], "wk.several");
        assert!(calls.is_empty(), "no AppleScript, no webhook: {calls:?}");
        assert_eq!(srv.methods(), ["chat.postMessage", "chat.postMessage"]);
        let threads: Vec<Value> = day_events(&d)
            .into_iter()
            .filter(|e| e["kind"] == "slack_posted")
            .map(|e| e["sid"].clone())
            .collect();
        assert_eq!(threads, ["s-1", "s-2"]);
        assert_eq!(
            outcome(&d, "s-1", S0).as_deref(),
            Some("sent:desktop+slack")
        );
        assert_eq!(
            outcome(&d, "s-2", S0 - 600).as_deref(),
            Some("sent:desktop+slack")
        );
        std::fs::remove_dir_all(d).unwrap();
    }

    /// RF-17 in webhook mode: one banner on the Mac, and one webhook post
    /// per session, each with that session's own words.
    #[test]
    fn pings_due_together_post_one_webhook_message_each() {
        let d = tmp("several-webhook");
        std::fs::create_dir_all(d.join("secrets")).unwrap();
        std::fs::write(d.join("config"), "notify=desktop,slack\n").unwrap();
        std::fs::write(
            d.join("secrets/slack-webhook"),
            "https://hooks.slack.com/services/T000/B000/XXXX\n",
        )
        .unwrap();
        let both = vec![Channel::Desktop, Channel::Slack];
        let (d, calls, posts) = two_due_in(d, true, true, both.clone(), both);
        assert_eq!(posts.len(), 1, "{posts:?}");
        assert_eq!(posts[0]["post_notification"]["id"], "wk.several");
        let texts: Vec<String> = calls
            .iter()
            .map(|c| {
                assert_eq!(c[0], "curl", "only webhook posts: {calls:?}");
                let body = &c[c.iter().position(|a| a == "--data-binary").unwrap() + 1];
                let v: Value = serde_json::from_str(body).unwrap();
                v["text"].as_str().unwrap().to_string()
            })
            .collect();
        assert_eq!(
            texts,
            [
                "✋ *api* · secret mission — needs you, waiting 10m",
                "⛔ *docs* · other mission — is blocked, waiting 20m",
            ]
        );
        assert!(
            !day_events(&d).iter().any(|e| e["kind"] == "slack_posted"),
            "webhook mode has no threads"
        );
        assert_eq!(
            outcome(&d, "s-1", S0).as_deref(),
            Some("sent:desktop+slack")
        );
        assert_eq!(
            outcome(&d, "s-2", S0 - 600).as_deref(),
            Some("sent:desktop+slack")
        );
        std::fs::remove_dir_all(d).unwrap();
    }

    /// RF-17 with Slack app mode: a joined ping for a session that already
    /// has a Slack thread goes into that thread as a reminder.
    #[test]
    fn a_joined_reminder_goes_into_the_sessions_thread() {
        let srv = FakeSlack::start();
        slack::test_base::set(Some(srv.base.clone()));
        let d = tmp("several-thread");
        std::fs::create_dir_all(d.join("secrets")).unwrap();
        std::fs::write(d.join("config"), "notify=desktop,slack\nslack_mode=app\n").unwrap();
        std::fs::write(d.join("secrets/slack-bot-token"), "xoxb-test-000000\n").unwrap();
        std::fs::write(d.join("secrets/slack-channel"), "C0123456789\n").unwrap();
        let mut f = Map::new();
        f.insert("sid".into(), "s-1".into());
        f.insert("stamp".into(), S0.into());
        f.insert("channel".into(), "C0123456789".into());
        f.insert("ts".into(), "1764849400.0001".into());
        f.insert("thread_ts".into(), "1764849400.0001".into());
        f.insert("folder".into(), "api".into());
        f.insert("state".into(), "needs-you".into());
        f.insert("reason".into(), "question".into());
        f.insert("first_wait".into(), 0.into());
        events::append(&d, S0 + 60, "slack_posted", f).unwrap();
        let both = vec![Channel::Desktop, Channel::Slack];
        let (d, _, posts) = two_due_in(d, true, true, both.clone(), both);
        slack::test_base::set(None);
        assert_eq!(posts.len(), 1, "{posts:?}");
        let sent = srv.calls.lock().unwrap().clone();
        let methods: Vec<&str> = sent.iter().map(|(m, _)| m.as_str()).collect();
        assert_eq!(methods, ["chat.postMessage", "chat.postMessage"]);
        // api: a reply in its thread, no new message.
        assert_eq!(sent[0].1["thread_ts"], "1764849400.0001", "{:?}", sent[0].1);
        assert_eq!(sent[0].1["channel"], "C0123456789");
        assert!(sent[0].1.get("blocks").is_none(), "{:?}", sent[0].1);
        assert!(
            sent[0].1["text"]
                .as_str()
                .unwrap()
                .starts_with("Still waiting · 10m"),
            "{:?}",
            sent[0].1
        );
        // docs: its first message, a new thread.
        assert!(sent[1].1.get("thread_ts").is_none(), "{:?}", sent[1].1);
        assert_eq!(
            sent[1].1["blocks"][0]["text"]["text"],
            "⛔ *docs* · other mission — blocked, waiting 20m"
        );
        let threads: Vec<Value> = day_events(&d)
            .into_iter()
            .filter(|e| e["kind"] == "slack_posted")
            .map(|e| e["sid"].clone())
            .collect();
        assert_eq!(threads, ["s-1", "s-2"], "only docs got a new thread");
        assert_eq!(
            outcome(&d, "s-1", S0).as_deref(),
            Some("sent:desktop+slack")
        );
        std::fs::remove_dir_all(d).unwrap();
    }

    /// Without the app, the one banner comes from AppleScript: title and
    /// body, no sound.
    #[test]
    fn pings_due_together_without_the_app_are_one_applescript_banner() {
        let (d, calls, posts) = two_due("several-noapp", true, false, vec![Channel::Desktop]);
        assert!(posts.is_empty());
        assert_eq!(calls.len(), 1, "{calls:?}");
        assert_eq!(calls[0][0], "osascript");
        assert!(
            !calls[0].iter().any(|a| a.contains("sound name")),
            "{calls:?}"
        );
        assert_eq!(
            calls[0][calls[0].len() - 2..],
            ["2 sessions need you", "docs 20m · api 10m"]
        );
        assert_eq!(outcome(&d, "s-1", S0).as_deref(), Some("sent:desktop"));
        assert_eq!(
            outcome(&d, "s-2", S0 - 600).as_deref(),
            Some("sent:desktop")
        );
        std::fs::remove_dir_all(d).unwrap();
    }

    /// Linux keeps one notification per session (§3 has no "several" row);
    /// a ping that doesn't reach the Mac isn't part of one either.
    #[test]
    fn several_is_mac_only_and_needs_two_banners() {
        let (d, calls, posts) = two_due("several-linux", false, true, vec![Channel::Desktop]);
        assert!(posts.is_empty());
        let titles: Vec<&str> = calls.iter().map(|c| c[c.len() - 2].as_str()).collect();
        assert_eq!(titles, ["api needs you", "docs is still waiting · 20m"]);
        std::fs::remove_dir_all(d).unwrap();

        let (d, _, posts) = two_due("several-slack", true, true, vec![]);
        let ids: Vec<&Value> = posts
            .iter()
            .map(|p| &p["post_notification"]["id"])
            .collect();
        assert_eq!(ids, [&json!("wk.s-1")], "one banner, its own");
        std::fs::remove_dir_all(d).unwrap();
    }

    /// Spec §2: a session's AppleScript fallback (the app didn't take the
    /// banner) sounds on the first ping or a Through Focus step only.
    #[test]
    fn the_applescript_fallback_sounds_on_the_first_ping_only() {
        let d = tmp("fallback-sound");
        std::fs::write(
            d.join("config"),
            "notify_sound=Ping\nnotify_steps=10:desktop,30:desktop,60:desktop+focus\n",
        )
        .unwrap();
        let (nd, _) = recording();
        nd.set_subscribers(&[]);
        let calls = RefCell::new(Vec::new());
        let run = |s: &Spec, _t: Duration| -> Result<Vec<u8>, RunError> {
            calls
                .borrow_mut()
                .push(format!("{} {}", s.program, s.args.join(" ")));
            Ok(Vec::new())
        };
        let cx = EffectCtx {
            root: &d,
            run: &run,
            mac: true,
            keychain: false,
            claude: "claude",
            native: Some(&nd),
            banner_jump: None,
            socket: None,
        };
        for level in [1, 2, 3] {
            ledger::claim(&d, "s-1", S0, Key::Step(level), S0 + 600).unwrap();
            let mut e = ping_effect(Key::Step(level));
            if let Effect::Ping { level: l, .. } = &mut e {
                *l = level;
            }
            perform_pings(&cx, &[e], S0 + 600 * i64::from(level));
        }
        let c = calls.into_inner();
        assert_eq!(c.len(), 3, "{c:?}");
        assert!(c.iter().all(|a| a.starts_with("osascript ")), "{c:?}");
        assert!(c[0].contains("sound name \"Ping\""), "first ping: {}", c[0]);
        assert!(
            !c[1].contains("sound name"),
            "a reminder is silent: {}",
            c[1]
        );
        assert!(
            c[2].contains("sound name \"Ping\""),
            "Through Focus: {}",
            c[2]
        );
        std::fs::remove_dir_all(d).unwrap();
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

    // RF-18: the Jump button on Linux.

    const FULL_HELP: &str =
        "  -A, --action=[NAME=]Text...\n  -p, --print-id\n  -r, --replace-id=REPLACE_ID\n";

    /// A deliverer whose `notify-send` is `/bin/sh -c script`: the script
    /// sees the arguments as `$@`; each call's arguments go to `log`. The
    /// stand-in gets an empty environment (ruling R2-1) with only the system
    /// `PATH` its `sleep` needs.
    fn linux_deliverer(d: &Path, script: &str) -> (NativeDeliverer, PathBuf) {
        let log = d.join("notify-send.log");
        let mut nd = NativeDeliverer::with_sink(Box::new(|_, _| {}));
        let sh = format!("printf '%s\\n' \"$*\" >>'{}'\n{script}\n", log.display());
        nd.spawn = Box::new(move |args| {
            Command::new("/bin/sh")
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .arg("-c")
                .arg(&sh)
                .arg("notify-send")
                .args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
        });
        (nd, log)
    }

    /// The runner for the probe and the plain banner: `--help` answers
    /// `help`, everything else succeeds silently.
    fn help_runner<'a>(
        help: &'static str,
        calls: &'a RefCell<Vec<String>>,
    ) -> impl Fn(&Spec, Duration) -> Result<Vec<u8>, RunError> + 'a {
        move |s: &Spec, _t: Duration| {
            calls.borrow_mut().push(s.args.join(" "));
            if s.args == ["--help"] {
                Ok(help.as_bytes().to_vec())
            } else {
                Ok(Vec::new())
            }
        }
    }

    fn api_banner(d: &Path, state: &str) -> Banner {
        let mut file: Map<String, Value> =
            serde_json::from_str(&std::fs::read_to_string(d.join("sessions/s-1.json")).unwrap())
                .unwrap();
        file.insert("state".into(), state.into());
        session_banner(d, &Config::load(d), "s-1", &file, S0 + 600, 1, false)
    }

    fn jump_to(tx: mpsc::Sender<String>) -> BannerJump {
        let tx = Mutex::new(tx);
        Arc::new(move |sid| {
            let _ = lock(&tx).send(sid);
        })
    }

    fn alive(pid: u32) -> bool {
        // SAFETY: signal 0 only checks that the process exists.
        unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
    }

    fn log_lines(log: &Path) -> Vec<String> {
        std::fs::read_to_string(log)
            .unwrap_or_default()
            .lines()
            .map(String::from)
            .collect()
    }

    /// Jump only for a session that can jump (rule 3) and a `notify-send`
    /// whose `--help` lists `--action`, asked once per agent start.
    #[test]
    fn linux_jump_needs_a_capable_session_and_the_action_flag() {
        let d = tmp("linux-jump-offer");
        let b = api_banner(&d, "needs-you");
        let (tx, _rx) = mpsc::channel();
        let on_jump = jump_to(tx);
        let calls = RefCell::new(Vec::new());

        // The session can't jump: the plain banner, no probe, nothing spawned.
        let (nd, log) = linux_deliverer(&d, "exit 0");
        let run = help_runner(FULL_HELP, &calls);
        let sc = SendCtx {
            run: &run,
            root: &d,
            mac: false,
            keychain: false,
        };
        assert!(nd.linux_send(&sc, &b, None));
        assert_eq!(calls.borrow().len(), 1);
        assert!(!calls.borrow()[0].contains("-A"), "{:?}", calls.borrow());
        assert!(log_lines(&log).is_empty());

        // `notify-send` without `--action`: probed once, then plain.
        calls.borrow_mut().clear();
        let (nd, log) = linux_deliverer(&d, "exit 0");
        let run = help_runner("  -u, --urgency=LEVEL\n", &calls);
        let sc = SendCtx {
            run: &run,
            root: &d,
            mac: false,
            keychain: false,
        };
        assert!(nd.linux_send(&sc, &b, Some(&on_jump)));
        assert!(nd.linux_send(&sc, &b, Some(&on_jump)));
        let c = calls.borrow().clone();
        assert_eq!(c.iter().filter(|a| *a == "--help").count(), 1, "{c:?}");
        assert_eq!(c.len(), 3, "{c:?}");
        assert!(log_lines(&log).is_empty());
        std::fs::remove_dir_all(d).unwrap();
    }

    /// The reader takes each line on its own: the id and the click may come
    /// in either order (`notify-send` may hold the id back until it exits).
    #[test]
    fn a_click_on_jump_reaches_the_loop_in_either_order() {
        for (name, script, nid) in [
            ("linux-jump-id-first", "printf '7\\njump\\n'", 7),
            ("linux-jump-click-first", "printf 'jump\\n8\\n'", 8),
        ] {
            let d = tmp(name);
            let b = api_banner(&d, "needs-you");
            let (tx, rx) = mpsc::channel();
            let on_jump = jump_to(tx);
            let calls = RefCell::new(Vec::new());
            let run = help_runner(FULL_HELP, &calls);
            let sc = SendCtx {
                run: &run,
                root: &d,
                mac: false,
                keychain: false,
            };
            let (nd, log) = linux_deliverer(&d, script);
            assert!(nd.linux_send(&sc, &b, Some(&on_jump)));
            assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), "s-1");
            assert_eq!(
                log_lines(&log),
                ["-a Watchkeeper -p -A jump=Jump -h string:x-canonical-private-synchronous:wk.s-1 -- api needs you secret mission · waiting 10m"]
            );
            let end = Instant::now() + Duration::from_secs(5);
            while nd.linux_shown("wk.s-1") != Some((Some(nid), None)) {
                assert!(Instant::now() < end, "{:?}", nd.linux_shown("wk.s-1"));
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(calls.borrow().as_slice(), ["--help"], "no plain banner too");
            std::fs::remove_dir_all(d).unwrap();
        }
    }

    /// A replace or a withdraw ends the earlier banner's waiter; the id stays
    /// until the session is gone. A finished banner keeps its Jump on withdraw.
    #[test]
    fn a_replace_or_withdraw_ends_the_waiter() {
        let d = tmp("linux-jump-end");
        let b = api_banner(&d, "needs-you");
        let (tx, _rx) = mpsc::channel();
        let on_jump = jump_to(tx);
        let calls = RefCell::new(Vec::new());
        let run = help_runner(FULL_HELP, &calls);
        let sc = SendCtx {
            run: &run,
            root: &d,
            mac: false,
            keychain: false,
        };
        let (nd, log) = linux_deliverer(&d, "echo 7\nexec sleep 30");
        assert!(nd.linux_send(&sc, &b, Some(&on_jump)));
        let (nid, first) = nd.linux_shown("wk.s-1").unwrap();
        let first = first.unwrap();
        assert_eq!(nid, Some(7));
        assert!(alive(first));

        assert!(nd.linux_send(&sc, &b, Some(&on_jump)));
        assert!(!alive(first), "the replace ended the first waiter");
        assert!(log_lines(&log)[1].starts_with("-a Watchkeeper -p -r 7 -A jump=Jump "));
        let second = nd.linux_shown("wk.s-1").unwrap().1.unwrap();
        assert!(alive(second));

        nd.withdraw("wk.s-1");
        assert!(!alive(second), "the withdraw ended the waiter");
        assert_eq!(
            nd.linux_shown("wk.s-1"),
            Some((Some(7), None)),
            "the id stays"
        );

        let done = api_banner(&d, "done");
        assert!(nd.linux_send(&sc, &done, Some(&on_jump)));
        let third = nd.linux_shown("wk.s-1").unwrap().1.unwrap();
        nd.withdraw("wk.s-1");
        assert!(alive(third), "a finished banner keeps its Jump");
        let live: HashSet<String> = ["s-1".to_string()].into();
        nd.forget_gone(&live);
        assert!(alive(third));
        nd.forget_gone(&HashSet::new());
        assert!(!alive(third), "the session is gone");
        assert_eq!(nd.linux_shown("wk.s-1"), None);
        std::fs::remove_dir_all(d).unwrap();
    }

    /// No id within the wait but `notify-send` still running: shown. A
    /// `notify-send` that fails gives the plain banner instead.
    #[test]
    fn a_jump_banner_without_an_id_is_shown_and_a_failing_one_falls_back() {
        let d = tmp("linux-jump-noid");
        let b = api_banner(&d, "needs-you");
        let (tx, _rx) = mpsc::channel();
        let on_jump = jump_to(tx);
        let calls = RefCell::new(Vec::new());
        let run = help_runner(FULL_HELP, &calls);
        let sc = SendCtx {
            run: &run,
            root: &d,
            mac: false,
            keychain: false,
        };
        let (nd, _) = linux_deliverer(&d, "exec sleep 30");
        assert!(nd.linux_send(&sc, &b, Some(&on_jump)));
        let (nid, pid) = nd.linux_shown("wk.s-1").unwrap();
        assert_eq!(nid, None);
        assert_eq!(calls.borrow().as_slice(), ["--help"]);
        nd.forget_gone(&HashSet::new());
        assert!(!alive(pid.unwrap()));

        calls.borrow_mut().clear();
        std::fs::remove_file(d.join("notify-send.log")).unwrap();
        let (nd, log) = linux_deliverer(&d, "exit 1");
        assert!(nd.linux_send(&sc, &b, Some(&on_jump)));
        assert_eq!(log_lines(&log).len(), 1, "tried once with the button");
        let c = calls.borrow().clone();
        assert_eq!(c.len(), 2, "{c:?}");
        assert!(
            c[1].starts_with("-a Watchkeeper -p -h "),
            "then plain: {c:?}"
        );
        assert_eq!(nd.linux_shown("wk.s-1"), Some((None, None)));
        std::fs::remove_dir_all(d).unwrap();
    }

    /// The probe answers `help`; a plain banner prints the id `9`.
    fn id_runner<'a>(
        calls: &'a RefCell<Vec<String>>,
    ) -> impl Fn(&Spec, Duration) -> Result<Vec<u8>, RunError> + 'a {
        move |s: &Spec, _t: Duration| {
            calls.borrow_mut().push(s.args.join(" "));
            if s.args == ["--help"] {
                Ok(FULL_HELP.as_bytes().to_vec())
            } else {
                Ok(b"9\n".to_vec())
            }
        }
    }

    /// C1: a `notify-send` that holds the id back (it may flush it only when
    /// it exits) leaves the next banner nothing to replace. After one such
    /// banner the agent stops adding the button: plain banners keep `-p`/`-r`.
    #[test]
    fn no_id_in_time_turns_the_button_off_for_the_run() {
        let d = tmp("linux-jump-off");
        let b = api_banner(&d, "needs-you");
        let (tx, _rx) = mpsc::channel();
        let on_jump = jump_to(tx);
        let calls = RefCell::new(Vec::new());
        let run = id_runner(&calls);
        let sc = SendCtx {
            run: &run,
            root: &d,
            mac: false,
            keychain: false,
        };
        let (nd, log) = linux_deliverer(&d, "exec sleep 30");
        assert!(
            nd.linux_send(&sc, &b, Some(&on_jump)),
            "shown: still running"
        );
        let first = nd.linux_shown("wk.s-1").unwrap().1.unwrap();

        assert!(nd.linux_send(&sc, &b, Some(&on_jump)));
        assert!(!alive(first), "the replace ended the first waiter");
        assert!(nd.linux_send(&sc, &b, Some(&on_jump)));
        assert_eq!(log_lines(&log).len(), 1, "no button after the first");
        let c = calls.borrow().clone();
        assert_eq!(c.len(), 3, "{c:?}");
        assert!(c[1].starts_with("-a Watchkeeper -p -h "), "{c:?}");
        assert!(c[2].starts_with("-a Watchkeeper -p -r 9 -h "), "{c:?}");
        assert_eq!(nd.linux_shown("wk.s-1"), Some((Some(9), None)));
        std::fs::remove_dir_all(d).unwrap();
    }

    /// C4: an id that a replaced banner's `notify-send` prints late is that
    /// banner's, not the new one's: the reader keeps it only while its banner
    /// is still the session's current one.
    #[test]
    fn a_late_id_never_overwrites_the_newer_banners() {
        let d = tmp("linux-jump-late");
        let b = api_banner(&d, "needs-you");
        let (tx, _rx) = mpsc::channel();
        let on_jump = jump_to(tx);
        let calls = RefCell::new(Vec::new());
        let run = id_runner(&calls);
        let sc = SendCtx {
            run: &run,
            root: &d,
            mac: false,
            keychain: false,
        };
        // The id comes only once `go` exists (after the replace), from a
        // child that outlives the kill; it gives up after 10 s.
        let (go, printed) = (d.join("go"), d.join("printed"));
        let (nd, _) = linux_deliverer(
            &d,
            &format!(
                "(i=0; while [ ! -e '{}' ]; do i=$((i+1)); [ $i -gt 200 ] && exit; sleep 0.05; done; echo 7; : >'{}') &\nexec sleep 30",
                go.display(),
                printed.display()
            ),
        );
        assert!(nd.linux_send(&sc, &b, Some(&on_jump)));
        assert!(nd.linux_send(&sc, &b, Some(&on_jump)));
        assert_eq!(nd.linux_shown("wk.s-1"), Some((Some(9), None)));
        std::fs::write(&go, "").unwrap();
        let end = Instant::now() + Duration::from_secs(5);
        while !printed.exists() {
            assert!(Instant::now() < end, "the late id never came");
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(
            nd.linux_shown("wk.s-1"),
            Some((Some(9), None)),
            "the newer banner's id stays"
        );
        std::fs::remove_dir_all(d).unwrap();
    }

    /// A focus method on this host, not the fallback, without the session list.
    #[test]
    fn can_jump_is_the_capability_check() {
        let file = |terminal: Value| -> Map<String, Value> {
            json!({"session_id": "s-1", "terminal": terminal})
                .as_object()
                .cloned()
                .unwrap()
        };
        let host = |found: Vec<&'static str>| jump::Host {
            mac: false,
            found,
            wayland: false,
            display: true,
        };
        let tmux = file(json!({"program": "tmux", "tmux_pane": "%3", "tty": "/dev/pts/4"}));
        assert!(can_jump(&tmux, &host(vec!["tmux"])));
        assert!(!can_jump(&tmux, &host(vec![])));
        // With no recorded tty, tmux needs a fresh listing (RF-15b); a banner
        // outlives any listing, so it gets no Jump.
        let no_tty = file(json!({"program": "tmux", "tmux_pane": "%3"}));
        assert!(!can_jump(&no_tty, &host(vec!["tmux"])));
        assert!(!can_jump(
            &file(json!({"program": "ghostty"})),
            &host(vec!["tmux"])
        ));
        assert!(!can_jump(
            &json!({}).as_object().cloned().unwrap(),
            &host(vec!["tmux"])
        ));
        // A click is the `jump` op, as the Mac banner sends it; no reply goes anywhere.
        assert_eq!(
            Value::Object(crate::agent::banner_jump_request("s-1")),
            json!({"op": "jump", "sid": "s-1"})
        );
        assert_eq!(crate::agent::BANNER_CONN, 0);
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
