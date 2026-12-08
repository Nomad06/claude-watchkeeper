//! The logbook: one short entry per session, a port of `scripts/logbook.sh`.
//! The data files and the daily markdown must stay byte-compatible with the script.

use crate::config::Config;
use crate::hook::safe_sid;
use crate::jq::{alt, alt_value, text};
use crate::localtime;
use crate::proc::{Runner, Spec};
use crate::sessions::folder_name;
use serde_json::{json, Map, Value};
use std::cmp::Ordering;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The summary prompt: `logbook.sh` lines 33-37.
pub const PROMPT: &str = "Below is the end of a coding session transcript. Write exactly four lines, plain text, no markdown:
Goal: <what the session was for>
Done: <what was finished>
Next: <what is left>
Blocked: <what blocks progress, or nothing>";

/// The label stored with an AI summary.
pub const SUMMARY_MODEL: &str = "Haiku";

const TAIL_BYTES: u64 = 1 << 20;
const SUMMARY_TIMEOUT: Duration = Duration::from_secs(120);

fn log_dir(root: &Path) -> PathBuf {
    root.join("logbook")
}

fn day_of(at: i64) -> io::Result<String> {
    localtime::local(at)
        .map(|tm| localtime::ymd(&tm))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "time out of range"))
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

/// `cd '<cwd>' && claude -r <sid>`, with `'` in the folder written as `'\''`.
pub fn resume_cmd(cwd: &str, sid: &str) -> String {
    if safe_id(sid) {
        format!("cd {} && claude -r {sid}", quote(cwd))
    } else {
        format!("cd {} && claude -r {}", quote(cwd), quote(sid))
    }
}

/// `safe_id` of `logbook.sh`: not empty, only `[A-Za-z0-9._-]`, no leading `.`.
pub fn safe_id(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('.')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn tostring(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// jq `clean`: `tostring`, then control characters become spaces.
fn clean(v: &Value) -> String {
    tostring(v)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// jq's order for the values a start time can hold.
fn jq_cmp(a: &Value, b: &Value) -> Ordering {
    fn rank(v: &Value) -> u8 {
        match v {
            Value::Null => 0,
            Value::Bool(false) => 1,
            Value::Bool(true) => 2,
            Value::Number(_) => 3,
            Value::String(_) => 4,
            Value::Array(_) => 5,
            Value::Object(_) => 6,
        }
    }
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x
            .as_f64()
            .partial_cmp(&y.as_f64())
            .unwrap_or(Ordering::Equal),
        (Value::String(x), Value::String(y)) => x.cmp(y),
        _ => rank(a).cmp(&rank(b)),
    }
}

/// The `*.json` files of a day folder, in name order.
fn day_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v: Vec<PathBuf> = rd
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json") && p.is_file())
        .collect();
    v.sort();
    v
}

/// The entries of a day as stored, sorted by `started_at // ended_at` (stable).
fn stored(root: &Path, day: &str) -> Vec<Value> {
    let mut v: Vec<Value> = day_files(&log_dir(root).join("data").join(day))
        .iter()
        .filter_map(|p| serde_json::from_slice(&std::fs::read(p).ok()?).ok())
        .collect();
    v.sort_by(|a, b| jq_cmp(&sort_key(a), &sort_key(b)));
    v
}

fn sort_key(e: &Value) -> Value {
    alt_value(e.get("started_at"), e.get("ended_at"))
}

fn hm(v: Option<&Value>) -> String {
    let at = v
        .filter(|v| !matches!(v, Value::Null | Value::Bool(false)))
        .and_then(Value::as_f64)
        .and_then(|f| localtime::local(f as i64));
    match at {
        Some(tm) => format!("{:02}:{:02}", tm.hour, tm.minute),
        None => "?".to_string(),
    }
}

/// Rebuilds `{day}.md` from the day's data files; removes it when none are left.
pub fn render(root: &Path, day: &str) -> io::Result<()> {
    let dir = log_dir(root);
    let md = dir.join(format!("{day}.md"));
    let entries = stored(root, day);
    if day_files(&dir.join("data").join(day)).is_empty() {
        let _ = std::fs::remove_file(&md);
        return Ok(());
    }
    let null = Value::Null;
    let mut out = format!("# Claude Code logbook · {day}\n\n");
    for e in &entries {
        let get = |k: &str| e.get(k);
        let untitled = json!("untitled session");
        let title = alt(get("mission"), alt(get("mission_guess"), Some(&untitled)));
        out.push_str(&format!(
            "## {} → {} · {} — {}\n\n",
            hm(get("started_at")),
            hm(get("ended_at")),
            clean(get("folder").unwrap_or(&null)),
            clean(title.unwrap_or(&null)),
        ));
        let mut state = format!(
            "- **State:** {}",
            text(get("state")).unwrap_or_else(|| "?".to_string())
        );
        if let Some(n) = text(get("next")) {
            state.push_str(&format!(" · **Next:** {}", clean(&Value::String(n))));
        }
        if get("reason").and_then(Value::as_str) == Some("idle") {
            state.push_str(" · _idle, still open_");
        }
        out.push_str(&state);
        out.push('\n');
        let cwd = get("cwd").unwrap_or(&null);
        out.push_str(&format!("- **Folder:** `{}`\n", clean(cwd)));
        out.push_str(&format!(
            "- **Resume:** `cd {} && claude -r {}`\n",
            quote(&tostring(cwd)),
            tostring(get("session_id").unwrap_or(&null)),
        ));
        if let Some(s) = text(get("summary")) {
            let quoted: Vec<String> = s
                .split('\n')
                .map(|l| format!("> {}", clean(&Value::String(l.to_string()))))
                .collect();
            out.push_str(&format!("\n{}\n", quoted.join("\n")));
        }
        out.push('\n');
    }
    std::fs::create_dir_all(&dir)?;
    let tmp = dir.join(format!("{day}.md.tmp"));
    std::fs::write(&tmp, out)?;
    std::fs::rename(&tmp, &md)
}

/// Creates or refreshes the session's entry for the local day of `now`. A missing
/// or unsafe session id, or a missing session file, writes nothing.
pub fn write(
    root: &Path,
    sid: &str,
    reason: &str,
    now: i64,
    summary: Option<&str>,
) -> io::Result<()> {
    if !safe_sid(sid) || !safe_id(sid) {
        return Ok(());
    }
    let Ok(bytes) = std::fs::read(root.join("sessions").join(format!("{sid}.json"))) else {
        return Ok(());
    };
    let session: Value = serde_json::from_slice(&bytes)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "session file is not JSON"))?;
    let day = day_of(now)?;
    let data = log_dir(root).join("data");
    let mine = data.join(&day);
    std::fs::create_dir_all(&mine)?;

    // One entry per session: drop an older copy (e.g. "idle" yesterday, "ended" today).
    if let Ok(rd) = std::fs::read_dir(&data) {
        let mut others: Vec<String> = rd
            .filter_map(Result::ok)
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|d| *d != day)
            .collect();
        others.sort();
        for d in others {
            let old = data.join(&d).join(format!("{sid}.json"));
            if old.is_file() {
                let _ = std::fs::remove_file(&old);
                render(root, &d)?;
            }
        }
    }

    let get = |k: &str| session.get(k).cloned().unwrap_or(Value::Null);
    let cwd = get("cwd");
    let cwd_text = cwd.as_str().unwrap_or("");
    let mut m = Map::new();
    for k in [
        "session_id",
        "cwd",
        "mission",
        "mission_guess",
        "next",
        "state",
        "started_at",
    ] {
        m.insert(k.to_string(), get(k));
    }
    m.insert(
        "folder".into(),
        json!(folder_name(cwd_text).unwrap_or("session")),
    );
    let ended = if reason == "ended" {
        json!(now)
    } else {
        alt_value(session.get("turn_ended_at"), Some(&json!(now)))
    };
    m.insert("ended_at".into(), ended);
    m.insert("reason".into(), json!(reason));
    if let Some(s) = summary.filter(|s| !s.is_empty()) {
        m.insert("summary".into(), json!(s));
    }
    m.insert("sid".into(), json!(sid));
    m.insert("resume_cmd".into(), json!(resume_cmd(cwd_text, sid)));
    if m.contains_key("summary") {
        m.insert("summary_model".into(), json!(SUMMARY_MODEL));
    }
    let tmp = mine.join(format!("{sid}.json.tmp"));
    std::fs::write(&tmp, format!("{}\n", Value::Object(m)))?;
    std::fs::rename(&tmp, mine.join(format!("{sid}.json")))?;
    render(root, &day)?;
    prune(root, now, Config::load(root).num("logbook_days", 30));
    Ok(())
}

/// A four-line summary of the end of a transcript from a small model, or `None`
/// on any failure. Nothing of the transcript or the answer is ever reported.
pub fn ai_summary(run: Runner, root: &Path, claude: &str, transcript: &Path) -> Option<String> {
    let input = transcript_tail(transcript)?;
    let args = ["-p", "--model", "haiku", "--no-session-persistence", PROMPT];
    let out = run(
        &Spec {
            program: claude,
            args: &args,
            stdin: Some(input.as_bytes()),
            cwd: Some(root),
            env: &[("WATCHKEEPER_CHILD", "1")],
            quiet: false,
        },
        SUMMARY_TIMEOUT,
    )
    .ok()?;
    let lines: Vec<String> = String::from_utf8_lossy(&out)
        .lines()
        .take(4)
        .map(|l| l.chars().take(200).collect())
        .collect();
    let s = lines.join("\n");
    let s = s.trim_end_matches('\n');
    (!s.is_empty()).then(|| s.to_string())
}

/// The text fed to the model: the last 40 message lines of the last 400 transcript
/// lines, at most 12000 bytes, newline-terminated. `None` when there is nothing.
fn transcript_tail(path: &Path) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let cut = len > TAIL_BYTES;
    if cut {
        f.seek(SeekFrom::Start(len - TAIL_BYTES)).ok()?;
    }
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    let all = String::from_utf8_lossy(&buf);
    let mut lines: Vec<&str> = all.split('\n').collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    if cut && !lines.is_empty() {
        lines.remove(0); // a partial line
    }
    let from = lines.len().saturating_sub(400);
    let mut kept: Vec<String> = lines[from..]
        .iter()
        .filter_map(|l| message_line(l))
        .collect();
    kept.drain(..kept.len().saturating_sub(40));
    if kept.is_empty() {
        return None;
    }
    let joined = format!("{}\n", kept.join("\n"));
    let mut start = joined.len().saturating_sub(12000);
    while !joined.is_char_boundary(start) {
        start += 1;
    }
    let body = joined[start..].trim_end_matches('\n');
    (!body.is_empty()).then(|| format!("{body}\n"))
}

/// The text of one transcript line when it is a user or assistant message.
fn message_line(line: &str) -> Option<String> {
    let v: Value = serde_json::from_str(line).ok()?;
    if !matches!(
        v.get("type").and_then(Value::as_str),
        Some("user" | "assistant")
    ) {
        return None;
    }
    let content = v.get("message").and_then(|m| m.get("content"));
    let text = match content {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .filter(|i| i.get("type").and_then(Value::as_str) == Some("text"))
            .map(|i| i.get("text").and_then(Value::as_str).unwrap_or(""))
            .collect::<Vec<_>>()
            .join(" "),
        _ => return None,
    };
    if text.is_empty() {
        return None;
    }
    let collapsed = text
        .split(char::is_whitespace)
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>();
    // jq replaces each whitespace run with one space, keeping edge spaces.
    let lead = text.starts_with(char::is_whitespace);
    let trail = text.ends_with(char::is_whitespace);
    let mut s = String::new();
    if lead {
        s.push(' ');
    }
    s.push_str(&collapsed.join(" "));
    if trail && !collapsed.is_empty() {
        s.push(' ');
    }
    let s: String = s.chars().take(600).collect();
    (!s.is_empty()).then_some(s)
}

/// Parses `Goal:`, `Done:`, `Next:` and `Blocked:` lines.
fn parse_summary(s: &str) -> Value {
    let find = |key: &str| {
        s.lines()
            .find_map(|l| l.strip_prefix(key))
            .map(|v| v.trim().to_string())
            .unwrap_or_default()
    };
    json!({
        "goal": find("Goal:"),
        "done": find("Done:"),
        "next": find("Next:"),
        "blocked": find("Blocked:"),
    })
}

/// The day's entries in the §8 shape, from files written by `logbook.sh` or by `write`.
pub fn entries(root: &Path, day: &str) -> Vec<Value> {
    stored(root, day).iter().map(shape).collect()
}

/// `logbook_search` gives at most this many entries (§3).
pub const SEARCH_MAX: usize = 100;

/// `logbook_search` (§3): entries holding `q` from the last `days` local days,
/// today included, newest first, at most `SEARCH_MAX`. The agent and the
/// terminal app (with no agent) both search through this.
pub fn search_last_days(root: &Path, now: i64, days: i64, q: &str) -> Vec<Value> {
    let from = localtime::local_day(now - (days - 1) * 86_400);
    search(root, &from, &localtime::local_day(now), q, SEARCH_MAX)
}

/// Entries whose folder, mission, next step or summary holds `q` (any case),
/// from the days `from_day..=to_day`: newest day first, newest start first
/// within a day, at most `max`.
pub fn search(root: &Path, from_day: &str, to_day: &str, q: &str, max: usize) -> Vec<Value> {
    let q = q.to_lowercase();
    let holds = |v: Option<&Value>| match v {
        Some(Value::String(s)) => s.to_lowercase().contains(&q),
        Some(Value::Object(o)) => o
            .values()
            .any(|x| x.as_str().is_some_and(|s| s.to_lowercase().contains(&q))),
        _ => false,
    };
    let mut out = Vec::new();
    for day in days(root).iter().rev() {
        if day.as_str() < from_day || day.as_str() > to_day {
            continue;
        }
        for e in stored(root, day).iter().rev() {
            if out.len() >= max {
                return out;
            }
            let entry = shape(e);
            if holds(entry.get("folder"))
                || holds(entry.get("mission"))
                || holds(e.get("next"))
                || holds(e.get("summary"))
            {
                out.push(entry);
            }
        }
    }
    out
}

/// `<root>/logbook/<day>.md`.
pub fn day_path(root: &Path, day: &str) -> PathBuf {
    log_dir(root).join(format!("{day}.md"))
}

/// The newest stored entry of `sid`, by day name.
pub fn latest(root: &Path, sid: &str) -> Option<Value> {
    if !safe_id(sid) {
        return None;
    }
    days(root).iter().rev().find_map(|day| {
        let p = log_dir(root)
            .join("data")
            .join(day)
            .join(format!("{sid}.json"));
        serde_json::from_slice(&std::fs::read(p).ok()?).ok()
    })
}

/// One stored entry in the §8 shape.
fn shape(e: &Value) -> Value {
    let get = |k: &str| e.get(k).cloned().unwrap_or(Value::Null);
    let sid = alt_value(e.get("sid"), e.get("session_id"));
    let cwd = e.get("cwd").and_then(Value::as_str).unwrap_or("");
    let folder = match e.get("folder") {
        Some(Value::String(f)) => f.clone(),
        _ => folder_name(cwd).unwrap_or("session").to_string(),
    };
    let resume = match e.get("resume_cmd") {
        Some(Value::String(r)) => r.clone(),
        _ => resume_cmd(cwd, &tostring(&sid)),
    };
    let mut m = Map::new();
    m.insert("sid".into(), sid);
    m.insert("folder".into(), json!(folder));
    m.insert("cwd".into(), get("cwd"));
    m.insert(
        "mission".into(),
        alt_value(e.get("mission"), e.get("mission_guess")),
    );
    m.insert("state".into(), get("state"));
    m.insert("reason".into(), get("reason"));
    if let Some(next) = e.get("next").filter(|v| v.is_string()) {
        m.insert("next".into(), next.clone());
    }
    m.insert("started_at".into(), get("started_at"));
    m.insert("ended_at".into(), get("ended_at"));
    m.insert("resume_cmd".into(), json!(resume));
    match e.get("summary") {
        Some(Value::String(s)) if !s.is_empty() => {
            m.insert("summary".into(), parse_summary(s));
        }
        Some(o @ Value::Object(_)) => {
            m.insert("summary".into(), o.clone());
        }
        _ => {}
    }
    if let Some(model) = e.get("summary_model").filter(|v| !v.is_null()) {
        m.insert("summary_model".into(), model.clone());
    }
    Value::Object(m)
}

/// The dates that have a folder under `logbook/data/`, sorted.
pub fn days(root: &Path) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(log_dir(root).join("data")) else {
        return Vec::new();
    };
    let mut v: Vec<String> = rd
        .filter_map(Result::ok)
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|d| is_day(d))
        .collect();
    v.sort();
    v
}

/// Removes the data folders and markdown files dated before the local date of
/// `now - keep_days * 86400`, going by the name. Returns how many it removed.
pub fn prune(root: &Path, now: i64, keep_days: u64) -> usize {
    let span = i64::try_from(keep_days.saturating_mul(86400)).unwrap_or(i64::MAX);
    let Ok(cutoff) = day_of(now.saturating_sub(span)) else {
        return 0;
    };
    let dir = log_dir(root);
    let mut n = 0;
    for d in days(root) {
        if d < cutoff && std::fs::remove_dir_all(dir.join("data").join(&d)).is_ok() {
            n += 1;
        }
    }
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.filter_map(Result::ok) {
            let name = e.file_name().into_string().unwrap_or_default();
            let Some(d) = name.strip_suffix(".md") else {
                continue;
            };
            if is_day(d) && d < cutoff.as_str() && std::fs::remove_file(e.path()).is_ok() {
                n += 1;
            }
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proc::RunError;
    use crate::testutil::tempdir;
    use std::cell::RefCell;

    const D1: i64 = 1_764_847_920;
    const D2: i64 = D1 + 2 * 86400;

    fn day(at: i64) -> String {
        day_of(at).unwrap()
    }

    fn session(root: &Path, sid: &str, extra: Value) {
        let mut v = json!({"session_id": sid, "cwd": "/home/u/api", "mission": "fix flaky test",
            "next": "add a lock", "state": "done", "started_at": D1 - 600});
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        std::fs::create_dir_all(root.join("sessions")).unwrap();
        std::fs::write(
            root.join("sessions").join(format!("{sid}.json")),
            v.to_string(),
        )
        .unwrap();
    }

    fn data_path(root: &Path, at: i64, sid: &str) -> PathBuf {
        root.join("logbook/data")
            .join(day(at))
            .join(format!("{sid}.json"))
    }

    #[test]
    fn write_keeps_old_keys_and_adds_new() {
        let d = tempdir();
        session(d.path(), "l-1", json!({"mission_guess": "guess"}));
        write(d.path(), "l-1", "ended", D1, Some("Goal: x")).unwrap();
        let line = std::fs::read_to_string(data_path(d.path(), D1, "l-1")).unwrap();
        assert_eq!(line.matches('\n').count(), 1);
        let v: Value = serde_json::from_str(&line).unwrap();
        let keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            [
                "session_id",
                "cwd",
                "mission",
                "mission_guess",
                "next",
                "state",
                "started_at",
                "folder",
                "ended_at",
                "reason",
                "summary",
                "sid",
                "resume_cmd",
                "summary_model"
            ]
        );
        assert_eq!(v["summary"], "Goal: x");
        assert_eq!(v["summary_model"], "Haiku");
        assert_eq!(v["folder"], "api");
        assert_eq!(v["ended_at"], D1);
        assert_eq!(v["resume_cmd"], "cd '/home/u/api' && claude -r l-1");
        assert!(d
            .path()
            .join("logbook")
            .join(format!("{}.md", day(D1)))
            .exists());
    }

    #[test]
    fn write_without_summary_and_missing_start() {
        let d = tempdir();
        session(
            d.path(),
            "l-3",
            json!({"started_at": null, "turn_ended_at": D1 - 5}),
        );
        write(d.path(), "l-3", "idle", D1, None).unwrap();
        let line = std::fs::read_to_string(data_path(d.path(), D1, "l-3")).unwrap();
        assert_eq!(
            line,
            format!(
                "{{\"session_id\":\"l-3\",\"cwd\":\"/home/u/api\",\"mission\":\"fix flaky test\",\
\"mission_guess\":null,\"next\":\"add a lock\",\"state\":\"done\",\"started_at\":null,\
\"folder\":\"api\",\"ended_at\":{},\"reason\":\"idle\",\"sid\":\"l-3\",\
\"resume_cmd\":\"cd '/home/u/api' && claude -r l-3\"}}\n",
                D1 - 5
            )
        );
        // Unsafe ids and missing session files write nothing.
        write(d.path(), "../x", "ended", D1, None).unwrap();
        write(d.path(), "nope", "ended", D1, None).unwrap();
        assert_eq!(days(d.path()), vec![day(D1)]);
    }

    #[test]
    fn one_entry_per_session() {
        let d = tempdir();
        session(d.path(), "l-1", json!({}));
        write(d.path(), "l-1", "idle", D1, None).unwrap();
        assert!(data_path(d.path(), D1, "l-1").exists());
        write(d.path(), "l-1", "ended", D2, None).unwrap();
        assert!(!data_path(d.path(), D1, "l-1").exists());
        assert!(data_path(d.path(), D2, "l-1").exists());
        assert!(!d
            .path()
            .join("logbook")
            .join(format!("{}.md", day(D1)))
            .exists());
        assert!(d
            .path()
            .join("logbook")
            .join(format!("{}.md", day(D2)))
            .exists());
    }

    #[test]
    fn render_without_times() {
        let d = tempdir();
        let dir = d.path().join("logbook/data/2025-12-04");
        std::fs::create_dir_all(&dir).unwrap();
        let e = json!({"session_id": "r-1", "cwd": "/home/u/api", "mission": "fix flaky test",
            "next": "add a\u{7}lock", "state": "needs-you", "folder": "api", "reason": "idle",
            "summary": "Goal: a\nDone: b"});
        std::fs::write(dir.join("r-1.json"), e.to_string()).unwrap();
        render(d.path(), "2025-12-04").unwrap();
        let md = std::fs::read_to_string(d.path().join("logbook/2025-12-04.md")).unwrap();
        assert_eq!(
            md,
            "# Claude Code logbook · 2025-12-04\n\n\
## ? → ? · api — fix flaky test\n\n\
- **State:** needs-you · **Next:** add a lock · _idle, still open_\n\
- **Folder:** `/home/u/api`\n\
- **Resume:** `cd '/home/u/api' && claude -r r-1`\n\n\
> Goal: a\n> Done: b\n\n"
        );
        std::fs::remove_file(dir.join("r-1.json")).unwrap();
        render(d.path(), "2025-12-04").unwrap();
        assert!(!d.path().join("logbook/2025-12-04.md").exists());
    }

    #[test]
    fn render_sorts_by_start_then_end() {
        let d = tempdir();
        let dir = d.path().join("logbook/data/2025-12-04");
        std::fs::create_dir_all(&dir).unwrap();
        let mk = |sid: &str, s: Value, e: i64| {
            json!({"session_id": sid, "cwd": "/a/b", "state": "done", "folder": "b",
                "started_at": s, "ended_at": e})
        };
        std::fs::write(dir.join("a.json"), mk("a", json!(5000), 9000).to_string()).unwrap();
        std::fs::write(dir.join("b.json"), mk("b", Value::Null, 100).to_string()).unwrap();
        render(d.path(), "2025-12-04").unwrap();
        let md = std::fs::read_to_string(d.path().join("logbook/2025-12-04.md")).unwrap();
        let (b, a) = (
            md.find("claude -r b").unwrap(),
            md.find("claude -r a").unwrap(),
        );
        assert!(b < a);
        assert!(md.contains("untitled session"));
    }

    #[test]
    fn write_refuses_unsafe_sid() {
        let d = tempdir();
        for sid in ["a;rm", "a b"] {
            session(d.path(), sid, json!({}));
            write(d.path(), sid, "ended", D1, None).unwrap();
        }
        assert!(!d.path().join("logbook").exists());
    }

    #[test]
    fn resume_cmd_quotes_unsafe_sid() {
        assert_eq!(
            resume_cmd("/x", "a;rm -rf ~"),
            "cd '/x' && claude -r 'a;rm -rf ~'"
        );
        assert_eq!(resume_cmd("/x", "a'b"), "cd '/x' && claude -r 'a'\\''b'");
        assert_eq!(resume_cmd("/x", "l-1"), "cd '/x' && claude -r l-1");
    }

    #[test]
    fn entries_quotes_computed_resume_for_unsafe_sid() {
        let d = tempdir();
        let dir = d.path().join("logbook/data/2025-12-04");
        std::fs::create_dir_all(&dir).unwrap();
        let e = json!({"session_id": "a b", "cwd": "/x", "state": "done", "folder": "x"});
        std::fs::write(dir.join("a.json"), e.to_string()).unwrap();
        let got = entries(d.path(), "2025-12-04");
        assert_eq!(got[0]["resume_cmd"], "cd '/x' && claude -r 'a b'");
    }

    #[test]
    fn resume_cmd_quotes() {
        assert_eq!(
            resume_cmd("/home/u/it's; rm -rf ~", "l-1"),
            "cd '/home/u/it'\\''s; rm -rf ~' && claude -r l-1"
        );
    }

    type Call = (
        String,
        Vec<String>,
        String,
        Option<PathBuf>,
        Vec<(String, String)>,
        Duration,
    );

    #[test]
    fn ai_summary_runs_claude_like_bash() {
        let d = tempdir();
        let t = d.path().join("transcript.jsonl");
        std::fs::write(
            &t,
            "{\"type\":\"user\",\"message\":{\"content\":\"please fix the flaky test\"}}\n\
{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"Found a race.\"}]}}\n",
        )
        .unwrap();
        let calls: RefCell<Vec<Call>> = RefCell::new(Vec::new());
        let run = |s: &Spec, to: Duration| {
            calls.borrow_mut().push((
                s.program.to_string(),
                s.args.iter().map(|a| a.to_string()).collect(),
                String::from_utf8_lossy(s.stdin.unwrap()).into_owned(),
                s.cwd.map(Path::to_path_buf),
                s.env
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
                to,
            ));
            Ok(("a\nb\nc\nd\ne\n".replace('a', &"a".repeat(250))).into_bytes())
        };
        let got = ai_summary(&run, d.path(), "fake-claude", &t).unwrap();
        let c = calls.borrow();
        assert_eq!(c.len(), 1);
        let (prog, args, stdin, cwd, env, to) = &c[0];
        assert_eq!(prog, "fake-claude");
        assert_eq!(
            args,
            &["-p", "--model", "haiku", "--no-session-persistence", PROMPT]
        );
        assert_eq!(stdin, "please fix the flaky test\nFound a race.\n");
        assert_eq!(cwd.as_deref(), Some(d.path()));
        assert!(env.contains(&("WATCHKEEPER_CHILD".to_string(), "1".to_string())));
        assert_eq!(*to, Duration::from_secs(120));
        assert_eq!(got, format!("{}\nb\nc\nd", "a".repeat(200)));
    }

    #[test]
    fn ai_summary_fails_quietly() {
        let d = tempdir();
        let t = d.path().join("t.jsonl");
        let fail = |_: &Spec, _: Duration| Err(RunError::Failed);
        assert_eq!(ai_summary(&fail, d.path(), "c", &t), None); // no transcript
        std::fs::write(&t, "{\"type\":\"user\",\"message\":{\"content\":\"hi\"}}\n").unwrap();
        assert_eq!(ai_summary(&fail, d.path(), "c", &t), None);
        let empty = |_: &Spec, _: Duration| Ok(b"\n\n".to_vec());
        assert_eq!(ai_summary(&empty, d.path(), "c", &t), None);
        std::fs::write(
            &t,
            "{\"type\":\"system\",\"message\":{\"content\":\"hi\"}}\nnot json\n",
        )
        .unwrap();
        let ok = |_: &Spec, _: Duration| Ok(b"Goal: x\n".to_vec());
        assert_eq!(ai_summary(&ok, d.path(), "c", &t), None); // nothing to summarise
    }

    #[test]
    fn transcript_tail_limits() {
        let d = tempdir();
        let t = d.path().join("t.jsonl");
        let mut s = String::new();
        for i in 0..60 {
            s.push_str(&format!(
                "{{\"type\":\"user\",\"message\":{{\"content\":\"  m{i}  \\n x\\ty \"}}}}\n"
            ));
        }
        std::fs::write(&t, s).unwrap();
        let tail = transcript_tail(&t).unwrap();
        let lines: Vec<&str> = tail.lines().collect();
        assert_eq!(lines.len(), 40);
        assert_eq!(lines[0], " m20 x y ");
        assert_eq!(lines[39], " m59 x y ");
        let long = format!(
            "{{\"type\":\"user\",\"message\":{{\"content\":\"{}\"}}}}\n",
            "é".repeat(700)
        );
        std::fs::write(&t, long.repeat(30)).unwrap();
        let tail = transcript_tail(&t).unwrap();
        assert!(tail.len() <= 12001 && tail.ends_with("é\n"));
        assert!(std::str::from_utf8(tail.as_bytes()).is_ok());
    }

    #[test]
    fn entries_both_shapes() {
        let d = tempdir();
        let dir = d.path().join("logbook/data").join(day(D1));
        std::fs::create_dir_all(&dir).unwrap();
        // As logbook.sh wrote it.
        let old = json!({"session_id": "l-1", "cwd": "/home/u/api", "mission": null,
            "mission_guess": "guess", "next": null, "state": "done", "started_at": D1 - 60,
            "folder": "api", "ended_at": D1, "reason": "ended",
            "summary": "Goal: fix the test\nDone: found the race\nNext: add a lock\nBlocked: nothing"});
        std::fs::write(dir.join("l-1.json"), old.to_string()).unwrap();
        session(
            d.path(),
            "l-2",
            json!({"cwd": "/home/u/site", "started_at": D1 - 30}),
        );
        let s = "Goal: fix the test\nDone: found the race\nNext: add a lock\nBlocked: nothing";
        write(d.path(), "l-2", "ended", D1, Some(s)).unwrap();
        let got = entries(d.path(), &day(D1));
        let sum = json!({"goal": "fix the test", "done": "found the race",
            "next": "add a lock", "blocked": "nothing"});
        assert_eq!(got.len(), 2);
        assert_eq!(got[0]["sid"], "l-1");
        assert_eq!(got[0]["mission"], "guess");
        assert_eq!(got[0]["folder"], "api");
        assert_eq!(got[0]["resume_cmd"], "cd '/home/u/api' && claude -r l-1");
        assert_eq!(got[0]["summary"], sum);
        assert!(got[0].get("summary_model").is_none());
        assert_eq!(got[1]["sid"], "l-2");
        assert_eq!(got[1]["folder"], "site");
        assert_eq!(got[1]["mission"], "fix flaky test");
        assert_eq!(got[1]["summary"], sum);
        assert_eq!(got[1]["summary_model"], "Haiku");
        assert_eq!(got[1]["ended_at"], D1);
        assert_eq!(entries(d.path(), "1999-01-01"), Vec::<Value>::new());
    }

    /// The basic summary shows Goal = mission and Next = next (native plan Part A item 6), so
    /// the op carries `next` when the stored entry has one.
    #[test]
    fn entries_carry_next() {
        let d = tempdir();
        let dir = d.path().join("logbook/data").join(day(D1));
        std::fs::create_dir_all(&dir).unwrap();
        let with = json!({"session_id": "n-1", "cwd": "/x/api", "mission": "fix the test",
            "next": "open the PR", "state": "idle", "started_at": D1 - 60, "ended_at": D1});
        let without = json!({"session_id": "n-2", "cwd": "/x/web", "mission": "m",
            "next": null, "state": "done", "started_at": D1 - 30, "ended_at": D1});
        std::fs::write(dir.join("n-1.json"), with.to_string()).unwrap();
        std::fs::write(dir.join("n-2.json"), without.to_string()).unwrap();
        let got = entries(d.path(), &day(D1));
        let by = |sid: &str| got.iter().find(|e| e["sid"] == sid).cloned().unwrap();
        assert_eq!(by("n-1")["next"], "open the PR");
        assert!(by("n-2").get("next").is_none());
    }

    #[test]
    fn search_last_days_covers_today_and_the_days_before() {
        let d = tempdir();
        let now = 1_796_394_728;
        let day = |back: i64| localtime::local_day(now - back * 86_400);
        for (back, sid) in [(0, "today"), (29, "edge"), (30, "old")] {
            let dir = d.path().join("logbook/data").join(day(back));
            std::fs::create_dir_all(&dir).unwrap();
            let v = json!({"session_id": sid, "cwd": "/x/billing", "folder": "billing",
                "state": "done", "started_at": 10});
            std::fs::write(dir.join(format!("{sid}.json")), v.to_string()).unwrap();
        }
        let sids = |v: Vec<Value>| -> Vec<String> {
            v.iter()
                .map(|e| e["sid"].as_str().unwrap().to_string())
                .collect()
        };
        assert_eq!(
            sids(search_last_days(d.path(), now, 30, "bill")),
            ["today", "edge"]
        );
        assert_eq!(sids(search_last_days(d.path(), now, 1, "bill")), ["today"]);
        assert_eq!(sids(search_last_days(d.path(), now, 31, "bill")).len(), 3);
    }

    #[test]
    fn search_folder_mission_next_summary() {
        let d = tempdir();
        let put = |day: &str, sid: &str, v: Value| {
            let dir = d.path().join("logbook/data").join(day);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(format!("{sid}.json")), v.to_string()).unwrap();
        };
        put(
            "2025-12-03",
            "a",
            json!({"session_id": "a", "cwd": "/x/Billing", "folder": "Billing",
                "state": "done", "started_at": 10}),
        );
        put(
            "2025-12-04",
            "b",
            json!({"session_id": "b", "cwd": "/x/api", "folder": "api", "mission": "fix the bill",
                "state": "done", "started_at": 30}),
        );
        put(
            "2025-12-04",
            "c",
            json!({"session_id": "c", "cwd": "/x/web", "folder": "web", "next": "BILL them",
                "state": "done", "started_at": 40}),
        );
        put(
            "2025-12-04",
            "e",
            json!({"session_id": "e", "cwd": "/x/web", "folder": "web",
                "summary": "Goal: a\nDone: the billing page", "state": "done", "started_at": 20}),
        );
        put(
            "2025-12-05",
            "f",
            json!({"session_id": "f", "cwd": "/x/bill", "state": "done", "started_at": 50}),
        );
        let sids = |v: Vec<Value>| -> Vec<String> {
            v.iter()
                .map(|e| e["sid"].as_str().unwrap().to_string())
                .collect()
        };
        // Newest day first, and newest start first within a day.
        assert_eq!(
            sids(search(d.path(), "2025-12-03", "2025-12-04", "bill", 100)),
            ["c", "b", "e", "a"]
        );
        assert_eq!(
            sids(search(d.path(), "2025-12-03", "2025-12-04", "bill", 2)),
            ["c", "b"]
        );
        assert_eq!(
            sids(search(d.path(), "2025-12-04", "2025-12-05", "BILL", 100)),
            ["f", "c", "b", "e"]
        );
        assert!(search(d.path(), "2025-12-03", "2025-12-05", "nothing", 100).is_empty());
        // The §8 shape, as `entries` gives it.
        let got = search(d.path(), "2025-12-04", "2025-12-04", "billing", 100);
        assert_eq!(got, [entries(d.path(), "2025-12-04")[0].clone()]);
    }

    #[test]
    fn prune_by_name_date() {
        let d = tempdir();
        let lb = d.path().join("logbook");
        for day in ["2025-10-01", "2025-11-04", "2025-11-30", "2025-12-04"] {
            std::fs::create_dir_all(lb.join("data").join(day)).unwrap();
            std::fs::write(lb.join(format!("{day}.md")), "x").unwrap();
        }
        std::fs::create_dir_all(lb.join("data/notes")).unwrap();
        std::fs::write(lb.join("notes.md"), "x").unwrap();
        // Local noon of 2025-12-05, so 30 days back is 2025-11-05 in any zone.
        let now = (0..48)
            .map(|h| 1_764_900_000 + h * 3600)
            .find(|&t| day(t) == "2025-12-05" && localtime::local(t).unwrap().hour == 12)
            .unwrap();
        assert_eq!(prune(d.path(), now, 30), 4);
        assert_eq!(days(d.path()), ["2025-11-30", "2025-12-04"]);
        assert!(!lb.join("2025-11-04.md").exists());
        assert!(lb.join("2025-11-30.md").exists());
        assert!(lb.join("notes.md").exists());
        assert!(lb.join("data/notes").exists());
    }
}
