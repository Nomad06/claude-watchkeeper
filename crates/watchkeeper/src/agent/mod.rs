//! `watchkeeper agent`: the background service that schedules pings, writes
//! the logbook and serves `agent.sock`. `server` holds the socket and the
//! single instance; this file holds the core loop around `core::Core::tick`.
//! `--once` (hidden, for tests) runs one tick at `WATCHKEEPER_NOW` and prints
//! `signals`; it never polls `claude agents` and never writes the status cache.

pub mod core;
pub mod effects;
mod fit;
mod ops;
mod poll;
mod server;
mod slack;
mod watch;

use self::core::{Core, Effect};
use self::effects::NativeDeliverer;
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use wk_core::agents::Agent;
use wk_core::config::Config;
use wk_core::problems::{self, Problem, Severity};
use wk_core::schedule::{Plan, Watch};
use wk_core::sessions::{self, List};
use wk_core::steps::{self, Channel};
use wk_core::{api, client, notify, paths, proc};

const USAGE: &str = "usage: watchkeeper agent [--demo TYPE]\n";
/// The stack of non-TLS worker threads.
pub(crate) const STACK: usize = 256 * 1024;
/// Sender and Socket Mode threads may run TLS handshakes (`rustls` + `ring`).
const SENDER_STACK: usize = 1024 * 1024;
/// `refresh` polls at most this often.
const REFRESH_EVERY: Duration = Duration::from_secs(5);

pub fn run(args: &[String]) -> i32 {
    match args {
        [] => server::serve(),
        [a] if a == "--once" => once(),
        [f, kind] if f == "--demo" => demo(kind),
        _ => {
            eprint!("{USAGE}");
            1
        }
    }
}

fn demo(kind: &str) -> i32 {
    if !has_root() {
        return 1;
    }
    let root = paths::root();
    let cfg = Config::load(&root);
    let now = wk_core::now();
    let Some(banners) = notify::demo_banners(kind, cfg.get("notify_sound"), now) else {
        eprintln!(
            "usage: watchkeeper agent --demo <{}|all>",
            notify::DEMO_KINDS.join("|")
        );
        return 1;
    };
    // The agent posts them all, waits once for the acks, then falls back one
    // by one (10 s each at most): wait that long, so a slow answer never
    // makes this run its own fallback too and show each banner twice.
    let budget = Duration::from_secs(5)
        + effects::ack_timeout()
        + Duration::from_secs(10).saturating_mul(banners.len() as u32);
    if let Some(reply) = client::request(
        &root,
        &json!({"id": 1, "op": "demo_notify", "type": kind}),
        budget,
    ) {
        if reply.get("ok").and_then(Value::as_bool) == Some(true) {
            return 0;
        }
    }
    let run = proc::real_runner();
    let mac = cfg!(target_os = "macos");
    let sc = notify::SendCtx {
        run: &run,
        root: &root,
        mac,
        keychain: notify::use_keychain(mac, &|k| std::env::var(k).ok()),
    };
    let mut all_ok = true;
    for b in &banners {
        if !notify::desktop_banner_fallback(&sc, b) {
            all_ok = false;
        }
    }
    if all_ok {
        0
    } else {
        1
    }
}

/// The data folder comes from `WATCHKEEPER_DIR` or `HOME`; one must be set.
fn has_root() -> bool {
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    if env("WATCHKEEPER_DIR").is_none() && env("HOME").is_none() {
        eprintln!("agent: set HOME or WATCHKEEPER_DIR");
        return false;
    }
    true
}

fn once() -> i32 {
    if !has_root() {
        return 1;
    }
    let root = paths::root();
    let now = wk_core::now();
    let tick = Core::new(root.clone()).tick(now);
    let mac = cfg!(target_os = "macos");
    let claude = crate::status_cmd::claude_program();
    let run = proc::real_runner();
    let cx = effects::EffectCtx {
        root: &root,
        run: &run,
        mac,
        keychain: notify::use_keychain(mac, &|k| std::env::var(k).ok()),
        claude: &claude,
        native: None,
        banner_jump: None,
        socket: None,
    };
    for e in &tick.effects {
        effects::perform(&cx, e, now);
    }
    let signals = self::core::signals(&root, now, &Config::load(&root), &tick.plan);
    let _ = std::io::Write::write_all(
        &mut std::io::stdout(),
        format!("{}\n", api::signals_json(&signals)).as_bytes(),
    );
    0
}

/// How long the loop waits for a message: until the plan's next wake, at
/// least 1 s and at most 60 s; with nothing planned, until local midnight
/// (housekeeping).
pub fn nap(wake_at: Option<i64>, now: i64, midnight: i64) -> Duration {
    let secs = match wake_at {
        Some(at) => at.saturating_sub(now).clamp(1, 60),
        None => midnight.saturating_sub(now).max(1),
    };
    Duration::from_secs(secs.unsigned_abs())
}

/// The next local midnight after `now`.
pub(crate) fn next_midnight(now: i64) -> i64 {
    let tm = self::core::local(now);
    let into_day = i64::from(tm.hour) * 3600 + i64::from(tm.minute) * 60 + i64::from(tm.second);
    now - into_day + 86_400
}

/// The requests the loop answers; the listener answers the rest.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Op {
    Refresh,
    Snapshot,
    /// `banners`: false when the client shows no banners (RF-25).
    Subscribe {
        banners: bool,
    },
    /// Any other §3 op (`ops::is_op`), with the whole request.
    Call(Map<String, Value>),
}

/// What wakes the core loop.
pub(crate) enum Msg {
    /// The watcher saw a change, or the hook sent `changed`: when it happened.
    Changed(Instant),
    /// A `claude agents` poll ended.
    Polled(Result<Vec<Agent>, Problem>),
    /// A worker settled a step.
    Settled,
    /// `refresh`, `snapshot` or `subscribe` from connection `conn`.
    Request { conn: u64, id: Value, op: Op },
    /// A subscriber's connection closed.
    Closed(u64),
    /// A worker finished a deferred op: the reply line for `conn`.
    Reply { conn: u64, line: String },
    /// A `Mute this session` click arrived over Slack Socket Mode: the
    /// button's token, which a `slack_posted` event maps to its session.
    SlackMute {
        token: String,
        channel: Option<String>,
        ts: Option<String>,
        original_text: Option<String>,
    },
    /// A Linux banner's Jump button was clicked for this session.
    BannerJump(String),
}

/// The connection of a banner's own request: none, so its reply is dropped
/// (the listener numbers connections from 1).
pub(crate) const BANNER_CONN: u64 = 0;

/// A banner's Jump: the `jump` op, as the Mac banner's button sends it.
pub(crate) fn banner_jump_request(sid: &str) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("op".into(), "jump".into());
    m.insert("sid".into(), sid.into());
    m
}

/// What a worker thread does: a step the tick took, or a deferred op.
pub(crate) enum Work {
    Effect(Effect, i64),
    /// The pings of one tick, in order.
    Pings(Vec<Effect>, i64),
    Job {
        job: ops::Job,
        conn: u64,
        id: Value,
        now: i64,
    },
}

/// A request waiting for its reply.
struct Waiting {
    conn: u64,
    id: Value,
}

const EVENTS: [&str; 3] = ["sessions", "signals", "problems"];

/// What the loop keeps between ticks. Everything else is read from the
/// files at each tick, so a restart loses nothing.
pub(crate) struct AgentState {
    root: PathBuf,
    core: Core,
    out: Arc<server::Outbox>,
    native: Arc<NativeDeliverer>,
    tx: Sender<Msg>,
    poll_tx: Sender<()>,
    sender_tx: Sender<Work>,
    logbook_tx: Sender<Work>,
    terminal_tx: Sender<Work>,
    socket_mode: Option<slack::SocketModeHandle>,
    /// Whether the Socket Mode connection is live, for the sender (I4).
    socket_live: slack::SocketLive,
    /// The config file's last modification the socket thread was told about.
    config_seen: Option<std::time::SystemTime>,
    watching: Arc<AtomicBool>,
    plan: Plan,
    watches: Vec<Watch>,
    /// The last poll's result; `None` before the first.
    agents: Option<Result<Vec<Agent>, Problem>>,
    polling: bool,
    poller_gone: bool,
    last_poll: Option<Instant>,
    /// When the poll whose result is in `agents` was asked for.
    polled_at: Option<Instant>,
    last_snapshot: Option<Instant>,
    /// The last change to a session file that isn't ended.
    live_changed: Option<Instant>,
    /// `(sid, stamp, state)` of the last tick's session files.
    seen: Option<Vec<(String, i64, String)>>,
    prev_waiting: HashSet<String>,
    subscribers: Vec<u64>,
    /// Subscribers that asked for no banners (`banners: false`, RF-25): they
    /// get no `post_notification` and no ack is waited for on their account.
    no_banners: HashSet<u64>,
    /// The line last pushed for each of `EVENTS`.
    pushed: [String; 3],
    refreshes: Vec<Waiting>,
}

/// The service after the socket is bound: the threads (step 6), then the
/// loop on this thread (step 7). Returns only when every thread is gone.
pub(crate) fn serve_loop(root: PathBuf, listener: std::os::unix::net::UnixListener) -> i32 {
    let (tx, rx) = mpsc::channel::<Msg>();
    let started = wk_core::now();
    let spawned = (|| -> std::io::Result<AgentState> {
        let out = server::listen(listener, tx.clone(), started)?;
        let native = Arc::new(NativeDeliverer::new(Arc::clone(&out)));
        let watching = watch::spawn(&root, tx.clone());
        let socket_live = slack::SocketLive::default();
        Ok(AgentState {
            out,
            native: Arc::clone(&native),
            tx: tx.clone(),
            watching,
            poll_tx: poll::spawn(tx.clone())?,
            sender_tx: worker_with_stack(
                "sender",
                SENDER_STACK,
                root.clone(),
                tx.clone(),
                Some(Arc::clone(&native)),
                Some(socket_live.clone()),
            )?,
            logbook_tx: worker("logbook", root.clone(), tx.clone(), None)?,
            terminal_tx: worker("terminal", root.clone(), tx.clone(), None)?,
            socket_mode: None,
            socket_live,
            config_seen: None,
            core: Core::new(root.clone()),
            root: root.clone(),
            plan: Plan::default(),
            watches: Vec::new(),
            agents: None,
            polling: false,
            poller_gone: false,
            last_poll: None,
            polled_at: None,
            last_snapshot: None,
            live_changed: None,
            seen: None,
            prev_waiting: HashSet::new(),
            subscribers: Vec::new(),
            no_banners: HashSet::new(),
            pushed: Default::default(),
            refreshes: Vec::new(),
        })
    })();
    drop(tx);
    let mut st = match spawned {
        Ok(st) => st,
        Err(e) => {
            eprintln!("agent: can't start a thread: {e}");
            return 1;
        }
    };
    st.run(&rx)
}

/// A worker thread for one kind of effect. It settles each step it does,
/// then posts `Settled` so the loop ticks again at once. A deferred op posts
/// its reply first.
fn worker(
    name: &str,
    root: PathBuf,
    tx: Sender<Msg>,
    native: Option<Arc<NativeDeliverer>>,
) -> std::io::Result<Sender<Work>> {
    worker_with_stack(name, STACK, root, tx, native, None)
}

fn worker_with_stack(
    name: &str,
    stack: usize,
    root: PathBuf,
    tx: Sender<Msg>,
    native: Option<Arc<NativeDeliverer>>,
    socket: Option<slack::SocketLive>,
) -> std::io::Result<Sender<Work>> {
    let (wtx, wrx) = mpsc::channel::<Work>();
    std::thread::Builder::new()
        .name(name.into())
        .stack_size(stack)
        .spawn(move || {
            let run = proc::real_runner();
            let mac = cfg!(target_os = "macos");
            let banner_jump: effects::BannerJump = {
                let tx = tx.clone();
                Arc::new(move |sid| {
                    let _ = tx.send(Msg::BannerJump(sid));
                })
            };
            for work in wrx {
                let claude = crate::status_cmd::claude_program();
                let cx = effects::EffectCtx {
                    root: &root,
                    run: &run,
                    mac,
                    keychain: notify::use_keychain(mac, &|k| std::env::var(k).ok()),
                    claude: &claude,
                    native: native.as_deref(),
                    banner_jump: Some(&banner_jump),
                    socket: socket.as_ref(),
                };
                match work {
                    Work::Effect(e, now) => effects::perform(&cx, &e, now),
                    Work::Pings(list, now) => effects::perform_pings(&cx, &list, now),
                    Work::Job { job, conn, id, now } => {
                        let line = ops::run_job(&cx, &job, &id, now).to_string();
                        if tx.send(Msg::Reply { conn, line }).is_err() {
                            return;
                        }
                    }
                }
                if tx.send(Msg::Settled).is_err() {
                    return;
                }
            }
        })?;
    Ok(wtx)
}

fn reply(id: Value, fields: Map<String, Value>) -> String {
    let mut m = Map::new();
    m.insert("id".into(), id);
    m.insert("ok".into(), true.into());
    m.extend(fields);
    Value::Object(m).to_string()
}

/// An event line, `{event, <kind>: …}`; a `sessions` line is fitted to
/// `REPLY_MAX` (`fit::sessions`, with `ended` from `fit::ended_order`).
fn event(kind: &str, v: &Value, ended: &[usize]) -> String {
    let mut m = Map::new();
    m.insert("event".into(), kind.into());
    m.insert(kind.into(), v.clone());
    if kind == "sessions" {
        return fit::sessions(m, ended);
    }
    Value::Object(m).to_string()
}

impl AgentState {
    fn run(&mut self, rx: &Receiver<Msg>) -> i32 {
        // The first tick runs at once.
        let mut wait = Duration::ZERO;
        loop {
            let mut msgs = Vec::new();
            match rx.recv_timeout(wait) {
                Ok(m) => msgs.push(m),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return 1,
            }
            msgs.extend(rx.try_iter());
            wait = self.step(msgs);
        }
    }

    /// One pass: take the messages, tick, hand the effects over, rebuild
    /// and push what changed, answer the requests. Returns the next wait.
    fn step(&mut self, msgs: Vec<Msg>) -> Duration {
        let mut changed_at: Option<Instant> = None;
        let mut polled = false;
        let mut snapshots = Vec::new();
        let mut joins = Vec::new();
        let mut answer_now = Vec::new();
        let mut closed = Vec::new();
        let mut calls = Vec::new();
        let mut slack_mutes = Vec::new();
        for m in msgs {
            match m {
                Msg::Changed(at) => changed_at = Some(changed_at.map_or(at, |c| c.min(at))),
                Msg::Polled(r) => {
                    self.agents = Some(r);
                    // One poll runs at a time, so `last_poll` is when this
                    // one was asked for.
                    self.polled_at = self.last_poll;
                    self.polling = false;
                    polled = true;
                }
                Msg::Settled => {}
                Msg::Request { conn, id, op } => {
                    let w = Waiting { conn, id };
                    match op {
                        Op::Snapshot => {
                            self.last_snapshot = Some(Instant::now());
                            snapshots.push(w);
                        }
                        Op::Subscribe { banners } => {
                            if banners {
                                self.no_banners.remove(&w.conn);
                            } else {
                                self.no_banners.insert(w.conn);
                            }
                            joins.push(w);
                        }
                        Op::Refresh => self.refresh(w, &mut answer_now),
                        Op::Call(req) => calls.push((w.conn, req)),
                    }
                }
                Msg::Closed(conn) => closed.push(conn),
                Msg::Reply { conn, line } => self.out.send(conn, line, true),
                Msg::SlackMute {
                    token,
                    channel,
                    ts,
                    original_text,
                } => slack_mutes.push((token, channel, ts, original_text)),
                Msg::BannerJump(sid) => calls.push((BANNER_CONN, banner_jump_request(&sid))),
            }
        }

        let now = wk_core::now();
        // Before the tick, so a `mute` or a `pause` counts at once.
        for (conn, req) in calls {
            self.call(conn, &req, now);
        }
        for (token, channel, ts, original_text) in slack_mutes {
            // Only a token this computer posted names a session.
            let Some(sid) = self::core::sid_for_mute_token(&self.root, &token, now) else {
                continue;
            };
            if ops::mute_session(&self.root, &sid, true, now).is_ok() {
                if let (Some(ch), Some(msg_ts)) = (channel, ts) {
                    let _ = self.sender_tx.send(Work::Effect(
                        Effect::SlackMuted {
                            sid,
                            channel: ch,
                            ts: msg_ts,
                            original_text,
                        },
                        now,
                    ));
                }
            }
        }
        self.sync_socket_mode();
        let tick = self.core.tick(now);
        // The tick's pings go together, so the sender can tell when several
        // fall due at once; the Slack app steps follow on the same worker
        // (the one with the socket), the logbook steps go to their own.
        // A worker that is gone leaves its claims unsettled; the next start
        // retries them.
        let mut pings = Vec::new();
        let mut slack_steps = Vec::new();
        for e in tick.effects {
            match e {
                Effect::Ping { .. } => pings.push(e),
                Effect::SlackAnswered { .. }
                | Effect::SlackDigest { .. }
                | Effect::SlackMuted { .. } => slack_steps.push(e),
                Effect::Logbook { .. } => {
                    let _ = self.logbook_tx.send(Work::Effect(e, now));
                }
            }
        }
        if !pings.is_empty() {
            let _ = self.sender_tx.send(Work::Pings(pings, now));
        }
        for e in slack_steps {
            let _ = self.sender_tx.send(Work::Effect(e, now));
        }
        self.plan = tick.plan;
        self.note_changes(tick.watches, changed_at);

        let viewing = !self.subscribers.is_empty() || !snapshots.is_empty() || !joins.is_empty();
        let list = (polled || viewing).then(|| self.list(now, viewing));
        if let (true, Some(l)) = (polled, &list) {
            self.after_poll(now, l);
            answer_now.append(&mut self.refreshes);
        }
        for w in answer_now {
            self.out.send(w.conn, reply(w.id, Map::new()), true);
        }
        let mut joined = Vec::new();
        if let (true, Some(l)) = (viewing, &list) {
            joined = self.serve_view(now, l, snapshots, joins);
        }
        // A subscribe and the close of its connection can share a pass.
        settle_subscribers(&mut self.subscribers, &joined, &closed);
        let subs = &self.subscribers;
        self.no_banners.retain(|c| subs.contains(c));
        self.native
            .set_subscribers(&banner_subscribers(subs, &self.no_banners));
        if self.poll_due().is_some_and(|due| due <= Instant::now()) {
            self.ask_poll();
        }
        self.next_wait(now)
    }

    /// An op from `ops`: answered now, or handed to a worker (`doctor` to
    /// the logbook worker, the sends to the sender worker). A worker that is
    /// gone answers `busy`.
    fn call(&self, conn: u64, req: &Map<String, Value>, now: i64) {
        let job = match ops::handle(self, req, now) {
            ops::Handled::Reply(v) => {
                self.out.send(conn, v.to_string(), true);
                return;
            }
            ops::Handled::Deferred(job) => job,
        };
        let to = match job {
            ops::Job::Doctor(_) => &self.logbook_tx,
            ops::Job::TestNotify(_) | ops::Job::NotifyNow(_) | ops::Job::DemoNotify(_) => {
                &self.sender_tx
            }
            ops::Job::Jump(_) | ops::Job::OpenTab(_) => &self.terminal_tx,
        };
        let id = req.get("id").cloned().unwrap_or(Value::Null);
        let work = Work::Job {
            job,
            conn,
            id: id.clone(),
            now,
        };
        if let Err(mpsc::SendError(work)) = to.send(work) {
            if let Work::Job { job, .. } = &work {
                ops::undo(&self.root, job);
            }
            let busy = serde_json::json!({"id": id, "ok": false, "error": "busy"});
            self.out.send(conn, busy.to_string(), true);
        }
    }

    /// Starts or stops the Socket Mode thread to match the config. Only the
    /// config file is read here: the thread loads the tokens itself (on macOS
    /// through `security`), and stopping it never waits (M1). A change to the
    /// config file (setup writes it after the tokens) asks the thread to
    /// read the tokens again.
    fn sync_socket_mode(&mut self) {
        let cfg = Config::load(&self.root);
        let enabled = !self.root.join("disabled").exists()
            && cfg.get("slack_mode") == Some("app")
            && steps::channels(&cfg).contains(&Channel::Slack);
        if !enabled {
            self.socket_mode = None;
            return;
        }
        let mtime = std::fs::metadata(self.root.join("config"))
            .and_then(|m| m.modified())
            .ok();
        let config_changed = mtime != self.config_seen;
        self.config_seen = mtime;
        if let Some(h) = &self.socket_mode {
            if config_changed {
                h.recheck();
            }
            return;
        }
        let Ok(api) = slack::Api::from_env() else {
            return;
        };
        let root = self.root.clone();
        let load: slack::CredsLoader = Arc::new(move || {
            let run = proc::real_runner();
            let mac = cfg!(target_os = "macos");
            let sc = notify::SendCtx {
                run: &run,
                root: &root,
                mac,
                keychain: notify::use_keychain(mac, &|k| std::env::var(k).ok()),
            };
            notify::slack_app_creds(&sc)
        });
        self.socket_mode =
            slack::SocketModeHandle::spawn(api, load, &self.socket_live, self.tx.clone());
    }

    fn refresh(&mut self, w: Waiting, answer_now: &mut Vec<Waiting>) {
        if self.polling {
            self.refreshes.push(w);
        } else if self.poller_gone || self.last_poll.is_some_and(|t| t.elapsed() < REFRESH_EVERY) {
            answer_now.push(w);
        } else {
            self.ask_poll();
            if self.polling {
                self.refreshes.push(w);
            } else {
                answer_now.push(w);
            }
        }
    }

    fn ask_poll(&mut self) {
        if self.poll_tx.send(()).is_ok() {
            self.polling = true;
            self.last_poll = Some(Instant::now());
        } else {
            self.poller_gone = true;
        }
    }

    /// When the next on-demand poll may run (Decision 15, ruling R2-10).
    fn poll_due(&self) -> Option<Instant> {
        if self.polling || self.poller_gone {
            return None;
        }
        let demand = poll::Demand {
            live: self.watches.iter().any(|w| w.state != "ended"),
            subscribed: !self.subscribers.is_empty(),
            snapshot_at: self.last_snapshot,
            changed_at: self.live_changed,
        };
        poll::due(&demand, self.last_poll, Instant::now())
    }

    fn next_wait(&self, now: i64) -> Duration {
        let mut wait = nap(self.plan.wake_at, now, next_midnight(now));
        if !self.watching.load(Ordering::Relaxed) {
            wait = wait.min(Duration::from_secs(60));
        }
        if let Some(due) = self.poll_due() {
            wait = wait.min(due.saturating_duration_since(Instant::now()));
        }
        wait
    }

    /// Notes when a session file that isn't ended appeared or changed, and
    /// sends `withdraw_notification` when a waiting session stops waiting
    /// (and for "several at once" when one of its sessions does).
    fn note_changes(&mut self, watches: Vec<Watch>, at: Option<Instant>) {
        let now: Vec<(String, i64, String)> = watches
            .iter()
            .map(|w| (w.sid.clone(), w.stamp, w.state.clone()))
            .collect();
        // `watches` is sorted by sid, so `now` is sorted too.
        if let Some(before) = &self.seen {
            if now
                .iter()
                .any(|w| w.2 != "ended" && before.binary_search(w).is_err())
            {
                self.live_changed = Some(at.unwrap_or_else(Instant::now));
            }
        }
        let now_waiting: HashSet<String> = watches
            .iter()
            .filter(|w| matches!(w.state.as_str(), "needs-you" | "blocked"))
            .map(|w| w.sid.clone())
            .collect();
        for sid in &self.prev_waiting {
            if !now_waiting.contains(sid) {
                self.native.withdraw(&format!("wk.{sid}"));
            }
        }
        if self.native.several_ended(&now_waiting) {
            self.native.withdraw(notify::SEVERAL_ID);
        }
        let live: HashSet<String> = watches
            .iter()
            .filter(|w| w.state != "ended")
            .map(|w| w.sid.clone())
            .collect();
        self.native.forget_gone(&live);
        self.prev_waiting = now_waiting;
        self.seen = Some(now);
        self.watches = watches;
    }

    /// The list from the last poll; before the first, the session files
    /// alone, with no problem.
    fn list(&self, now: i64, read_tail: bool) -> List {
        let env = |k: &str| std::env::var(k).ok();
        let cfg = Config::load(&self.root);
        let claude_home = paths::claude_home();
        let inp = sessions::Inputs {
            root: &self.root,
            claude_home: claude_home.as_deref(),
            now,
            stale_minutes: sessions::stale_minutes(&env, &cfg),
            read_tail,
        };
        list_from(
            &inp,
            self.agents.as_ref(),
            self.polled_at,
            Instant::now(),
            &wk_core::jump::Host::here(),
        )
    }

    /// The status cache and the `state` events, from a fresh poll.
    fn after_poll(&self, now: i64, list: &List) {
        let cache = crate::render::Cache {
            at: now,
            counts: list.counts(),
            error: list.problems.iter().any(|p| p.severity == Severity::Error),
        };
        let _ = crate::status_cmd::write_cache(&self.root, &cache);
        let states: Vec<(&str, sessions::State)> = list
            .sessions
            .iter()
            .map(|s| (s.sid.as_str(), s.state))
            .collect();
        poll::log_states(&self.root, now, &states);
    }

    /// `sessions`, `signals` and `problems` as the snapshot shows them.
    fn view(&self, now: i64, list: &List) -> [Value; 3] {
        let sessions: Vec<Value> = list
            .sessions
            .iter()
            .map(|s| {
                api::session_json(
                    s,
                    self.plan.chains.get(&s.sid),
                    self.plan.logbook_due.get(&s.sid).copied(),
                )
            })
            .collect();
        let cfg = Config::load(&self.root);
        let signals = self::core::signals(&self.root, now, &cfg, &self.plan);
        let problems: Vec<Value> = list.problems.iter().map(Problem::to_json).collect();
        [
            Value::Array(sessions),
            api::signals_json(&signals),
            Value::Array(problems),
        ]
    }

    /// Answers the snapshots, pushes what changed to the subscribers, then
    /// answers the new subscribers with the current three events. Returns
    /// their connections, for `settle_subscribers`.
    fn serve_view(
        &mut self,
        now: i64,
        list: &List,
        snapshots: Vec<Waiting>,
        joins: Vec<Waiting>,
    ) -> Vec<u64> {
        let view = self.view(now, list);
        let ages: Vec<(bool, Option<i64>)> = list
            .sessions
            .iter()
            .map(|s| (s.ended, s.since.or(s.started_at)))
            .collect();
        let ended = fit::ended_order(&ages);
        for w in snapshots {
            let mut m = Map::new();
            m.insert("id".into(), w.id);
            m.insert("ok".into(), true.into());
            for (k, v) in EVENTS.iter().zip(&view) {
                m.insert((*k).into(), v.clone());
            }
            self.out.send(w.conn, fit::sessions(m, &ended), true);
        }
        let lines: Vec<String> = EVENTS
            .iter()
            .zip(&view)
            .map(|(k, v)| event(k, v, &ended))
            .collect();
        for (i, line) in lines.iter().enumerate() {
            if *line != self.pushed[i] {
                for sub in &self.subscribers {
                    self.out.send(*sub, line.clone(), false);
                }
                self.pushed[i] = line.clone();
            }
        }
        joins
            .into_iter()
            .map(|w| {
                self.out.send(w.conn, reply(w.id, Map::new()), true);
                for line in &lines {
                    self.out.send(w.conn, line.clone(), false);
                }
                w.conn
            })
            .collect()
    }
}

/// The list from the last poll, asked for at `asked`; before the first, the
/// session files alone, with no problem. `capabilities.jump` agrees with
/// `jump`: a poll older than `ops::LISTED_FOR` lists nothing (M-3).
fn list_from(
    inp: &sessions::Inputs,
    agents: Option<&Result<Vec<Agent>, Problem>>,
    asked: Option<Instant>,
    at: Instant,
    host: &wk_core::jump::Host,
) -> List {
    let mut list = match agents {
        Some(r) => sessions::build(inp, r.clone()),
        None => {
            let mut l = sessions::build(inp, Err(problems::claude_cannot_list()));
            l.problems.clear();
            l
        }
    };
    if !ops::poll_fresh(asked, at) {
        for s in &mut list.sessions {
            s.listed = false;
        }
    }
    wk_core::jump::fill(&mut list, host);
    list
}

/// The subscribers that may show banners: the native deliverer posts only
/// to them and waits for an ack only while there is one (RF-25).
fn banner_subscribers(subs: &[u64], no_banners: &HashSet<u64>) -> Vec<u64> {
    subs.iter()
        .copied()
        .filter(|c| !no_banners.contains(c))
        .collect()
}

/// One pass's subscriber changes: the new subscribers first, then the
/// closed connections. So a connection that subscribed and closed in the
/// same pass ends up out, and one that subscribed twice is in once.
fn settle_subscribers(subs: &mut Vec<u64>, joined: &[u64], closed: &[u64]) {
    for c in joined {
        if !subs.contains(c) {
            subs.push(*c);
        }
    }
    subs.retain(|c| !closed.contains(c));
}

#[cfg(test)]
mod tests {
    use super::*;

    const S0: i64 = 1_764_847_920;

    /// M-3, fix round 1: the list an old poll gives lists nothing, so the
    /// methods that need a listing (Terminal.app, and tmux with no recorded
    /// tty) drop out of `capabilities.jump`. tmux with a tty keeps its check.
    #[test]
    fn an_old_poll_lists_nothing() {
        use wk_core::jump::{Host, Method};
        let root = std::env::temp_dir().join(format!("wk-agent-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("sessions")).unwrap();
        for (sid, term) in [
            (
                "term",
                r#"{"program": "Apple_Terminal", "tty": "/dev/ttys004"}"#,
            ),
            ("pane", r#"{"program": "tmux", "tmux_pane": "%7"}"#),
            (
                "ttyd",
                r#"{"program": "tmux", "tmux_pane": "%8", "tty": "/dev/ttys012"}"#,
            ),
        ] {
            std::fs::write(
                root.join(format!("sessions/{sid}.json")),
                format!(r#"{{"state": "needs-you", "terminal": {term}}}"#),
            )
            .unwrap();
        }
        let inp = sessions::Inputs {
            root: &root,
            claude_home: None,
            now: S0,
            stale_minutes: 15,
            read_tail: false,
        };
        let polled = Some(wk_core::agents::parse(
            br#"[{"sessionId": "term", "status": "idle"},
                 {"sessionId": "pane", "status": "idle"},
                 {"sessionId": "ttyd", "status": "idle"}]"#,
        ));
        let host = Host {
            mac: true,
            found: Host::TOOLS.to_vec(),
            wayland: false,
            display: false,
        };
        let asked = Instant::now();
        let jump_of = |at: Instant| {
            let list = list_from(&inp, polled.as_ref(), Some(asked), at, &host);
            ["term", "pane", "ttyd"].map(|sid| {
                let s = list.sessions.iter().find(|s| s.sid == sid).unwrap();
                (s.listed, s.jump)
            })
        };
        let fresh = jump_of(asked + Duration::from_secs(60));
        assert_eq!(
            fresh,
            [
                (true, Some(Method::Terminal)),
                (true, Some(Method::Tmux)),
                (true, Some(Method::Tmux))
            ]
        );
        let old = jump_of(asked + Duration::from_secs(61));
        assert_eq!(
            old,
            [(false, None), (false, None), (false, Some(Method::Tmux))]
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn nap_is_bounded() {
        let now = S0;
        assert_eq!(nap(None, now, now + 500), Duration::from_secs(500));
        assert_eq!(
            nap(Some(now + 3600), now, now + 500),
            Duration::from_secs(60)
        );
        assert_eq!(nap(Some(now + 10), now, now + 500), Duration::from_secs(10));
        assert_eq!(nap(Some(now - 5), now, now + 500), Duration::from_secs(1));
        assert_eq!(nap(None, now, now), Duration::from_secs(1));
        // C1: after the first ping the next step wakes the loop, not midnight.
        let stamp = now - 600;
        assert_eq!(
            nap(Some(stamp + 1800), stamp + 600, now + 40_000),
            Duration::from_secs(60)
        );
    }

    #[test]
    fn a_close_in_the_same_pass_as_its_subscribe_wins() {
        let mut subs = vec![1];
        settle_subscribers(&mut subs, &[5], &[5]);
        assert_eq!(subs, [1], "subscribed, then closed, in one pass");
        settle_subscribers(&mut subs, &[7, 7], &[]);
        assert_eq!(subs, [1, 7], "a second subscribe counts once");
        settle_subscribers(&mut subs, &[1], &[1, 9]);
        assert_eq!(subs, [7]);
    }

    #[test]
    fn next_midnight_is_a_day_start_ahead() {
        let m = next_midnight(S0);
        assert!(m > S0 && m - S0 <= 86_400 + 3600, "{m}");
        let tm = self::core::local(m);
        assert_eq!((tm.hour, tm.minute, tm.second), (0, 0, 0));
        assert_eq!(next_midnight(m), m + 86_400);
    }
}
