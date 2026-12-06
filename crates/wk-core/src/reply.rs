//! Opt-in (`reply=1`) reply text and permission answer injection into supported
//! terminals (`tmux`, `iTerm2`, `WezTerm`, `kitty`) plus `.claude/settings.local.json`
//! rule persistence for `always_allow`.

use crate::jump::{self, Host, Target};
use crate::proc::{RunError, Runner, Spec};
use crate::sessions::List;
use serde_json::{json, Map, Value};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

pub const RULE_FILE: &str = ".claude/settings.local.json";
const MAX_REPLY_BYTES: usize = 4096;
const TOOL_TIMEOUT: Duration = Duration::from_secs(3);
const OSASCRIPT_TIMEOUT: Duration = Duration::from_secs(10);

const ITERM_WRITE_SCRIPT: [&str; 22] = [
    "on run argv",
    "set want to item 1 of argv",
    "set txt to item 2 of argv",
    "if application id \"com.googlecode.iterm2\" is not running then return \"gone\"",
    "try",
    "tell application id \"com.googlecode.iterm2\"",
    "repeat with w in windows",
    "repeat with t in tabs of w",
    "repeat with s in sessions of t",
    "if (unique id of s) is want then",
    "tell s to write text txt",
    "return \"ok\"",
    "end if",
    "end repeat",
    "end repeat",
    "end repeat",
    "end tell",
    "on error number n",
    "if n is -1743 then return \"denied\"",
    "return \"failed\"",
    "end try",
    "return \"gone\"",
    // Wait: end run appended below
];

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Tmux,
    Iterm2,
    Wezterm,
    Kitty,
}

impl Method {
    pub fn word(self) -> &'static str {
        match self {
            Method::Tmux => "tmux",
            Method::Iterm2 => "iterm2",
            Method::Wezterm => "wezterm",
            Method::Kitty => "kitty",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyError {
    BadRequest,
    Unsupported,
    Gone,
    Denied,
    Failed,
}

impl ReplyError {
    pub fn word(self) -> &'static str {
        match self {
            ReplyError::BadRequest => "bad_request",
            ReplyError::Unsupported => "unsupported",
            ReplyError::Gone => "gone",
            ReplyError::Denied => "denied",
            ReplyError::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    AllowOnce,
    AlwaysAllow,
    Deny,
}

impl Choice {
    pub fn parse(s: &str) -> Option<Choice> {
        match s {
            "allow_once" => Some(Choice::AllowOnce),
            "always_allow" => Some(Choice::AlwaysAllow),
            "deny" => Some(Choice::Deny),
            _ => None,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Choice::AllowOnce => "allow_once",
            Choice::AlwaysAllow => "always_allow",
            Choice::Deny => "deny",
        }
    }
}

/// Pure reply/answer capability per `IMPLEMENTATION.md` M9 spike:
/// tmux, iTerm2 (macOS), WezTerm, and kitty (with `listen_on`).
pub fn method(t: &Target, h: &Host) -> Option<Method> {
    if t.tmux_pane.is_some() {
        return h.has("tmux").then_some(Method::Tmux);
    }
    if t.program.as_deref() == Some("iTerm.app")
        && t.iterm_id.is_some()
        && h.mac
        && h.has("osascript")
    {
        return Some(Method::Iterm2);
    }
    if t.program.as_deref() == Some("wezterm") && t.wezterm_pane.is_some() && h.has("wezterm") {
        return Some(Method::Wezterm);
    }
    if t.program.as_deref() == Some("kitty")
        && t.kitty_window.is_some()
        && t.kitty_listen_on.is_some()
        && h.has("kitty")
    {
        return Some(Method::Kitty);
    }
    None
}

/// Sets `reply_capable` and `answer_capable` on every live waiting session when `enabled` (`reply=1`).
pub fn fill(list: &mut List, h: &Host, enabled: bool) {
    for s in &mut list.sessions {
        let cap = enabled
            && s.has_file
            && !s.ended
            && s.target.as_ref().and_then(|t| method(t, h)).is_some();
        s.reply_capable = cap;
        s.answer_capable = cap;
    }
}

/// Normalizes and bounds reply or deny reason text (<= 4096 bytes, no NUL/C0 except `\n`).
pub fn sanitize_reply(text: &str) -> Result<String, ReplyError> {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let trimmed = normalized.trim_end_matches('\n');
    if trimmed.trim().is_empty() || trimmed.len() > MAX_REPLY_BYTES {
        return Err(ReplyError::BadRequest);
    }
    let clean: String = trimmed
        .chars()
        .filter(|&c| c == '\n' || (!c.is_control() && c != '\0'))
        .collect();
    if clean.trim().is_empty() {
        return Err(ReplyError::BadRequest);
    }
    Ok(clean)
}

/// Computes Claude Code `permissions.allow` rule from `(tool, input)`.
/// e.g. `("Bash", "npm run migrate -- --env=staging")` -> `Some("Bash(npm run migrate:*)")`.
pub fn always_rule(tool: &str, input: &str) -> Option<String> {
    let tool = tool.trim();
    if tool.is_empty()
        || !tool
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return None;
    }
    if tool != "Bash" {
        return Some(format!("{tool}(*)"));
    }
    let cleaned: String = input
        .chars()
        .filter(|c| !c.is_control() && *c != '(' && *c != ')')
        .collect();
    let mut prefix = Vec::new();
    for tok in cleaned.split_whitespace() {
        if tok.starts_with('-')
            || tok.contains('*')
            || matches!(tok, "&&" | "||" | "|" | ";" | ">" | "<" | "&")
        {
            break;
        }
        prefix.push(tok);
        if prefix.len() == 4 {
            break;
        }
    }
    if prefix.is_empty() {
        Some("Bash(*)".to_string())
    } else {
        Some(format!("Bash({}:*)", prefix.join(" ")))
    }
}

/// Atomically adds `rule` to `<cwd>/.claude/settings.local.json` under `permissions.allow`.
pub fn write_always_allow_rule(cwd: &Path, rule: &str) -> Result<(), String> {
    if !cwd.is_absolute() || !cwd.is_dir() {
        return Err("missing project directory".into());
    }
    let rel_dir = cwd.join(".claude");
    std::fs::create_dir_all(&rel_dir).map_err(|e| format!("can't create .claude: {e}"))?;
    let target = cwd.join(RULE_FILE);
    let mut doc = match std::fs::read(&target) {
        Ok(b) => match serde_json::from_slice::<Value>(&b) {
            Ok(Value::Object(m)) => m,
            _ => Map::new(),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Map::new(),
        Err(e) => return Err(format!("can't read {RULE_FILE}: {e}")),
    };

    let mut perms = match doc.remove("permissions") {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    };
    let mut allow = match perms.remove("allow") {
        Some(Value::Array(a)) => a,
        _ => Vec::new(),
    };
    if !allow.iter().any(|v| v.as_str() == Some(rule)) {
        allow.push(Value::String(rule.to_string()));
    }
    perms.insert("allow".into(), Value::Array(allow));
    doc.insert("permissions".into(), Value::Object(perms));

    let body = format!(
        "{}\n",
        serde_json::to_string_pretty(&Value::Object(doc)).unwrap_or_else(|_| json!({}).to_string())
    );
    let n = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = rel_dir.join(format!(".settings.local.json.{}.{n}", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let res = (|| {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o644)
            .open(&tmp)?;
        f.write_all(body.as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, &target)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res.map_err(|e| format!("can't write {RULE_FILE}: {e}"))
}

fn tmux_call(run: Runner, socket: Option<&str>, rest: &[&str]) -> Result<Vec<u8>, RunError> {
    let mut args = Vec::with_capacity(rest.len() + 2);
    if let Some(s) = socket {
        args.push("-S");
        args.push(s);
    }
    args.extend_from_slice(rest);
    run(
        &Spec {
            program: "tmux",
            args: &args,
            stdin: None,
            cwd: None,
            env: &[],
            quiet: false,
        },
        TOOL_TIMEOUT,
    )
}

fn send_tmux(run: Runner, t: &Target, text: &str) -> Result<Method, ReplyError> {
    let pane = t.tmux_pane.as_deref().ok_or(ReplyError::Failed)?;
    let sock = t.tmux_socket.as_deref();
    match tmux_call(
        run,
        sock,
        &["display-message", "-p", "-t", pane, "#{pane_tty}"],
    ) {
        Ok(out) => {
            if let Some(want) = t.tty.as_deref() {
                if String::from_utf8_lossy(&out).trim() != want {
                    return Err(ReplyError::Gone);
                }
            }
        }
        Err(RunError::Failed) => return Err(ReplyError::Gone),
        Err(RunError::NotFound | RunError::TimedOut) => return Err(ReplyError::Failed),
    }
    tmux_call(run, sock, &["send-keys", "-t", pane, "-l", "--", text])
        .map_err(|_| ReplyError::Failed)?;
    tmux_call(run, sock, &["send-keys", "-t", pane, "Enter"]).map_err(|_| ReplyError::Failed)?;
    Ok(Method::Tmux)
}

fn send_iterm(run: Runner, t: &Target, text: &str) -> Result<Method, ReplyError> {
    let id = t.iterm_id.as_deref().ok_or(ReplyError::Failed)?;
    let mut args = Vec::with_capacity((ITERM_WRITE_SCRIPT.len() + 1) * 2 + 2);
    for line in ITERM_WRITE_SCRIPT {
        args.push("-e");
        args.push(line);
    }
    args.push("-e");
    args.push("end run");
    args.push(id);
    args.push(text);
    let out = run(
        &Spec {
            program: "osascript",
            args: &args,
            stdin: None,
            cwd: None,
            env: &[],
            quiet: false,
        },
        OSASCRIPT_TIMEOUT,
    )
    .map_err(|_| ReplyError::Failed)?;
    match String::from_utf8_lossy(&out).trim() {
        "ok" => Ok(Method::Iterm2),
        "gone" => Err(ReplyError::Gone),
        "denied" => Err(ReplyError::Denied),
        _ => Err(ReplyError::Failed),
    }
}

fn send_wezterm(run: Runner, t: &Target, text: &str) -> Result<Method, ReplyError> {
    let pane = t.wezterm_pane.as_deref().ok_or(ReplyError::Failed)?;
    let payload = format!("{text}\r");
    run(
        &Spec {
            program: "wezterm",
            args: &["cli", "send-text", "--pane-id", pane, "--no-paste"],
            stdin: Some(payload.as_bytes()),
            cwd: None,
            env: &[],
            quiet: false,
        },
        TOOL_TIMEOUT,
    )
    .map_err(|_| ReplyError::Failed)?;
    Ok(Method::Wezterm)
}

fn send_kitty(run: Runner, t: &Target, text: &str) -> Result<Method, ReplyError> {
    let win = t.kitty_window.as_deref().ok_or(ReplyError::Failed)?;
    let sock = t.kitty_listen_on.as_deref().ok_or(ReplyError::Failed)?;
    let matcher = format!("id:{win}");
    let payload = format!("{text}\r");
    run(
        &Spec {
            program: "kitty",
            args: &[
                "@",
                "--to",
                sock,
                "send-text",
                "--match",
                &matcher,
                "--stdin",
            ],
            stdin: Some(payload.as_bytes()),
            cwd: None,
            env: &[],
            quiet: false,
        },
        TOOL_TIMEOUT,
    )
    .map_err(|_| ReplyError::Failed)?;
    Ok(Method::Kitty)
}

/// Sends sanitized reply text to a session's terminal.
pub fn send_reply(run: Runner, h: &Host, t: &Target, text: &str) -> Result<Method, ReplyError> {
    let m = method(t, h).ok_or(ReplyError::Unsupported)?;
    let clean = sanitize_reply(text)?;
    match m {
        Method::Tmux => send_tmux(run, t, &clean),
        Method::Iterm2 => send_iterm(run, t, &clean),
        Method::Wezterm => send_wezterm(run, t, &clean),
        Method::Kitty => send_kitty(run, t, &clean),
    }
}

/// Answers an active Claude Code permission prompt (and writes `.claude/settings.local.json` for `AlwaysAllow`).
pub fn send_answer(
    run: Runner,
    h: &Host,
    t: &Target,
    cwd: Option<&Path>,
    choice: Choice,
    rule: Option<&str>,
    reason: Option<&str>,
) -> Result<Method, ReplyError> {
    let m = method(t, h).ok_or(ReplyError::Unsupported)?;
    let inject = |payload: &str| match m {
        Method::Tmux => send_tmux(run, t, payload),
        Method::Iterm2 => send_iterm(run, t, payload),
        Method::Wezterm => send_wezterm(run, t, payload),
        Method::Kitty => send_kitty(run, t, payload),
    };
    match choice {
        Choice::AllowOnce => inject("1"),
        Choice::AlwaysAllow => {
            let dir = cwd.ok_or(ReplyError::Failed)?;
            let r = rule.ok_or(ReplyError::Failed)?;
            write_always_allow_rule(dir, r).map_err(|_| ReplyError::Failed)?;
            inject("1")
        }
        Choice::Deny => {
            inject("3")?;
            if let Some(why) = reason.filter(|s| !s.trim().is_empty()) {
                let clean = sanitize_reply(why)?;
                inject(&clean)?;
            }
            Ok(m)
        }
    }
}

/// Helper for converting `jump::Target` from a session JSON map cleanly.
pub fn target_from_file(file: &Map<String, Value>) -> Target {
    file.get("terminal")
        .and_then(Value::as_object)
        .map(jump::Target::from_terminal)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{tempdir, Rec};

    fn host_all(mac: bool) -> Host {
        Host {
            mac,
            found: vec!["tmux", "osascript", "wezterm", "kitty"],
            wayland: false,
            display: false,
        }
    }

    #[test]
    fn method_supports_only_safe_literal_terminals() {
        let t = Target {
            tmux_pane: Some("%12".into()),
            ..Target::default()
        };
        assert_eq!(method(&t, &host_all(false)), Some(Method::Tmux));

        let it = Target {
            program: Some("iTerm.app".into()),
            iterm_id: Some("uuid-1".into()),
            ..Target::default()
        };
        assert_eq!(method(&it, &host_all(true)), Some(Method::Iterm2));
        assert_eq!(method(&it, &host_all(false)), None);

        let wt = Target {
            program: Some("wezterm".into()),
            wezterm_pane: Some("3".into()),
            ..Target::default()
        };
        assert_eq!(method(&wt, &host_all(false)), Some(Method::Wezterm));

        let mut kt = Target {
            program: Some("kitty".into()),
            kitty_window: Some("1".into()),
            kitty_listen_on: Some("unix:/tmp/k".into()),
            ..Target::default()
        };
        assert_eq!(method(&kt, &host_all(false)), Some(Method::Kitty));
        kt.kitty_listen_on = None;
        assert_eq!(method(&kt, &host_all(false)), None);

        // Unsupported terminals: Terminal.app, Ghostty, VS Code
        for prog in ["Apple_Terminal", "ghostty", "vscode"] {
            let u = Target {
                program: Some(prog.into()),
                tty: Some("/dev/ttys004".into()),
                ..Target::default()
            };
            assert_eq!(method(&u, &host_all(true)), None, "{prog}");
        }
    }

    #[test]
    fn sanitize_and_always_rule_behave_safely() {
        assert_eq!(sanitize_reply("yes\r\n").unwrap(), "yes");
        assert_eq!(sanitize_reply("a\u{0007}b\nline2").unwrap(), "ab\nline2");
        assert_eq!(sanitize_reply("   \n").unwrap_err(), ReplyError::BadRequest);
        assert_eq!(
            sanitize_reply(&"x".repeat(4097)).unwrap_err(),
            ReplyError::BadRequest
        );

        assert_eq!(
            always_rule("Bash", "npm run migrate -- --env=staging").as_deref(),
            Some("Bash(npm run migrate:*)")
        );
        assert_eq!(
            always_rule("Bash", "git status | grep foo").as_deref(),
            Some("Bash(git status:*)")
        );
        assert_eq!(
            always_rule("Write", "/tmp/foo").as_deref(),
            Some("Write(*)")
        );
        assert_eq!(always_rule("bad;tool", "x"), None);
    }

    #[test]
    fn adapters_send_literal_payloads() {
        let rec = Rec::new(|prog, args| {
            if prog == "osascript" {
                Ok(b"ok\n".to_vec())
            } else if prog == "tmux" && args.contains(&"display-message") {
                Ok(b"/dev/ttys001\n".to_vec())
            } else {
                Ok(Vec::new())
            }
        });
        let run = |s: &Spec, d| rec.run(s, d);
        let h = host_all(true);

        let tmux = Target {
            tmux_pane: Some("%4".into()),
            tty: Some("/dev/ttys001".into()),
            ..Target::default()
        };
        assert_eq!(
            send_reply(&run, &h, &tmux, "ship it").unwrap(),
            Method::Tmux
        );

        let iterm = Target {
            program: Some("iTerm.app".into()),
            iterm_id: Some("S-1".into()),
            ..Target::default()
        };
        assert_eq!(
            send_reply(&run, &h, &iterm, "use v2").unwrap(),
            Method::Iterm2
        );

        let wt = Target {
            program: Some("wezterm".into()),
            wezterm_pane: Some("9".into()),
            ..Target::default()
        };
        assert_eq!(
            send_reply(&run, &h, &wt, "continue").unwrap(),
            Method::Wezterm
        );

        let kt = Target {
            program: Some("kitty".into()),
            kitty_window: Some("7".into()),
            kitty_listen_on: Some("unix:/tmp/kitty".into()),
            ..Target::default()
        };
        assert_eq!(send_reply(&run, &h, &kt, "ok").unwrap(), Method::Kitty);

        let calls = rec.calls.borrow();
        assert_eq!(calls[0].0, "tmux");
        assert!(calls[1].1.contains(&"-l".to_string()));
        assert_eq!(calls[2].1.last().map(String::as_str), Some("Enter"));
        assert_eq!(calls[3].0, "osascript");
        assert_eq!(calls[3].1.last().map(String::as_str), Some("use v2"));
        assert_eq!(calls[4].0, "wezterm");
        assert_eq!(calls[4].2.as_deref(), Some(b"continue\r".as_slice()));
        assert_eq!(calls[5].0, "kitty");
        assert_eq!(calls[5].2.as_deref(), Some(b"ok\r".as_slice()));
    }

    #[test]
    fn write_always_allow_rule_preserves_existing_keys_and_deduplicates() {
        let d = tempdir();
        let dot = d.path().join(".claude");
        std::fs::create_dir_all(&dot).unwrap();
        std::fs::write(
            dot.join("settings.local.json"),
            r#"{"env":{"FOO":"1"},"permissions":{"deny":["Bash(rm:*)"]}}"#,
        )
        .unwrap();

        write_always_allow_rule(d.path(), "Bash(npm run migrate:*)").unwrap();
        write_always_allow_rule(d.path(), "Bash(npm run migrate:*)").unwrap();
        let val: Value = serde_json::from_str(
            &std::fs::read_to_string(dot.join("settings.local.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(val["env"]["FOO"], "1");
        assert_eq!(val["permissions"]["deny"], json!(["Bash(rm:*)"]));
        assert_eq!(
            val["permissions"]["allow"],
            json!(["Bash(npm run migrate:*)"])
        );
    }
}
