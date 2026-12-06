//! The socket ops beyond `version`, `changed`, `refresh`, `snapshot` and
//! `subscribe` (`IMPLEMENTATION.md` §3). Most answer on the loop at once;
//! `doctor`, `test_notify` and `notify_now` run on a worker (`Job`) and answer
//! when they are done. Nothing here logs transcript text, prompts or replies,
//! and nothing sends input into a session.

use super::core::{self, read_session};
use super::effects::{record_send, EffectCtx, SlackPing};
use super::fit;
use super::slack;
use super::AgentState;
use serde_json::{json, Map, Value};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use wk_core::agents::{self, Agent};
use wk_core::config::Config;
use wk_core::hook::safe_sid;
use wk_core::ledger::{self, Key};
use wk_core::notify::{self, SendCtx};
use wk_core::problems::Problem;
use wk_core::schedule::Watch;
use wk_core::slack_app;
use wk_core::steps::{self, Channel};
use wk_core::{copy, events, jump, logbook, paths, reply, rules, sessions, settings, transcript};

/// The ops this file answers, in `IMPLEMENTATION.md` §3 order.
const OPS: [&str; 27] = [
    "jump",
    "open_in_new_tab",
    "attach_command",
    "resume_command",
    "mute",
    "pause",
    "resume",
    "test_notify",
    "notify_now",
    "config_get",
    "config_set",
    "config_list",
    "config_reset",
    "rules_get",
    "rules_set",
    "doctor",
    "logbook",
    "logbook_range",
    "logbook_search",
    "logbook_path",
    "history",
    "transcript_tail",
    "data_stats",
    "ack",
    "reply",
    "answer",
    "demo_notify",
];

/// The list ops: the array each answers, and whether its oldest items come
/// first. Over `REPLY_MAX` the oldest go (`fit::list`).
const LISTS: [(&str, &str, bool); 4] = [
    ("logbook", "entries", true),
    ("logbook_search", "entries", false),
    ("history", "segments", true),
    ("transcript_tail", "turns", true),
];

/// `logbook_range` covers at most this many days.
const RANGE_DAYS: i64 = 62;
/// `logbook_search` gives at most this many entries.
const SEARCH_MAX: usize = 100;

pub(crate) fn is_op(name: &str) -> bool {
    OPS.contains(&name)
}

pub(crate) struct JumpJob {
    target: jump::Target,
    listed: bool,
    attach: Option<String>,
}

pub(crate) struct OpenJob {
    target: jump::Target,
    cwd: String,
    sid: String,
}

pub(crate) struct ReplyJob {
    sid: String,
    target: jump::Target,
    text: String,
    via: String,
}

pub(crate) struct AnswerJob {
    sid: String,
    target: jump::Target,
    cwd: Option<PathBuf>,
    choice: reply::Choice,
    rule: Option<String>,
    reason: Option<String>,
}

/// Work for a worker thread.
pub(crate) enum Job {
    /// The last poll's result, if there was one.
    Doctor(Option<Result<Vec<Agent>, Problem>>),
    TestNotify(Channel),
    NotifyNow(Claimed),
    Jump(Box<JumpJob>),
    OpenTab(Box<OpenJob>),
    Reply(Box<ReplyJob>),
    Answer(Box<AnswerJob>),
    DemoNotify(Vec<notify::Banner>),
}

/// A `notify_now` that passed its checks on the loop thread and holds its
/// `q{k}` claim; the worker sends, then settles or releases it.
pub(crate) struct Claimed {
    sid: String,
    stamp: i64,
    k: u32,
    folder: String,
    state: String,
    minutes: u64,
    channels: Vec<Channel>,
    file: Map<String, Value>,
}

pub(crate) enum Handled {
    Reply(Value),
    Deferred(Job),
}

/// An error answer: the code, and the words for `invalid`.
pub(crate) struct Fail(&'static str, Option<String>);

type Out = Result<Map<String, Value>, Fail>;

fn bad() -> Fail {
    Fail("bad_request", None)
}

fn not_found() -> Fail {
    Fail("not_found", None)
}

fn invalid(message: String) -> Fail {
    Fail("invalid", Some(message))
}

fn ok() -> Out {
    Ok(Map::new())
}

fn with(fields: Value) -> Out {
    match fields {
        Value::Object(m) => Ok(m),
        _ => ok(),
    }
}

/// `{id, ok:true, …}` or `{id, ok:false, error, message?}` (ruling R2-27).
fn answer(id: &Value, out: Out) -> Value {
    let mut m = Map::new();
    m.insert("id".into(), id.clone());
    match out {
        Ok(fields) => {
            m.insert("ok".into(), true.into());
            m.extend(fields);
        }
        Err(Fail(code, message)) => {
            m.insert("ok".into(), false.into());
            m.insert("error".into(), code.into());
            if let Some(msg) = message {
                m.insert("message".into(), msg.into());
            }
        }
    }
    Value::Object(m)
}

/// The `sid` field: missing or not text is `bad_request`; an id `dispatch.sh`
/// would refuse is `not_found`.
fn sid(req: &Map<String, Value>) -> Result<&str, Fail> {
    let s = req.get("sid").and_then(Value::as_str).ok_or_else(bad)?;
    if logbook::safe_id(s) {
        Ok(s)
    } else {
        Err(not_found())
    }
}

fn text<'a>(req: &'a Map<String, Value>, k: &str) -> Result<&'a str, Fail> {
    req.get(k).and_then(Value::as_str).ok_or_else(bad)
}

/// A whole number in `lo..=hi`, `default` when missing or null.
fn number(req: &Map<String, Value>, k: &str, default: i64, lo: i64, hi: i64) -> Result<i64, Fail> {
    match req.get(k) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v.as_i64().filter(|n| (lo..=hi).contains(n)).ok_or_else(bad),
    }
}

/// Epoch seconds of `YYYY-MM-DD` at 00:00 UTC, for day arithmetic only.
fn day_number(d: &str) -> Option<i64> {
    if !events::is_day(d) {
        return None;
    }
    transcript::parse_rfc3339(&format!("{d}T00:00:00Z")).map(|s| s / 86_400)
}

/// A date field, today when missing.
fn date(req: &Map<String, Value>, k: &str, now: i64) -> Result<String, Fail> {
    match req.get(k) {
        None | Some(Value::Null) => Ok(core::day(now)),
        Some(Value::String(d)) if day_number(d).is_some() => Ok(d.clone()),
        Some(_) => Err(bad()),
    }
}

fn session_path(root: &Path, sid: &str) -> PathBuf {
    root.join("sessions").join(format!("{sid}.json"))
}

/// Answers `req` on the loop, or hands it to a worker. The caller ticks right
/// after, so `mute`, `pause` and `resume` take effect at once.
pub(crate) fn handle(st: &AgentState, req: &Map<String, Value>, now: i64) -> Handled {
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let op = req.get("op").and_then(Value::as_str).unwrap_or("");
    let root = st.root.as_path();
    let out = match op {
        "jump" => match jump_prepare(st, req) {
            Ok(job) => return Handled::Deferred(Job::Jump(Box::new(job))),
            Err(f) => Err(f),
        },
        "open_in_new_tab" => match open_tab_prepare(st, req) {
            Ok(Handled::Reply(v)) => {
                let mut f = match v {
                    Value::Object(m) => m,
                    _ => Map::new(),
                };
                return Handled::Reply(answer(
                    &id,
                    Ok({
                        f.remove("id");
                        f
                    }),
                ));
            }
            Ok(Handled::Deferred(job)) => return Handled::Deferred(job),
            Err(f) => Err(f),
        },
        "reply" => match reply_prepare(st, req) {
            Ok(job) => return Handled::Deferred(Job::Reply(Box::new(job))),
            Err(f) => Err(f),
        },
        "answer" => match answer_prepare(st, req) {
            Ok(job) => return Handled::Deferred(Job::Answer(Box::new(job))),
            Err(f) => Err(f),
        },
        "ack" => {
            if let Some(nid) = req
                .get("notification_id")
                .and_then(Value::as_str)
                .or_else(|| {
                    req.get("id")
                        .and_then(Value::as_str)
                        .filter(|s| s.starts_with("wk."))
                })
            {
                st.native.ack(nid);
            }
            ok()
        }
        "demo_notify" => match text(req, "type") {
            Ok(kind) => {
                let cfg = Config::load(root);
                match notify::demo_banners(kind, cfg.get("notify_sound")) {
                    Some(banners) => return Handled::Deferred(Job::DemoNotify(banners)),
                    None => Err(bad()),
                }
            }
            Err(f) => Err(f),
        },
        "attach_command" => attach_command(st.agents.as_ref(), req),
        "resume_command" => resume_command(root, req),
        "mute" => mute(root, req, now),
        "pause" => pause(root, req, now),
        "resume" => resume(root),
        "test_notify" => match req.get("channel").and_then(Value::as_str) {
            Some("desktop") => return Handled::Deferred(Job::TestNotify(Channel::Desktop)),
            Some("slack") => return Handled::Deferred(Job::TestNotify(Channel::Slack)),
            _ => Err(bad()),
        },
        "notify_now" => match notify_now_claim(root, req, now) {
            Ok(Some(c)) => return Handled::Deferred(Job::NotifyNow(c)),
            // Taken already, like a catch-up that went out: nothing more.
            Ok(None) => ok(),
            Err(f) => Err(f),
        },
        "doctor" => return Handled::Deferred(Job::Doctor(st.agents.clone())),
        "config_get" => config_get(root, req),
        "config_set" => text(req, "key").and_then(|k| config_write(root, k, text(req, "value")?)),
        "config_reset" => config_reset(root, req),
        "config_list" => with(json!({
            "settings": crate::config_cmd::settings_json(&Config::load(root)),
        })),
        "rules_get" => with(json!({
            "rules": rules::load(root).iter().map(rules::to_json).collect::<Vec<_>>(),
        })),
        "rules_set" => rules_set(root, req),
        "logbook" => date(req, "date", now).map(|d| {
            let mut m = Map::new();
            m.insert("entries".into(), logbook::entries(root, &d).into());
            m
        }),
        "logbook_range" => logbook_range(root, req),
        "logbook_search" => logbook_search(root, req, now),
        "logbook_path" => date(req, "date", now).and_then(|d| {
            let p = logbook::day_path(root, &d);
            with(json!({"path": p.to_string_lossy(), "exists": p.is_file()}))
        }),
        "history" => history(root, req, now),
        "transcript_tail" => transcript_tail(root, req),
        "data_stats" => Ok(data_stats(root)),
        _ => Err(Fail("unknown_op", None)),
    };
    let mut reply = answer(&id, out);
    if let (Some(&(_, key, oldest_first)), Value::Object(m)) =
        (LISTS.iter().find(|l| l.0 == op), &mut reply)
    {
        fit::list(m, key, oldest_first);
    }
    Handled::Reply(reply)
}

/// Runs a deferred op on a worker; the reply for request `id`.
pub(crate) fn run_job(cx: &EffectCtx, job: &Job, id: &Value, now: i64) -> Value {
    let out = match job {
        Job::Doctor(agents) => doctor(cx, agents.as_ref(), now),
        Job::TestNotify(ch) => test_notify(cx, *ch, now),
        Job::NotifyNow(c) => notify_now_send(cx, c, now),
        Job::Jump(j) => jump_run(cx, j),
        Job::OpenTab(o) => open_tab_run(cx, o),
        Job::Reply(r) => reply_run(cx, r, now),
        Job::Answer(a) => answer_run(cx, a, now),
        Job::DemoNotify(banners) => demo_notify_run(cx, banners),
    };
    answer(id, out)
}

fn jump_sid(req: &Map<String, Value>) -> Result<&str, Fail> {
    let s = sid(req)?;
    if s.starts_with('-') {
        Err(not_found())
    } else {
        Ok(s)
    }
}

fn attach_text(agents: Option<&Result<Vec<Agent>, Problem>>, sid: &str) -> Option<String> {
    let short = match agents {
        Some(Ok(list)) => list
            .iter()
            .find(|a| a.sid == sid)
            .and_then(|a| a.short.as_deref())
            .filter(|s| {
                !s.is_empty()
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
            }),
        _ => None,
    };
    short.map(|s| format!("claude attach {s}"))
}

fn jump_prepare(st: &AgentState, req: &Map<String, Value>) -> Result<JumpJob, Fail> {
    let sid = jump_sid(req)?;
    let root = st.root.as_path();
    let file = read_session(&session_path(root, sid)).ok_or_else(not_found)?;
    if file.get("state").and_then(Value::as_str) == Some("ended") {
        return Err(Fail("gone", None));
    }
    let listed = match st.agents.as_ref() {
        Some(Ok(list)) => {
            if !list.iter().any(|a| a.sid == sid) {
                return Err(Fail("gone", None));
            }
            true
        }
        None | Some(Err(_)) => false,
    };
    let target = file
        .get("terminal")
        .and_then(Value::as_object)
        .map(jump::Target::from_terminal)
        .unwrap_or_default();
    let host = jump::Host::here();
    let attach = attach_text(st.agents.as_ref(), sid);
    if jump::method(&target, &host, listed).is_none()
        && jump::front_app(&target, &host).is_none()
        && attach.is_none()
    {
        return Err(Fail("unsupported", None));
    }
    Ok(JumpJob {
        target,
        listed,
        attach,
    })
}

fn jump_run(cx: &EffectCtx, j: &JumpJob) -> Out {
    match jump::jump(
        cx.run,
        &jump::Host::here(),
        &j.target,
        j.listed,
        j.attach.as_deref(),
    ) {
        Ok(jump::Jumped::Focused(m)) => with(json!({"method": m.word()})),
        Ok(jump::Jumped::Fallback {
            app,
            front,
            command,
            copied,
        }) => with(json!({
            "method": "fallback",
            "app": app,
            "front": front,
            "command": command,
            "copied": copied,
        })),
        Err(e) => Err(Fail(e.word(), None)),
    }
}

fn most_recent_terminal(root: &Path) -> Option<jump::Target> {
    let Ok(rd) = std::fs::read_dir(root.join("sessions")) else {
        return None;
    };
    let mut best: Option<(i64, String, jump::Target)> = None;
    for e in rd.flatten() {
        let Ok(name) = e.file_name().into_string() else {
            continue;
        };
        let Some(sid) = name.strip_suffix(".json").filter(|s| safe_sid(s)) else {
            continue;
        };
        let Some(obj) = read_session(&e.path()) else {
            continue;
        };
        let Some(term) = obj.get("terminal").and_then(Value::as_object) else {
            continue;
        };
        let started = epoch(obj.get("started_at")).unwrap_or(i64::MIN);
        let replace = match &best {
            None => true,
            Some((best_t, best_sid, _)) => {
                started > *best_t || (started == *best_t && sid < best_sid.as_str())
            }
        };
        if replace {
            best = Some((started, sid.to_string(), jump::Target::from_terminal(term)));
        }
    }
    best.map(|(_, _, t)| t)
}

fn open_tab_prepare(st: &AgentState, req: &Map<String, Value>) -> Result<Handled, Fail> {
    let sid = jump_sid(req)?;
    let check = match req.get("check") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err(bad()),
    };
    let root = st.root.as_path();
    let log_entry = logbook::latest(root, sid);
    let sess_file = read_session(&session_path(root, sid));
    if log_entry.is_none() && sess_file.is_none() {
        return Err(not_found());
    }
    let target = most_recent_terminal(root).ok_or(Fail("unsupported", None))?;
    let host = jump::Host::here();
    let method = jump::new_tab_method(&target, &host).ok_or(Fail("unsupported", None))?;
    let cwd = log_entry
        .as_ref()
        .and_then(|v| v.get("cwd"))
        .and_then(Value::as_str)
        .or_else(|| {
            sess_file
                .as_ref()
                .and_then(|m| m.get("cwd"))
                .and_then(Value::as_str)
        })
        .unwrap_or("");
    if !Path::new(cwd).is_absolute() || !Path::new(cwd).is_dir() {
        return Err(not_found());
    }
    let running = match st.agents.as_ref() {
        Some(Ok(list)) => list.iter().any(|a| a.sid == sid),
        None | Some(Err(_)) => sess_file
            .as_ref()
            .is_some_and(|m| m.get("state").and_then(Value::as_str) != Some("ended")),
    };
    if running {
        return Err(Fail("running", None));
    }
    if check {
        return Ok(Handled::Reply(json!({"method": method.word()})));
    }
    Ok(Handled::Deferred(Job::OpenTab(Box::new(OpenJob {
        target,
        cwd: cwd.to_string(),
        sid: sid.to_string(),
    }))))
}

fn open_tab_run(cx: &EffectCtx, o: &OpenJob) -> Out {
    match jump::open_tab(
        cx.run,
        &jump::Host::here(),
        &o.target,
        &o.cwd,
        cx.claude,
        &o.sid,
    ) {
        Ok(m) => with(json!({"method": m.word()})),
        Err(e) => Err(Fail(e.word(), None)),
    }
}

fn reply_via(req: &Map<String, Value>) -> Result<String, Fail> {
    match req.get("via") {
        None | Some(Value::Null) => Ok("cli".to_string()),
        Some(Value::String(v)) => match v.as_str() {
            "slack" => Err(Fail("unsupported", None)),
            "tui" | "app" | "banner" | "cli" => Ok(v.clone()),
            _ => Err(bad()),
        },
        Some(_) => Err(bad()),
    }
}

fn reply_target_for_sid(
    root: &Path,
    req: &Map<String, Value>,
) -> Result<(String, Map<String, Value>, jump::Target), Fail> {
    let cfg = Config::load(root);
    if cfg.get("reply") != Some("1") {
        return Err(Fail("unsupported", None));
    }
    let _ = reply_via(req)?;
    let sid = jump_sid(req)?.to_string();
    let file = read_session(&session_path(root, &sid)).ok_or_else(not_found)?;
    if file.get("state").and_then(Value::as_str) == Some("ended") {
        return Err(Fail("gone", None));
    }
    let target = reply::target_from_file(&file);
    if reply::method(&target, &jump::Host::here()).is_none() {
        return Err(Fail("unsupported", None));
    }
    Ok((sid, file, target))
}

fn reply_prepare(st: &AgentState, req: &Map<String, Value>) -> Result<ReplyJob, Fail> {
    let root = st.root.as_path();
    let via = reply_via(req)?;
    let (sid, _file, target) = reply_target_for_sid(root, req)?;
    let raw = text(req, "text")?;
    let clean = reply::sanitize_reply(raw).map_err(|e| Fail(e.word(), None))?;
    Ok(ReplyJob {
        sid,
        target,
        text: clean,
        via,
    })
}

fn answer_prepare(st: &AgentState, req: &Map<String, Value>) -> Result<AnswerJob, Fail> {
    let root = st.root.as_path();
    let (sid, file, target) = reply_target_for_sid(root, req)?;
    let choice_str = text(req, "choice")?;
    let choice = reply::Choice::parse(choice_str).ok_or_else(bad)?;
    let reason = match req.get("reason") {
        None | Some(Value::Null) => None,
        Some(Value::String(r)) => {
            if r.trim().is_empty() {
                None
            } else {
                Some(reply::sanitize_reply(r).map_err(|e| Fail(e.word(), None))?)
            }
        }
        Some(_) => return Err(bad()),
    };
    let cwd = file
        .get("cwd")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let rule = if choice == reply::Choice::AlwaysAllow {
        let file_tool = file.get("tool").and_then(Value::as_str).unwrap_or("");
        let file_input = file
            .get("permission_command")
            .and_then(Value::as_str)
            .or_else(|| {
                file.get("tool_input")
                    .and_then(|v| v.get("command").or_else(|| v.get("file_path")))
                    .and_then(Value::as_str)
            })
            .unwrap_or("");
        let (tool, input): (String, String) = if !file_tool.is_empty() {
            (file_tool.to_string(), file_input.to_string())
        } else {
            let recorded = file.get("transcript_path").and_then(Value::as_str);
            let path = match paths::claude_home() {
                Some(home) => transcript::locate(&home, &sid, recorded),
                None => recorded.map(PathBuf::from).filter(|p| p.is_file()),
            };
            match path.and_then(|p| transcript::read_tail(&p).pending_tool) {
                Some(pt) => (pt.tool, pt.input),
                None => (String::new(), String::new()),
            }
        };
        let computed = reply::always_rule(&tool, &input).ok_or(Fail("failed", None))?;
        if cwd
            .as_deref()
            .is_none_or(|p| !p.is_absolute() || !p.is_dir())
        {
            return Err(Fail("failed", None));
        }
        Some(computed)
    } else {
        None
    };
    Ok(AnswerJob {
        sid,
        target,
        cwd,
        choice,
        rule,
        reason,
    })
}

fn reply_run(cx: &EffectCtx, job: &ReplyJob, now: i64) -> Out {
    let m = reply::send_reply(cx.run, &jump::Host::here(), &job.target, &job.text)
        .map_err(|e| Fail(e.word(), None))?;
    // Privacy: log sid and via only; never log reply text.
    let mut f = Map::new();
    f.insert("sid".into(), job.sid.as_str().into());
    f.insert("via".into(), job.via.as_str().into());
    let _ = events::append(cx.root, now, "reply_sent", f);
    if let Some(native) = cx.native {
        native.dismiss_banner(&format!("wk.{}", job.sid));
    }
    with(json!({"method": m.word()}))
}

fn answer_run(cx: &EffectCtx, job: &AnswerJob, now: i64) -> Out {
    let m = reply::send_answer(
        cx.run,
        &jump::Host::here(),
        &job.target,
        job.cwd.as_deref(),
        job.choice,
        job.rule.as_deref(),
        job.reason.as_deref(),
    )
    .map_err(|e| Fail(e.word(), None))?;
    // Privacy: log sid and choice only; never log reason text.
    let mut f = Map::new();
    f.insert("sid".into(), job.sid.as_str().into());
    f.insert("choice".into(), job.choice.word().into());
    let _ = events::append(cx.root, now, "prompt_answered", f);
    if let Some(native) = cx.native {
        native.dismiss_banner(&format!("wk.{}", job.sid));
    }
    if let Some(rule) = &job.rule {
        with(json!({
            "method": m.word(),
            "rule": rule,
            "rule_file": reply::RULE_FILE,
        }))
    } else {
        with(json!({"method": m.word()}))
    }
}

/// Decision 16, ruling R2-11: text only, from the last poll.
fn attach_command(agents: Option<&Result<Vec<Agent>, Problem>>, req: &Map<String, Value>) -> Out {
    let sid = sid(req)?;
    match attach_text(agents, sid) {
        Some(cmd) => with(json!({"command": cmd})),
        None => Err(not_found()),
    }
}

/// The newest logbook entry, else the session file.
fn resume_command(root: &Path, req: &Map<String, Value>) -> Out {
    let sid = sid(req)?;
    let cwd = |m: &Map<String, Value>| {
        m.get("cwd")
            .and_then(Value::as_str)
            .unwrap_or(".")
            .to_string()
    };
    let found = match logbook::latest(root, sid) {
        Some(Value::Object(m)) => Some(cwd(&m)),
        _ => read_session(&session_path(root, sid)).map(|m| cwd(&m)),
    };
    match found {
        Some(dir) => with(json!({"command": logbook::resume_cmd(&dir, sid)})),
        None => Err(not_found()),
    }
}

/// `state/muted/{sid}`, the file `dispatch.sh` reads too.
fn mute(root: &Path, req: &Map<String, Value>, now: i64) -> Out {
    let sid = sid(req)?;
    let on = req.get("on").and_then(Value::as_bool).ok_or_else(bad)?;
    mute_session(root, sid, on, now)?;
    ok()
}

pub(crate) fn mute_session(root: &Path, sid: &str, on: bool, now: i64) -> Result<(), Fail> {
    if !logbook::safe_id(sid) || !session_path(root, sid).is_file() {
        return Err(not_found());
    }
    let p = paths::mute_path(root, sid);
    let done = if on {
        p.parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&p, b""))
    } else {
        match std::fs::remove_file(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    };
    if done.is_err() {
        return Err(invalid(copy::OP_CANT_SAVE.into()));
    }
    let mut f = Map::new();
    f.insert("sid".into(), sid.into());
    f.insert("on".into(), on.into());
    let _ = events::append(root, now, "muted", f);
    Ok(())
}

/// `state/pause_until`, as `dispatch.sh pause` writes it.
fn pause(root: &Path, req: &Map<String, Value>, now: i64) -> Out {
    let minutes = number(req, "minutes", 60, 1, 1440)?;
    let until = now + minutes * 60;
    let state = root.join("state");
    let tmp = state.join(format!(".pause_until.{}", std::process::id()));
    let written = std::fs::create_dir_all(&state)
        .and_then(|()| {
            std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o644)
                .open(&tmp)
        })
        .and_then(|mut f| f.write_all(format!("{until}\n").as_bytes()))
        .and_then(|()| std::fs::rename(&tmp, state.join("pause_until")));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
        return Err(invalid(copy::OP_CANT_SAVE.into()));
    }
    with(json!({"paused_until": until}))
}

fn resume(root: &Path) -> Out {
    match std::fs::remove_file(root.join("state/pause_until")) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(invalid(copy::OP_CANT_SAVE.into()))
        }
        _ => with(json!({"paused_until": null})),
    }
}

fn unknown_key(key: &str) -> Fail {
    invalid(format!("unknown setting: {key}"))
}

fn config_get(root: &Path, req: &Map<String, Value>) -> Out {
    let key = text(req, "key")?;
    let st = settings::find(key).ok_or_else(|| unknown_key(key))?;
    let cfg = Config::load(root);
    with(json!({"value": cfg.get(key).unwrap_or(st.default)}))
}

/// The CLI's `config set`: the same checks, words and writer.
fn config_write(root: &Path, key: &str, value: &str) -> Out {
    settings::find(key).ok_or_else(|| unknown_key(key))?;
    match settings::write(root, key, value) {
        Ok(v) => with(json!({"value": v})),
        Err(words) => Err(invalid(words)),
    }
}

/// Writes the default as the value, the way `config set KEY DEFAULT` does.
fn config_reset(root: &Path, req: &Map<String, Value>) -> Out {
    let key = text(req, "key")?;
    let st = settings::find(key).ok_or_else(|| unknown_key(key))?;
    config_write(root, key, st.default)
}

/// All the rules are checked before the file is touched.
fn rules_set(root: &Path, req: &Map<String, Value>) -> Out {
    let list = req.get("rules").and_then(Value::as_array).ok_or_else(bad)?;
    let mut parsed = Vec::with_capacity(list.len());
    for v in list {
        parsed.push(rules::from_json(v).map_err(invalid)?);
    }
    rules::save(root, &parsed).map_err(invalid)?;
    ok()
}

fn logbook_range(root: &Path, req: &Map<String, Value>) -> Out {
    let from = text(req, "from")?;
    let to = text(req, "to")?;
    let (Some(a), Some(b)) = (day_number(from), day_number(to)) else {
        return Err(bad());
    };
    if b < a || b - a + 1 > RANGE_DAYS {
        return Err(bad());
    }
    let days: Vec<Value> = logbook::days(root)
        .into_iter()
        .filter(|d| d.as_str() >= from && d.as_str() <= to)
        .filter_map(|d| {
            let e = logbook::entries(root, &d);
            if e.is_empty() {
                return None;
            }
            let done = e.iter().filter(|x| x["state"] == "done").count();
            let open = e.iter().filter(|x| x["reason"] == "idle").count();
            Some(json!({"date": d, "entries": e.len(), "done": done, "open": open}))
        })
        .collect();
    with(json!({"days": days}))
}

/// The last `days` days through today, newest first.
fn logbook_search(root: &Path, req: &Map<String, Value>, now: i64) -> Out {
    let q = text(req, "q")?;
    if q.trim().is_empty() {
        return Err(bad());
    }
    let days = number(req, "days", 30, 1, 366)?;
    let from = core::day(now - (days - 1) * 86_400);
    let mut m = Map::new();
    let found = logbook::search(root, &from, &core::day(now), q, SEARCH_MAX);
    m.insert("entries".into(), found.into());
    Ok(m)
}

/// `started_at` as the hook writes it: a number or a string of digits.
fn epoch(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Number(n) => n.as_i64(),
        Value::String(s) if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) => {
            s.parse().ok()
        }
        _ => None,
    }
}

/// Segments of the `state` events from the session's start day (else two
/// days back) through today; each ends where the next starts.
fn history(root: &Path, req: &Map<String, Value>, now: i64) -> Out {
    let sid = sid(req)?;
    let started = read_session(&session_path(root, sid)).and_then(|m| epoch(m.get("started_at")));
    let from = core::day(started.unwrap_or(now - 2 * 86_400));
    let mut runs: Vec<(String, i64)> = Vec::new();
    for (state, at) in events::history(root, sid, &from, &core::day(now)) {
        if runs.last().is_none_or(|(s, _)| *s != state) {
            runs.push((state, at));
        }
    }
    let segments: Vec<Value> = runs
        .iter()
        .enumerate()
        .map(|(i, (state, at))| {
            let to = runs.get(i + 1).map(|(_, t)| *t);
            json!({"state": state, "from": at, "to": to})
        })
        .collect();
    let mut m = Map::new();
    m.insert("segments".into(), segments.into());
    Ok(m)
}

/// Rule 4: read for the caller, never stored or logged.
fn transcript_tail(root: &Path, req: &Map<String, Value>) -> Out {
    let sid = sid(req)?;
    let n = number(req, "turns", 10, 1, 50)?;
    let recorded = read_session(&session_path(root, sid)).and_then(|m| {
        m.get("transcript_path")
            .and_then(Value::as_str)
            .map(String::from)
    });
    let path = match paths::claude_home() {
        Some(home) => transcript::locate(&home, sid, recorded.as_deref()),
        None => recorded.map(PathBuf::from).filter(|p| p.is_file()),
    };
    let Some(path) = path else {
        return Err(not_found());
    };
    let turns: Vec<Value> = transcript::turns(&path, n as usize)
        .into_iter()
        .map(|t| json!({"role": t.role, "text": t.text, "at": t.at}))
        .collect();
    let mut m = Map::new();
    m.insert("turns".into(), turns.into());
    Ok(m)
}

/// Files and bytes under `dir`; links are counted, not followed.
fn usage(dir: &Path) -> (u64, u64) {
    let (mut files, mut bytes) = (0, 0);
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let Ok(meta) = std::fs::symlink_metadata(e.path()) else {
                continue;
            };
            if meta.is_dir() {
                stack.push(e.path());
            } else {
                files += 1;
                bytes += meta.len();
            }
        }
    }
    (files, bytes)
}

fn data_stats(root: &Path) -> Map<String, Value> {
    let mut total = 0;
    let folders: Vec<Value> = ["sessions", "events", "logbook", "state"]
        .iter()
        .map(|name| {
            let (files, bytes) = usage(&root.join(name));
            total += bytes;
            json!({"name": name, "files": files, "bytes": bytes})
        })
        .collect();
    let mut m = Map::new();
    m.insert("folders".into(), folders.into());
    m.insert("total_bytes".into(), total.into());
    m
}

/// `doctor::checks` with this machine's probe; the agent is running, so the
/// `agent` check gets its own version. Fix commands are text only.
fn doctor(cx: &EffectCtx, last: Option<&Result<Vec<Agent>, Problem>>, now: i64) -> Out {
    let agents = match last {
        Some(r) => r.clone(),
        None => agents::fetch(cx.claude, agents::TIMEOUT),
    };
    let cfg = Config::load(cx.root);
    let env = |k: &str| std::env::var(k).ok();
    let claude_home = paths::claude_home();
    let inp = sessions::Inputs {
        root: cx.root,
        claude_home: claude_home.as_deref(),
        now,
        stale_minutes: sessions::stale_minutes(&env, &cfg),
        read_tail: false,
    };
    let list = sessions::build(&inp, agents.clone());
    let me = || Some(env!("CARGO_PKG_VERSION").to_string());
    let checks = crate::doctor_cmd::checks_here(cx.root, &agents, &list, &cfg, &me);
    with(json!({
        "checked_at": now,
        "checks": checks.iter().map(wk_core::doctor::Check::to_json).collect::<Vec<_>>(),
    }))
}

fn send_ctx<'a>(cx: &'a EffectCtx) -> SendCtx<'a> {
    SendCtx {
        run: cx.run,
        root: cx.root,
        mac: cx.mac,
        keychain: cx.keychain,
    }
}

/// Decision 25: `dispatch.sh`'s test words, even to a channel that is off.
/// Slack without a valid link runs nothing.
fn test_notify(cx: &EffectCtx, ch: Channel, now: i64) -> Out {
    let sc = send_ctx(cx);
    let sent = match ch {
        Channel::Desktop => {
            let cfg = Config::load(cx.root);
            let sound = cfg.get("notify_sound");
            let banner = notify::test_banner(sound);
            if cx.mac
                && cfg.get("native_notifications").unwrap_or("auto") != "off"
                && cx.native.is_some_and(|n| n.post_and_wait(&banner))
            {
                true
            } else if !cx.mac && cx.native.is_some() {
                notify::linux_banner(&sc, &banner)
            } else {
                notify::desktop_with_sound(&sc, copy::TEST_TITLE, copy::TEST_BODY, sound)
            }
        }
        Channel::Slack => {
            let cfg = Config::load(cx.root);
            if cfg.get("slack_mode") == Some("app") {
                match notify::slack_app_post_creds(&sc) {
                    Some((bot_token, channel)) => slack::chat_post_message(
                        &bot_token,
                        &slack_app::test_message_payload(&channel),
                    )
                    .is_ok(),
                    None => return Err(Fail("no_link", None)),
                }
            } else {
                match notify::slack_link(&sc) {
                    Some(url) => notify::slack_to(&sc, &url, copy::TEST_SLACK),
                    None => return Err(Fail("no_link", None)),
                }
            }
        }
    };
    let mut f = Map::new();
    f.insert("channel".into(), ch.word().into());
    f.insert("ok".into(), sent.into());
    let _ = events::append(cx.root, now, "test_sent", f);
    if sent {
        ok()
    } else {
        Err(Fail("failed", None))
    }
}

fn demo_notify_run(cx: &EffectCtx, banners: &[notify::Banner]) -> Out {
    let sc = send_ctx(cx);
    let cfg = Config::load(cx.root);
    let native_pref = cfg.get("native_notifications").unwrap_or("auto");
    let mut posted = 0usize;
    for b in banners {
        let ok = if !cx.mac {
            notify::linux_banner(&sc, b)
        } else if native_pref != "off" && cx.native.is_some_and(|n| n.post_and_wait(b)) {
            true
        } else {
            notify::desktop_banner_fallback(&sc, b)
        };
        if ok {
            posted += 1;
        }
    }
    with(json!({"posted": posted}))
}

/// Gives back a deferred job's claim when it can't run (the worker is gone).
pub(crate) fn undo(root: &Path, job: &Job) {
    if let Job::NotifyNow(c) = job {
        let _ = ledger::release(root, &c.sid, c.stamp, Key::CatchUp(c.k));
    }
}

/// Decision 24, on the loop thread: every gate but quiet hours still holds.
/// Then it takes `q{k}` before anything is sent (spec §6.7, ruling R2-30), so
/// a tick in the same pass can't send the catch-up too. `None`: already taken.
fn notify_now_claim(
    root: &Path,
    req: &Map<String, Value>,
    now: i64,
) -> Result<Option<Claimed>, Fail> {
    let sid = sid(req)?;
    let file = read_session(&session_path(root, sid)).ok_or_else(not_found)?;
    let w = Watch::from_file(sid, &file)
        .filter(|w| !w.sdk && matches!(w.state.as_str(), "needs-you" | "blocked"))
        .ok_or(Fail("not_waiting", None))?;
    let cfg = Config::load(root);
    let folder_rules = rules::load(root);
    let rule = rules::find(&folder_rules, &w.folder);
    if paths::mute_path(root, sid).exists() {
        return Err(Fail("muted", None));
    }
    if rule.is_some_and(|r| r.when == rules::When::Never) {
        return Err(Fail("rule", None));
    }
    if core::read_epoch(&root.join("state/pause_until")).is_some_and(|p| p > now) {
        return Err(Fail("paused", None));
    }
    if core::sent_today(root, now) >= cfg.num("notify_daily_max", 20) {
        return Err(Fail("daily_cap", None));
    }
    let list = steps::for_folder(&cfg, rule.filter(|r| r.when == rules::When::Now));
    let k = core::taken_level(root, now, sid, w.stamp);
    let Some(step) = list.get((k.max(1) as usize - 1).min(list.len().saturating_sub(1))) else {
        return Err(Fail("failed", None));
    };
    // A ledger that can't be written fails open, as the tick's `take` does.
    let taken = match ledger::claim(root, sid, w.stamp, Key::CatchUp(k), now) {
        Ok(t) => t,
        Err(_) => !ledger::path(root, sid, w.stamp, Key::CatchUp(k)).exists(),
    };
    Ok(taken.then(|| Claimed {
        sid: sid.to_string(),
        stamp: w.stamp,
        k,
        folder: w.folder.clone(),
        state: w.state.clone(),
        minutes: step.minutes,
        channels: step.channels.clone(),
        file,
    }))
}

/// On the sender worker, holding `q{k}`: send, then settle `sent:…` and log,
/// or release the claim so the end of quiet hours can still send it.
fn notify_now_send(cx: &EffectCtx, c: &Claimed, now: i64) -> Out {
    let root = cx.root;
    let key = Key::CatchUp(c.k);
    let cfg = Config::load(root);
    let minimal = cfg.get("notify_detail") == Some("minimal");
    let msg = notify::message(&c.file, now, minimal);
    let banner = super::effects::session_banner(&cfg, &c.sid, &c.file, now, c.k, minimal);
    let sp = SlackPing {
        sid: &c.sid,
        stamp: c.stamp,
        level: c.k,
        file: &c.file,
        now,
        folder: &c.folder,
        state: &c.state,
        reason: c.file.get("reason").and_then(Value::as_str).unwrap_or(""),
        legacy_text: &msg.slack,
    };
    let sent = super::effects::send_channels(
        &send_ctx(cx),
        cx.native,
        &cfg,
        &c.channels,
        &msg,
        Some(&banner),
        Some(&sp),
    );
    if sent.is_empty() {
        let _ = ledger::release(root, &c.sid, c.stamp, key);
        return Err(Fail("failed", None));
    }
    let _ = record_send(root, now);
    let outcome = format!("sent:{}", steps::join(&sent));
    let _ = ledger::settle(root, &c.sid, c.stamp, key, now, &outcome);
    let mut f = core::ping_fields(&c.sid, &c.folder, c.stamp, c.k);
    f.insert("minutes".into(), c.minutes.into());
    f.insert("state".into(), c.state.as_str().into());
    f.insert("wait".into(), now.saturating_sub(c.stamp).into());
    f.insert(
        "channels".into(),
        sent.iter().map(|ch| Value::from(ch.word())).collect(),
    );
    f.insert("catch_up".into(), true.into());
    f.insert("notify_now".into(), true.into());
    let _ = events::append(root, now, "ping_sent", f);
    ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_echo_the_id() {
        assert_eq!(
            answer(&json!(7), Err(invalid("words".into()))),
            json!({"id": 7, "ok": false, "error": "invalid", "message": "words"})
        );
        assert_eq!(
            answer(&json!("a"), with(json!({"value": "1"}))),
            json!({"id": "a", "ok": true, "value": "1"})
        );
        assert!(is_op("doctor") && !is_op("version") && !is_op("bogus"));
    }
}
