//! `watchkeeper hook <Event>`: port of `scripts/watchkeeper.sh`. Never fails the caller.

use serde_json::{json, Map, Value};
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;
use wk_core::proc::{self, RunError};
use wk_core::{client, config::Config, events, hook, paths, terminal};

const PROBE: Duration = Duration::from_millis(250);
/// The outer bound on the handoff to the agent: connect, write and read
/// together. The hook waits `POKE_WAIT`, which is shorter, so the timer
/// leeway macOS gives a newly started process stays inside it.
pub const POKE_BUDGET: Duration = Duration::from_millis(50);
/// How long the hook waits for the agent's answer (ruling R2-31).
pub const POKE_WAIT: Duration = Duration::from_millis(35);
const _: () = assert!(POKE_WAIT.as_millis() < POKE_BUDGET.as_millis());
const MAX_STDIN: u64 = 16 << 20;
const FOOTER_RULE: &str = include_str!("footer_rule.txt");
const BLOCK: &str = "{\"decision\":\"block\",\"reason\":\"Add the session status footer line (⟦mission: …⟧ ⟦state: …⟧ ⟦next: …⟧) and nothing else.\"}\n";

fn env_nonempty(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.is_empty())
}

fn drain() {
    let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
}

/// Bash: grep -lq '"reason": *"permission"' sessions/*.json
fn has_permission_wait(dir: &Path) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return false;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("json") {
            continue;
        }
        let Ok(text) = std::fs::read(&p) else {
            continue;
        };
        if contains_permission(&text) {
            return true;
        }
    }
    false
}

fn contains_permission(text: &[u8]) -> bool {
    const KEY: &[u8] = b"\"reason\":";
    const VAL: &[u8] = b"\"permission\"";
    let mut i = 0;
    while i + KEY.len() <= text.len() {
        if &text[i..i + KEY.len()] == KEY {
            let mut j = i + KEY.len();
            while j < text.len() && text[j] == b' ' {
                j += 1;
            }
            if text[j..].starts_with(VAL) {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn read_input() -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    std::io::stdin()
        .lock()
        .take(MAX_STDIN + 1)
        .read_to_end(&mut buf)
        .ok()?;
    if buf.len() as u64 > MAX_STDIN {
        drain();
        return None;
    }
    Some(buf)
}

fn find_tty() -> Option<String> {
    let mut pid = unsafe { libc::getppid() } as i64;
    for _ in 0..3 {
        if pid <= 1 {
            break;
        }
        let args = ["-o", "tty=,ppid=", "-p", &pid.to_string()];
        let out = match proc::run("/bin/ps", &args, PROBE) {
            Err(RunError::NotFound) => proc::run("/usr/bin/ps", &args, PROBE),
            r => r,
        }
        .ok()?;
        let out = String::from_utf8_lossy(&out);
        let mut it = out.split_whitespace();
        let tty = it.next().unwrap_or("");
        if !tty.is_empty() && tty != "??" && tty != "?" {
            return Some(format!("/dev/{tty}"));
        }
        pid = it.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    }
    None
}

fn terminal_value() -> Map<String, Value> {
    let mut m = terminal::terminal_info(&|k| std::env::var(k).ok(), find_tty());
    if env_nonempty("TMUX").is_some() {
        if let Some(pane) = env_nonempty("TMUX_PANE") {
            let args = ["display-message", "-p", "-t", &pane, "#S:#I"];
            if let Ok(out) = proc::run("tmux", &args, PROBE) {
                let out = String::from_utf8_lossy(&out);
                let l = out.trim();
                if !l.is_empty() {
                    m.insert("label".into(), Value::String(format!("tmux {l}")));
                }
            }
        }
    }
    m
}

fn str_of<'a>(m: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
    m.get(k).and_then(Value::as_str)
}

/// jq `//` truthiness: only null and false are replaced by the default.
fn truthy_non_string(v: Option<&Value>) -> bool {
    !matches!(
        v,
        None | Some(Value::Null | Value::Bool(false) | Value::String(_))
    )
}

/// Where the bash hook's jq program fails (and so writes nothing): `test` on a
/// non-string Notification `message` (only reached when the type is not
/// permission_prompt), and `scan` on a non-string Stop `last_assistant_message`.
fn jq_would_error(event: &str, input: &Value) -> bool {
    match event {
        "Notification" => {
            input.get("notification_type").and_then(Value::as_str) != Some("permission_prompt")
                && truthy_non_string(input.get("message"))
        }
        "Stop" => truthy_non_string(input.get("last_assistant_message")),
        _ => false,
    }
}

pub fn run(event: &str) -> i32 {
    let _ = run_inner(event);
    0
}

fn run_inner(event: &str) -> Option<()> {
    if env_nonempty("WATCHKEEPER_CHILD").is_some() {
        drain();
        return None;
    }
    if env_nonempty("WATCHKEEPER_DIR").is_none() && env_nonempty("HOME").is_none() {
        drain(); // never fall back to a relative path
        return None;
    }
    let root = paths::root();
    let dir = root.join("sessions");
    if event == "PostToolUse" && !has_permission_wait(&dir) {
        drain();
        return None;
    }
    let raw = read_input()?;
    let input: Value = serde_json::from_slice(&raw).ok()?;
    drop(raw);
    let sid = input.as_object()?.get("session_id")?.as_str()?.to_string();
    if !hook::safe_sid(&sid) || jq_would_error(event, &input) {
        return None;
    }
    std::fs::create_dir_all(&dir).ok()?;
    let f = dir.join(format!("{sid}.json"));
    let old: Map<String, Value> = match std::fs::read(&f) {
        Ok(b) if !b.iter().all(u8::is_ascii_whitespace) => match serde_json::from_slice(&b) {
            Ok(Value::Object(m)) => m,
            _ => return None,
        },
        _ => Map::new(),
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let mut new = hook::apply(&old, &input, event, now);
    let entry = env_nonempty("CLAUDE_CODE_ENTRYPOINT").unwrap_or_else(|| "cli".into());
    let forced = env_nonempty("WATCHKEEPER_FORCE").is_some();
    let sdk = entry.starts_with("sdk");
    // `apply` starts from the old file, so the mark is set or removed here.
    if sdk && !forced {
        new.insert("sdk".into(), Value::Bool(true));
    } else {
        new.remove("sdk");
    }
    if event == "SessionStart" {
        let t = terminal_value();
        if !t.is_empty() {
            new.insert("terminal".into(), Value::Object(t));
        }
    }
    let new_json = serde_json::to_string(&new).ok()?;
    let tmp = dir.join(format!("{sid}.json.{}", std::process::id()));
    let wrote =
        std::fs::write(&tmp, format!("{new_json}\n")).and_then(|_| std::fs::rename(&tmp, &f));
    if wrote.is_err() {
        let _ = std::fs::remove_file(&tmp);
        return None;
    }

    if new.get("state").and_then(Value::as_str) != str_of(&old, "state") {
        let mut fields = Map::new();
        fields.insert("sid".into(), Value::String(sid.clone()));
        fields.insert(
            "state".into(),
            new.get("state").cloned().unwrap_or(Value::Null),
        );
        fields.insert(
            "reason".into(),
            Value::String(str_of(&new, "reason").unwrap_or("").to_string()),
        );
        let _ = events::append(&root, now, "state", fields);
    }
    if event == "SessionEnd" {
        let _ = std::fs::remove_file(paths::mute_path(&root, &sid));
    }

    // A change goes to the running agent; without an `ok` from it in time,
    // `dispatch.sh` sets its timers as before.
    if matches!(event, "Stop" | "Notification" | "SessionEnd") && (!sdk || forced) {
        let old_json = serde_json::to_string(&old).ok()?;
        if new_json != old_json && !poke(&root, &sid, event) {
            if let Some(scripts) = env_nonempty("WATCHKEEPER_SCRIPTS") {
                let _ = Command::new("/bin/bash")
                    .arg(Path::new(&scripts).join("dispatch.sh"))
                    .args(["schedule", &sid, event])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
    }

    let mut out = String::new();
    match event {
        "SessionStart" => {
            let _ = std::fs::remove_file(root.join("disabled"));
            prune_old(&dir);
            // The agent's dedup reads events up to 8 days back.
            let keep = Config::load(&root).num("logbook_days", 30).max(8);
            events::prune(&root, now, keep);
            if !sdk || forced {
                out.push_str(FOOTER_RULE);
            }
        }
        "Stop" => {
            let enforce = env_nonempty("WATCHKEEPER_ENFORCE")
                .or_else(|| {
                    Config::load(&root)
                        .get("enforce_footer")
                        .map(str::to_string)
                })
                .unwrap_or_default();
            let msg = input
                .get("last_assistant_message")
                .and_then(Value::as_str)
                .unwrap_or("");
            if !enforce.is_empty()
                && enforce != "0"
                && input.get("stop_hook_active") != Some(&Value::Bool(true))
                && !["⟦mission:", "⟦state:", "⟦next:"]
                    .iter()
                    .any(|k| msg.contains(k))
            {
                out.push_str(BLOCK);
            }
        }
        _ => {}
    }
    if !out.is_empty() {
        let mut so = std::io::stdout().lock();
        let _ = so.write_all(out.as_bytes());
        let _ = so.flush();
    }
    Some(())
}

/// Hands the change to the agent: true only when it answers `ok: true`
/// within `POKE_WAIT`. Anything else (no agent, a dead socket, a hung
/// agent, another answer) leaves the change to `dispatch.sh`.
fn poke(root: &Path, sid: &str, event: &str) -> bool {
    let req = json!({"op": "changed", "id": 1, "sid": sid, "event": event});
    client::request(root, &req, POKE_WAIT).is_some_and(|r| r.get("ok") == Some(&Value::Bool(true)))
}

/// Bash `find -name '*.json' -mtime +7 -delete`: age of 8 days or more.
fn prune_old(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let limit = Duration::from_secs((wk_core::sessions::SESSION_FILE_DAYS + 1) * 86400);
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("json") {
            continue;
        }
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age >= limit);
        if old {
            let _ = std::fs::remove_file(&p);
        }
    }
}
