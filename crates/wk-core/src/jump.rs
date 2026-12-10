//! Terminal jump capabilities, target validation, and host probing.
//! Spec: `docs/build/IMPLEMENTATION.md` §6 and `docs/build/spec/states-and-data.md` §3–4.

use crate::client::SOCK_MAX;
use crate::copy;
use crate::fmt;
use crate::proc::{RunError, Runner, Spec};
use crate::sessions::{List, Session};
use serde_json::{Map, Value};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const TOOL_TIMEOUT: Duration = Duration::from_secs(3);
pub const OSASCRIPT_TIMEOUT: Duration = Duration::from_secs(10);
pub const COPY_TIMEOUT: Duration = Duration::from_secs(2);

/// The loop variables are index references that AppleScript resolves again
/// on every use, so a window that moves between two Apple events would make
/// them name another window. Each window is taken by id first, and every
/// select names `window id wid`; the session is selected by its unique id, so
/// a move gives an error (`failed`), never another session.
pub const ITERM_SCRIPT: [&str; 28] = [
    "on run argv",
    "set want to item 1 of argv",
    "if application id \"com.googlecode.iterm2\" is not running then return \"gone\"",
    "try",
    "tell application id \"com.googlecode.iterm2\"",
    "repeat with w in windows",
    "set wid to id of w",
    "set ti to 0",
    "repeat with t in tabs of window id wid",
    "set ti to ti + 1",
    "repeat with s in sessions of t",
    "if (unique id of s) is want then",
    "tell (first session of tab ti of window id wid whose unique id is want) to select",
    "tell tab ti of window id wid to select",
    "select window id wid",
    "activate",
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
    "end run",
];

/// The same hardening as `ITERM_SCRIPT`: the window by id, the tab by its tty.
/// A window without tabs, such as Settings, is skipped.
pub const TERMINAL_SCRIPT: [&str; 29] = [
    "on run argv",
    "set want to item 1 of argv",
    "if application id \"com.apple.Terminal\" is not running then return \"gone\"",
    "try",
    "tell application id \"com.apple.Terminal\"",
    "repeat with w in windows",
    "set ts to {}",
    "try",
    "set wid to id of w",
    "set ts to tabs of window id wid",
    "on error number n",
    "if n is -1743 then error number n",
    "end try",
    "repeat with t in ts",
    "if (tty of t) is want then",
    "set selected of (first tab of window id wid whose tty is want) to true",
    "set index of window id wid to 1",
    "activate",
    "return \"ok\"",
    "end if",
    "end repeat",
    "end repeat",
    "end tell",
    "on error number n",
    "if n is -1743 then return \"denied\"",
    "return \"failed\"",
    "end try",
    "return \"gone\"",
    "end run",
];

#[derive(Debug, PartialEq)]
pub enum Jumped {
    Focused(Method),
    Fallback {
        app: Option<&'static str>,
        front: bool,
        command: Option<String>,
        copied: bool,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum JumpError {
    Unsupported,
    Gone,
    Denied,
    Detached,
    Failed,
}

impl JumpError {
    pub fn word(self) -> &'static str {
        match self {
            JumpError::Unsupported => "unsupported",
            JumpError::Gone => "gone",
            JumpError::Denied => "denied",
            JumpError::Detached => "detached",
            JumpError::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Tmux,
    Iterm2,
    Terminal,
    Wezterm,
    Kitty,
}

impl Method {
    pub fn word(self) -> &'static str {
        match self {
            Method::Tmux => "tmux",
            Method::Iterm2 => "iterm2",
            Method::Terminal => "terminal",
            Method::Wezterm => "wezterm",
            Method::Kitty => "kitty",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Method::Tmux => "tmux",
            Method::Iterm2 => "iTerm2",
            Method::Terminal => "Terminal",
            Method::Wezterm => "WezTerm",
            Method::Kitty => "kitty",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Target {
    pub program: Option<String>,
    pub label: Option<String>,
    pub tty: Option<String>,
    pub tmux_pane: Option<String>,
    pub tmux_socket: Option<String>,
    pub iterm_id: Option<String>,
    pub wezterm_pane: Option<String>,
    pub kitty_window: Option<String>,
    pub kitty_listen_on: Option<String>,
}

fn str_field<'a>(t: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
    t.get(k).and_then(Value::as_str).filter(|s| !s.is_empty())
}

fn digits(s: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

fn valid_tmux_pane(s: &str) -> Option<String> {
    let rest = s.strip_prefix('%')?;
    digits(rest, 1, 9).then(|| s.to_string())
}

fn valid_tmux_socket(s: &str) -> Option<String> {
    (s.starts_with('/')
        && s.len() <= SOCK_MAX
        && !s.contains(',')
        && !s.chars().any(char::is_control))
    .then(|| s.to_string())
}

fn valid_tty(s: &str) -> Option<String> {
    let ok = s.strip_prefix("/dev/ttys").is_some_and(|r| digits(r, 1, 4))
        || s.strip_prefix("/dev/pts/").is_some_and(|r| digits(r, 1, 6));
    ok.then(|| s.to_string())
}

fn valid_iterm_id(s: &str) -> Option<String> {
    let (_, id) = s.split_once(':')?;
    let ok = (1..=64).contains(&id.len())
        && !id.starts_with('-')
        && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
    ok.then(|| id.to_string())
}

fn valid_pane_num(s: &str) -> Option<String> {
    digits(s, 1, 9).then(|| s.to_string())
}

fn valid_kitty_listen_on(s: &str) -> Option<String> {
    let ok = if let Some(abs) = s.strip_prefix("unix:@") {
        (1..=100).contains(&abs.len())
            && abs
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    } else if let Some(path) = s.strip_prefix("unix:") {
        path.starts_with('/') && path.len() <= SOCK_MAX && !path.chars().any(char::is_control)
    } else {
        false
    };
    ok.then(|| s.to_string())
}

fn valid_program(s: &str) -> Option<String> {
    (s.len() <= 64 && !s.chars().any(char::is_control)).then(|| s.to_string())
}

impl Target {
    /// Extracts and validates every recorded field from a session's `terminal` object.
    pub fn from_terminal(t: &Map<String, Value>) -> Target {
        Target {
            program: str_field(t, "program").and_then(valid_program),
            label: str_field(t, "label").map(String::from),
            tty: str_field(t, "tty").and_then(valid_tty),
            tmux_pane: str_field(t, "tmux_pane").and_then(valid_tmux_pane),
            tmux_socket: str_field(t, "tmux_socket").and_then(valid_tmux_socket),
            iterm_id: str_field(t, "iterm_session").and_then(valid_iterm_id),
            wezterm_pane: str_field(t, "wezterm_pane").and_then(valid_pane_num),
            kitty_window: str_field(t, "kitty_window").and_then(valid_pane_num),
            kitty_listen_on: str_field(t, "kitty_listen_on").and_then(valid_kitty_listen_on),
        }
    }

    pub fn shown(&self, m: Option<Method>) -> String {
        if let Some(l) = self.label.as_deref() {
            let cleaned = fmt::clean(l);
            if !cleaned.is_empty() {
                return cleaned;
            }
        }
        m.map_or_else(
            || copy::JUMP_ITS_TERMINAL.to_string(),
            |m| m.name().to_string(),
        )
    }
}

#[derive(Debug, Clone, Default)]
pub struct Host {
    pub mac: bool,
    pub found: Vec<&'static str>,
    pub wayland: bool,
    pub display: bool,
}

fn is_exec_file(p: &Path) -> bool {
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

impl Host {
    pub const TOOLS: [&'static str; 9] = [
        "tmux",
        "osascript",
        "wezterm",
        "kitty",
        "open",
        "pbcopy",
        "wl-copy",
        "xclip",
        "xsel",
    ];

    pub fn probe(mac: bool, path: Option<&str>, env: &dyn Fn(&str) -> Option<String>) -> Host {
        let mut found = Vec::new();
        if let Some(p) = path {
            let dirs: Vec<PathBuf> = std::env::split_paths(p)
                .filter(|d| !d.as_os_str().is_empty())
                .collect();
            for tool in Self::TOOLS {
                if dirs.iter().map(|d| d.join(tool)).any(|c| is_exec_file(&c)) {
                    found.push(tool);
                }
            }
        }
        let non_empty = |k: &str| env(k).is_some_and(|v| !v.is_empty());
        Host {
            mac,
            found,
            wayland: non_empty("WAYLAND_DISPLAY"),
            display: non_empty("DISPLAY"),
        }
    }

    pub fn here() -> Host {
        let env = |k: &str| std::env::var(k).ok();
        Host::probe(cfg!(target_os = "macos"), env("PATH").as_deref(), &env)
    }

    pub fn has(&self, tool: &str) -> bool {
        self.found.contains(&tool)
    }
}

/// Pure jump capability (IMPLEMENTATION.md §6 precedence). tmux and WezTerm
/// check the pane's tty against a recorded `tty`; with none recorded they
/// need `listed`, like Terminal.app (Review Focus 1).
pub fn method(t: &Target, h: &Host, listed: bool) -> Option<Method> {
    let checked = t.tty.is_some() || listed;
    if t.tmux_pane.is_some() {
        return (h.has("tmux") && checked).then_some(Method::Tmux);
    }
    if t.program.as_deref() == Some("iTerm.app")
        && t.iterm_id.is_some()
        && h.mac
        && h.has("osascript")
    {
        return Some(Method::Iterm2);
    }
    if t.program.as_deref() == Some("Apple_Terminal")
        && t.tty.is_some()
        && h.mac
        && h.has("osascript")
        && listed
    {
        return Some(Method::Terminal);
    }
    if t.program.as_deref() == Some("WezTerm")
        && t.wezterm_pane.is_some()
        && h.has("wezterm")
        && checked
    {
        return Some(Method::Wezterm);
    }
    if t.kitty_window.is_some() && t.kitty_listen_on.is_some() && h.has("kitty") {
        return Some(Method::Kitty);
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct App {
    pub name: &'static str,
    pub bundle: &'static str,
}

/// Fixed bundle table for macOS fallback front-app activation.
pub fn front_app(t: &Target, h: &Host) -> Option<App> {
    if !h.mac || !h.has("open") {
        return None;
    }
    match t.program.as_deref() {
        Some("Apple_Terminal") => Some(App {
            name: "Terminal",
            bundle: "com.apple.Terminal",
        }),
        Some("iTerm.app") => Some(App {
            name: "iTerm2",
            bundle: "com.googlecode.iterm2",
        }),
        Some("WezTerm") => Some(App {
            name: "WezTerm",
            bundle: "com.github.wez.wezterm",
        }),
        None if t.kitty_window.is_some() => Some(App {
            name: "kitty",
            bundle: "net.kovidgoyal.kitty",
        }),
        Some("ghostty") => Some(App {
            name: "Ghostty",
            bundle: "com.mitchellh.ghostty",
        }),
        Some("WarpTerminal") => Some(App {
            name: "Warp",
            bundle: "dev.warp.Warp-Stable",
        }),
        _ => None,
    }
}

pub fn clipboard(h: &Host) -> Option<(&'static str, &'static [&'static str])> {
    if h.mac && h.has("pbcopy") {
        return Some(("pbcopy", &[]));
    }
    if h.wayland && h.has("wl-copy") {
        return Some(("wl-copy", &[]));
    }
    if h.display && h.has("xclip") {
        return Some(("xclip", &["-selection", "clipboard"]));
    }
    if h.display && h.has("xsel") {
        return Some(("xsel", &["--clipboard", "--input"]));
    }
    None
}

/// Sets `capabilities.jump` on every live session with a session file.
pub fn fill(list: &mut List, h: &Host) {
    for s in &mut list.sessions {
        s.jump = if s.has_file && !s.ended {
            s.target.as_ref().and_then(|t| method(t, h, s.listed))
        } else {
            None
        };
    }
}

/// Helper for `Session` target extraction if needed outside `sessions`.
pub fn target_of(s: &Session) -> Target {
    s.target.clone().unwrap_or_default()
}

pub fn copy_text(run: Runner, h: &Host, text: &str) -> bool {
    let Some((program, args)) = clipboard(h) else {
        return false;
    };
    run(
        &Spec {
            program,
            args,
            stdin: Some(text.as_bytes()),
            cwd: None,
            env: &[],
            quiet: true,
        },
        COPY_TIMEOUT,
    )
    .is_ok()
}

fn open_front(run: Runner, bundle: &str) -> bool {
    run(
        &Spec {
            program: "open",
            args: &["-b", bundle],
            stdin: None,
            cwd: None,
            env: &[],
            quiet: true,
        },
        TOOL_TIMEOUT,
    )
    .is_ok()
}

fn run_tool(run: Runner, program: &str, args: &[&str]) -> Result<Vec<u8>, RunError> {
    run(
        &Spec {
            program,
            args,
            stdin: None,
            cwd: None,
            env: &[],
            quiet: false,
        },
        TOOL_TIMEOUT,
    )
}

fn tmux_call(run: Runner, socket: Option<&str>, rest: &[&str]) -> Result<Vec<u8>, RunError> {
    let mut args = Vec::with_capacity(rest.len() + 2);
    if let Some(s) = socket {
        args.push("-S");
        args.push(s);
    }
    args.extend_from_slice(rest);
    run_tool(run, "tmux", &args)
}

fn jump_tmux(run: Runner, t: &Target) -> Result<Jumped, JumpError> {
    let pane = t.tmux_pane.as_deref().ok_or(JumpError::Failed)?;
    let sock = t.tmux_socket.as_deref();
    match tmux_call(
        run,
        sock,
        &["display-message", "-p", "-t", pane, "#{pane_tty}"],
    ) {
        Ok(out) => {
            if let Some(want) = t.tty.as_deref() {
                if String::from_utf8_lossy(&out).trim() != want {
                    return Err(JumpError::Gone);
                }
            }
        }
        Err(RunError::Failed) => return Err(JumpError::Gone),
        Err(RunError::NotFound | RunError::TimedOut) => return Err(JumpError::Failed),
    }
    match tmux_call(run, sock, &["switch-client", "-t", pane]) {
        Ok(_) => {}
        Err(RunError::Failed) => return Err(JumpError::Detached),
        Err(RunError::NotFound | RunError::TimedOut) => return Err(JumpError::Failed),
    }
    tmux_call(run, sock, &["select-window", "-t", pane]).map_err(|_| JumpError::Failed)?;
    tmux_call(run, sock, &["select-pane", "-t", pane]).map_err(|_| JumpError::Failed)?;
    Ok(Jumped::Focused(Method::Tmux))
}

fn jump_applescript(
    run: Runner,
    script: &[&str],
    arg: &str,
    m: Method,
) -> Result<Jumped, JumpError> {
    let mut args = Vec::with_capacity(script.len() * 2 + 1);
    for line in script {
        args.push("-e");
        args.push(line);
    }
    args.push(arg);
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
    .map_err(|_| JumpError::Failed)?;
    match String::from_utf8_lossy(&out).trim() {
        "ok" => Ok(Jumped::Focused(m)),
        "gone" => Err(JumpError::Gone),
        "denied" => Err(JumpError::Denied),
        _ => Err(JumpError::Failed),
    }
}

fn jump_wezterm(run: Runner, h: &Host, t: &Target) -> Result<Jumped, JumpError> {
    let pane = t.wezterm_pane.as_deref().ok_or(JumpError::Failed)?;
    let out = run_tool(run, "wezterm", &["cli", "list", "--format", "json"])
        .map_err(|_| JumpError::Failed)?;
    let list: Vec<Value> = serde_json::from_slice(&out).map_err(|_| JumpError::Failed)?;
    let item = list
        .iter()
        .find(|v| {
            v.get("pane_id")
                .and_then(Value::as_u64)
                .map(|n| n.to_string())
                .as_deref()
                == Some(pane)
        })
        .ok_or(JumpError::Gone)?;
    if let Some(want) = t.tty.as_deref() {
        if item.get("tty_name").and_then(Value::as_str) != Some(want) {
            return Err(JumpError::Gone);
        }
    }
    run_tool(run, "wezterm", &["cli", "activate-pane", "--pane-id", pane])
        .map_err(|_| JumpError::Failed)?;
    if h.mac {
        let _ = open_front(run, "com.github.wez.wezterm");
    }
    Ok(Jumped::Focused(Method::Wezterm))
}

fn jump_kitty(run: Runner, h: &Host, t: &Target) -> Result<Jumped, JumpError> {
    let win = t.kitty_window.as_deref().ok_or(JumpError::Failed)?;
    let sock = t.kitty_listen_on.as_deref().ok_or(JumpError::Failed)?;
    let matcher = format!("id:{win}");
    run_tool(
        run,
        "kitty",
        &["@", "--to", sock, "focus-window", "--match", &matcher],
    )
    .map_err(|_| JumpError::Failed)?;
    if h.mac {
        let _ = open_front(run, "net.kovidgoyal.kitty");
    }
    Ok(Jumped::Focused(Method::Kitty))
}

pub fn jump(
    run: Runner,
    h: &Host,
    t: &Target,
    listed: bool,
    attach: Option<&str>,
) -> Result<Jumped, JumpError> {
    match method(t, h, listed) {
        Some(Method::Tmux) => jump_tmux(run, t),
        Some(Method::Iterm2) => jump_applescript(
            run,
            &ITERM_SCRIPT,
            t.iterm_id.as_deref().unwrap_or(""),
            Method::Iterm2,
        ),
        Some(Method::Terminal) => jump_applescript(
            run,
            &TERMINAL_SCRIPT,
            t.tty.as_deref().unwrap_or(""),
            Method::Terminal,
        ),
        Some(Method::Wezterm) => jump_wezterm(run, h, t),
        Some(Method::Kitty) => jump_kitty(run, h, t),
        None => {
            let app = front_app(t, h);
            let command = attach.map(String::from);
            if app.is_none() && command.is_none() {
                return Err(JumpError::Unsupported);
            }
            let front = app.is_some_and(|a| open_front(run, a.bundle));
            let copied = command.as_deref().is_some_and(|c| copy_text(run, h, c));
            Ok(Jumped::Fallback {
                app: app.map(|a| a.name),
                front,
                command,
                copied,
            })
        }
    }
}

/// Whether tmux can take `cwd` literally as `new-window -c`. It expands `-c`
/// as a format, where `##` is a literal `#`, except that a `#` run right
/// before `[` stays as it is; and its parser splits commands at an argument
/// that ends in `;`, even after `--`.
fn tmux_takes(cwd: &str) -> bool {
    !cwd.contains("#[") && !cwd.ends_with(';')
}

/// The new-tab method for the most recent terminal `t` and the folder `cwd`.
/// It never touches an existing pane, so it needs no tty and no listing.
pub fn new_tab_method(t: &Target, h: &Host, cwd: &str) -> Option<Method> {
    match method(t, h, true) {
        Some(Method::Tmux) if !tmux_takes(cwd) => None,
        Some(m @ (Method::Tmux | Method::Wezterm | Method::Kitty)) => Some(m),
        _ => None,
    }
}

pub fn open_tab(
    run: Runner,
    h: &Host,
    t: &Target,
    cwd: &str,
    claude: &str,
    sid: &str,
) -> Result<Method, JumpError> {
    match new_tab_method(t, h, cwd).ok_or(JumpError::Unsupported)? {
        Method::Tmux => {
            // tmux expands `-c` as a format (`#T`, `#{…}`, `#(…)` runs a
            // command); `##` is its literal `#`. `new_tab_method` has refused
            // the folders where that isn't so (`tmux_takes`).
            let dir = cwd.replace('#', "##");
            tmux_call(
                run,
                t.tmux_socket.as_deref(),
                &["new-window", "-c", &dir, "--", claude, "-r", sid],
            )
            .map_err(|_| JumpError::Failed)?;
            Ok(Method::Tmux)
        }
        Method::Wezterm => {
            run_tool(
                run,
                "wezterm",
                &["cli", "spawn", "--cwd", cwd, "--", claude, "-r", sid],
            )
            .map_err(|_| JumpError::Failed)?;
            if h.mac {
                let _ = open_front(run, "com.github.wez.wezterm");
            }
            Ok(Method::Wezterm)
        }
        Method::Kitty => {
            let sock = t.kitty_listen_on.as_deref().ok_or(JumpError::Unsupported)?;
            run_tool(
                run,
                "kitty",
                &[
                    "@",
                    "--to",
                    sock,
                    "launch",
                    "--type=tab",
                    "--cwd",
                    cwd,
                    claude,
                    "-r",
                    sid,
                ],
            )
            .map_err(|_| JumpError::Failed)?;
            if h.mac {
                let _ = open_front(run, "net.kovidgoyal.kitty");
            }
            Ok(Method::Kitty)
        }
        Method::Iterm2 | Method::Terminal => Err(JumpError::Unsupported),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::parse;
    use crate::sessions::{build, Inputs};
    use crate::testutil::tempdir;
    use serde_json::json;

    fn all_host() -> Host {
        Host {
            mac: true,
            found: Host::TOOLS.to_vec(),
            wayland: false,
            display: false,
        }
    }

    fn target(v: Value) -> Target {
        Target::from_terminal(v.as_object().unwrap())
    }

    #[test]
    fn method_per_terminal() {
        let all = all_host();
        assert_eq!(
            method(
                &target(json!({"program": "tmux", "tmux_pane": "%7"})),
                &all,
                true
            ),
            Some(Method::Tmux)
        );
        assert_eq!(
            method(
                &target(
                    json!({"program": "iTerm.app", "iterm_session": "w0t2p0:5E1B0C6A-7D2F-4A39-9B84-3C6F1D0E2A57"})
                ),
                &all,
                true
            ),
            Some(Method::Iterm2)
        );
        assert_eq!(
            method(
                &target(json!({"program": "Apple_Terminal", "tty": "/dev/ttys004"})),
                &all,
                true
            ),
            Some(Method::Terminal)
        );
        assert_eq!(
            method(
                &target(json!({"program": "WezTerm", "wezterm_pane": "3"})),
                &all,
                true
            ),
            Some(Method::Wezterm)
        );
        assert_eq!(
            method(
                &target(json!({"kitty_window": "1", "kitty_listen_on": "unix:/tmp/k"})),
                &all,
                true
            ),
            Some(Method::Kitty)
        );
        assert_eq!(
            method(&target(json!({"kitty_window": "1"})), &all, true),
            None
        );
        for p in ["ghostty", "vscode"] {
            assert_eq!(method(&target(json!({"program": p})), &all, true), None);
        }
        assert_eq!(method(&target(json!({})), &all, true), None);
    }

    #[test]
    fn terminal_needs_a_listing() {
        let all = all_host();
        assert_eq!(
            method(
                &target(json!({"program": "Apple_Terminal", "tty": "/dev/ttys004"})),
                &all,
                false
            ),
            None
        );
        assert_eq!(
            method(
                &target(json!({"program": "tmux", "tmux_pane": "%7", "tty": "/dev/ttys012"})),
                &all,
                false
            ),
            Some(Method::Tmux)
        );
        assert_eq!(
            method(
                &target(
                    json!({"program": "iTerm.app", "iterm_session": "w0t2p0:5E1B0C6A-7D2F-4A39-9B84-3C6F1D0E2A57"})
                ),
                &all,
                false
            ),
            Some(Method::Iterm2)
        );
        assert_eq!(
            method(
                &target(json!({"program": "WezTerm", "wezterm_pane": "3", "tty": "/dev/ttys007"})),
                &all,
                false
            ),
            Some(Method::Wezterm)
        );
        assert_eq!(
            method(
                &target(json!({"kitty_window": "1", "kitty_listen_on": "unix:/tmp/k"})),
                &all,
                false
            ),
            Some(Method::Kitty)
        );
    }

    /// RF-15b (Review Focus 1): tmux and WezTerm check the pane's tty against
    /// the recorded one. With no tty recorded there is nothing to check, so
    /// they need the sid listed by a good poll, as Terminal.app does.
    #[test]
    fn no_tty_needs_a_listing() {
        let all = all_host();
        let tmux = target(json!({"program": "tmux", "tmux_pane": "%7"}));
        assert_eq!(method(&tmux, &all, false), None);
        assert_eq!(method(&tmux, &all, true), Some(Method::Tmux));
        let wez = target(json!({"program": "WezTerm", "wezterm_pane": "3"}));
        assert_eq!(method(&wez, &all, false), None);
        assert_eq!(method(&wez, &all, true), Some(Method::Wezterm));
        // Inside tmux, the emulator's ids are never used instead.
        let inside = target(json!({
            "program": "tmux",
            "tmux_pane": "%7",
            "kitty_window": "1",
            "kitty_listen_on": "unix:/tmp/k"
        }));
        assert_eq!(method(&inside, &all, false), None);
        // The fallback runs instead: tmux has no front app, the attach
        // command is copied.
        let rec = Rec::new(|_, _| Ok(vec![]));
        let run = |s: &Spec, d| rec.run(s, d);
        assert_eq!(
            jump(&run, &all, &tmux, false, Some("claude attach 1f9d")),
            Ok(Jumped::Fallback {
                app: None,
                front: false,
                command: Some("claude attach 1f9d".into()),
                copied: true,
            })
        );
        assert!(!rec.calls.borrow().iter().any(|c| c.0 == "tmux"));
        // The new tab doesn't touch an existing pane, so it needs neither.
        assert_eq!(
            new_tab_method(&tmux, &all, "/home/u/api"),
            Some(Method::Tmux)
        );
        assert_eq!(
            new_tab_method(&wez, &all, "/home/u/api"),
            Some(Method::Wezterm)
        );
    }

    #[test]
    fn tmux_wins_inside_tmux() {
        let t = target(json!({
            "program": "tmux",
            "tmux_pane": "%7",
            "iterm_session": "w0t0p0:AB",
            "wezterm_pane": "3",
            "kitty_window": "1",
            "kitty_listen_on": "unix:/tmp/k"
        }));
        let all = all_host();
        assert_eq!(method(&t, &all, true), Some(Method::Tmux));
        let mut no_tmux = all;
        no_tmux.found.retain(|&x| x != "tmux");
        assert_eq!(method(&t, &no_tmux, true), None);
    }

    #[test]
    fn mac_only_adapters() {
        let mut linux = all_host();
        linux.mac = false;
        assert_eq!(
            method(
                &target(json!({"program": "iTerm.app", "iterm_session": "w0t0p0:AB"})),
                &linux,
                true
            ),
            None
        );
        assert_eq!(
            method(
                &target(json!({"program": "Apple_Terminal", "tty": "/dev/ttys004"})),
                &linux,
                true
            ),
            None
        );
        assert_eq!(
            method(&target(json!({"tmux_pane": "%7"})), &linux, true),
            Some(Method::Tmux)
        );
        assert_eq!(
            method(
                &target(json!({"program": "WezTerm", "wezterm_pane": "3"})),
                &linux,
                true
            ),
            Some(Method::Wezterm)
        );
        assert_eq!(
            method(
                &target(json!({"kitty_window": "1", "kitty_listen_on": "unix:/tmp/k"})),
                &linux,
                true
            ),
            Some(Method::Kitty)
        );
    }

    #[test]
    fn capability_needs_the_tool() {
        let mut no_osa = all_host();
        no_osa.found.retain(|&x| x != "osascript");
        assert_eq!(
            method(
                &target(json!({"program": "iTerm.app", "iterm_session": "w0t0p0:AB"})),
                &no_osa,
                true
            ),
            None
        );
        let mut no_wz = all_host();
        no_wz.found.retain(|&x| x != "wezterm");
        assert_eq!(
            method(
                &target(json!({"program": "WezTerm", "wezterm_pane": "3"})),
                &no_wz,
                true
            ),
            None
        );
    }

    #[test]
    fn hostile_targets_are_dropped() {
        let all = all_host();
        for bad in ["-t", "%7;kill-server", "%", "%1234567890"] {
            let t = target(json!({"tmux_pane": bad}));
            assert_eq!(t.tmux_pane, None, "{bad}");
            assert_eq!(method(&t, &all, true), None, "{bad}");
        }
        for bad in [
            "w0t0p0:x\" & do shell script \"id",
            "w0t0p0:-5E1B",
            "nocolon",
        ] {
            let t = target(json!({"program": "iTerm.app", "iterm_session": bad}));
            assert_eq!(t.iterm_id, None, "{bad}");
            assert_eq!(method(&t, &all, true), None, "{bad}");
        }
        for bad in ["/dev/ttys004\nx", "/dev/../etc/passwd", "ttys004"] {
            let t = target(json!({"program": "Apple_Terminal", "tty": bad}));
            assert_eq!(t.tty, None, "{bad}");
            assert_eq!(method(&t, &all, true), None, "{bad}");
        }
        for bad in ["1 --help", "-1"] {
            let t = target(json!({"program": "WezTerm", "wezterm_pane": bad}));
            assert_eq!(t.wezterm_pane, None, "{bad}");
            assert_eq!(method(&t, &all, true), None, "{bad}");
        }
        let t = target(json!({"kitty_window": "1;2", "kitty_listen_on": "unix:/tmp/k"}));
        assert_eq!(t.kitty_window, None);
        assert_eq!(method(&t, &all, true), None);
        for bad in ["tcp:evil.example:1", "unix:relative", "unix:/tmp/k\u{7}"] {
            let t = target(json!({"kitty_window": "1", "kitty_listen_on": bad}));
            assert_eq!(t.kitty_listen_on, None, "{bad}");
            assert_eq!(method(&t, &all, true), None, "{bad}");
        }
        let long_sock = format!("/tmp/{}", "a".repeat(200));
        for bad in ["relative", "/tmp/a,b", long_sock.as_str()] {
            let t = target(json!({"tmux_pane": "%7", "tmux_socket": bad}));
            assert_eq!(t.tmux_socket, None, "{bad}");
            assert_eq!(method(&t, &all, true), Some(Method::Tmux), "{bad}");
        }
    }

    #[test]
    fn front_app_table() {
        let all = all_host();
        assert_eq!(
            front_app(&target(json!({"program": "ghostty"})), &all),
            Some(App {
                name: "Ghostty",
                bundle: "com.mitchellh.ghostty"
            })
        );
        assert_eq!(
            front_app(&target(json!({"program": "WarpTerminal"})), &all),
            Some(App {
                name: "Warp",
                bundle: "dev.warp.Warp-Stable"
            })
        );
        assert_eq!(
            front_app(&target(json!({"kitty_window": "1"})), &all),
            Some(App {
                name: "kitty",
                bundle: "net.kovidgoyal.kitty"
            })
        );
        for p in ["vscode", "tmux", "Foo"] {
            assert_eq!(front_app(&target(json!({"program": p})), &all), None, "{p}");
        }
        let mut linux = all;
        linux.mac = false;
        assert_eq!(
            front_app(&target(json!({"program": "ghostty"})), &linux),
            None
        );
    }

    #[test]
    fn clipboard_choice() {
        let all = all_host();
        assert_eq!(clipboard(&all), Some(("pbcopy", &[][..])));
        let way = Host {
            mac: false,
            found: vec!["wl-copy", "xclip"],
            wayland: true,
            display: true,
        };
        assert_eq!(clipboard(&way), Some(("wl-copy", &[][..])));
        let x11 = Host {
            mac: false,
            found: vec!["xclip", "xsel"],
            wayland: false,
            display: true,
        };
        assert_eq!(
            clipboard(&x11),
            Some(("xclip", &["-selection", "clipboard"][..]))
        );
        let only_xsel = Host {
            mac: false,
            found: vec!["xsel"],
            wayland: false,
            display: true,
        };
        assert_eq!(
            clipboard(&only_xsel),
            Some(("xsel", &["--clipboard", "--input"][..]))
        );
        let none = Host {
            mac: false,
            found: vec!["xclip", "wl-copy"],
            wayland: false,
            display: false,
        };
        assert_eq!(clipboard(&none), None);
    }

    #[test]
    fn shown_is_clean() {
        let t = target(json!({"label": "a\u{1b}]0;x\u{7}b"}));
        let s = t.shown(None);
        assert!(!s.bytes().any(|b| b == 0x1b || b == 0x07), "{s:?}");
        assert_eq!(target(json!({})).shown(Some(Method::Tmux)), "tmux");
        assert_eq!(target(json!({})).shown(None), "its terminal");
    }

    #[test]
    fn fill_skips_ended_and_fileless() {
        let d = tempdir();
        let root = d.path();
        std::fs::create_dir_all(root.join("sessions")).unwrap();
        std::fs::write(
            root.join("sessions/ended.json"),
            json!({"state": "ended", "terminal": {"program": "tmux", "tmux_pane": "%7"}})
                .to_string(),
        )
        .unwrap();
        std::fs::write(
            root.join("sessions/live.json"),
            json!({"state": "needs-you", "terminal": {"program": "tmux", "tmux_pane": "%7"}})
                .to_string(),
        )
        .unwrap();
        std::fs::write(
            root.join("sessions/ttyd.json"),
            json!({"state": "needs-you", "terminal": {"program": "tmux", "tmux_pane": "%8", "tty": "/dev/ttys012"}})
                .to_string(),
        )
        .unwrap();
        std::fs::write(
            root.join("sessions/term.json"),
            json!({"state": "needs-you", "terminal": {"program": "Apple_Terminal", "tty": "/dev/ttys004"}})
                .to_string(),
        )
        .unwrap();
        let inp = Inputs {
            root,
            claude_home: None,
            now: 1_800_000_000,
            stale_minutes: 15,
            read_tail: false,
        };
        let a = parse(
            json!([
                {"sessionId": "ended", "status": "idle"},
                {"sessionId": "nofile", "status": "idle"},
                {"sessionId": "live", "status": "idle"},
                {"sessionId": "ttyd", "status": "idle"},
                {"sessionId": "term", "status": "idle"}
            ])
            .to_string()
            .as_bytes(),
        )
        .unwrap();
        let mut list = build(&inp, Ok(a));
        let all = all_host();
        fill(&mut list, &all);
        let jump_of = |sid: &str| list.sessions.iter().find(|s| s.sid == sid).unwrap().jump;
        assert_eq!(jump_of("ended"), None);
        assert_eq!(jump_of("nofile"), None);
        assert_eq!(jump_of("live"), Some(Method::Tmux));
        assert_eq!(jump_of("ttyd"), Some(Method::Tmux));
        assert_eq!(jump_of("term"), Some(Method::Terminal));

        // Without a good poll listing, Terminal.app and a tmux pane with no
        // recorded tty get None even with a live file (RF-15b). A tmux pane
        // with a tty keeps its tty check.
        let mut unlisted = build(&inp, Err(crate::problems::claude_cannot_list()));
        fill(&mut unlisted, &all);
        let unlisted_of = |sid: &str| {
            unlisted
                .sessions
                .iter()
                .find(|s| s.sid == sid)
                .unwrap()
                .jump
        };
        assert_eq!(unlisted_of("term"), None);
        assert_eq!(unlisted_of("live"), None);
        assert_eq!(unlisted_of("ttyd"), Some(Method::Tmux));
    }

    use crate::testutil::Rec;

    fn subcmd<'a>(args: &'a [&'a str]) -> Option<&'a str> {
        if args.first() == Some(&"-S") {
            args.get(2).copied()
        } else {
            args.first().copied()
        }
    }

    #[test]
    fn tmux_exact_args() {
        let all = all_host();
        for socket in [None, Some("/tmp/tmux-501/work")] {
            let rec = Rec::new(|prog, args| {
                if prog == "tmux" && subcmd(args) == Some("display-message") {
                    Ok(b"/dev/ttys012\n".to_vec())
                } else {
                    Ok(vec![])
                }
            });
            let run = |s: &Spec, d| rec.run(s, d);
            let mut v = json!({"tmux_pane": "%7", "tty": "/dev/ttys012"});
            if let Some(s) = socket {
                v["tmux_socket"] = json!(s);
            }
            let r = jump(&run, &all, &target(v), true, None);
            assert_eq!(r, Ok(Jumped::Focused(Method::Tmux)));
            let c = rec.calls.borrow();
            let prefix: Vec<&str> = socket.map_or(vec![], |s| vec!["-S", s]);
            let want = [
                vec!["display-message", "-p", "-t", "%7", "#{pane_tty}"],
                vec!["switch-client", "-t", "%7"],
                vec!["select-window", "-t", "%7"],
                vec!["select-pane", "-t", "%7"],
            ];
            assert_eq!(c.len(), 4);
            for (i, w) in want.iter().enumerate() {
                let mut expected: Vec<String> = prefix.iter().map(|s| s.to_string()).collect();
                expected.extend(w.iter().map(|s| s.to_string()));
                assert_eq!(c[i].0, "tmux");
                assert_eq!(c[i].1, expected);
                assert_eq!(c[i].4, TOOL_TIMEOUT);
            }
        }
    }

    #[test]
    fn tmux_wrong_tty_is_gone() {
        let rec = Rec::new(|_, _| Ok(b"/dev/ttys999\n".to_vec()));
        let run = |s: &Spec, d| rec.run(s, d);
        let r = jump(
            &run,
            &all_host(),
            &target(json!({"tmux_pane": "%7", "tty": "/dev/ttys012"})),
            true,
            None,
        );
        assert_eq!(r, Err(JumpError::Gone));
        assert_eq!(rec.calls.borrow().len(), 1);
    }

    #[test]
    fn tmux_missing_pane_is_gone() {
        let rec = Rec::new(|_, _| Err(RunError::Failed));
        let run = |s: &Spec, d| rec.run(s, d);
        let r = jump(
            &run,
            &all_host(),
            &target(json!({"tmux_pane": "%7"})),
            true,
            None,
        );
        assert_eq!(r, Err(JumpError::Gone));
        assert_eq!(rec.calls.borrow().len(), 1);
    }

    #[test]
    fn tmux_detached() {
        let rec = Rec::new(|_, args| {
            if subcmd(args) == Some("switch-client") {
                Err(RunError::Failed)
            } else {
                Ok(b"/dev/ttys012\n".to_vec())
            }
        });
        let run = |s: &Spec, d| rec.run(s, d);
        let r = jump(
            &run,
            &all_host(),
            &target(json!({"tmux_pane": "%7", "tty": "/dev/ttys012"})),
            true,
            None,
        );
        assert_eq!(r, Err(JumpError::Detached));
        assert_eq!(rec.calls.borrow().len(), 2);
        assert!(!rec
            .calls
            .borrow()
            .iter()
            .any(|c| c.1.iter().any(|a| a == "select-window")));
    }

    #[test]
    fn missing_tool_is_failed() {
        for err in [RunError::NotFound, RunError::TimedOut] {
            let rec = Rec::new(move |_, _| {
                Err(match err {
                    RunError::NotFound => RunError::NotFound,
                    RunError::TimedOut => RunError::TimedOut,
                    RunError::Failed => RunError::Failed,
                })
            });
            let run = |s: &Spec, d| rec.run(s, d);
            let r = jump(
                &run,
                &all_host(),
                &target(json!({"tmux_pane": "%7"})),
                true,
                None,
            );
            assert_eq!(r, Err(JumpError::Failed));
            assert_eq!(rec.calls.borrow().len(), 1);
        }
        let rec = Rec::new(|_, _| Err(RunError::NotFound));
        let run = |s: &Spec, d| rec.run(s, d);
        let r = jump(
            &run,
            &all_host(),
            &target(json!({"program": "WezTerm", "wezterm_pane": "3"})),
            true,
            None,
        );
        assert_eq!(r, Err(JumpError::Failed));
        assert_eq!(rec.calls.borrow().len(), 1);
    }

    fn check_applescript_outcomes(t: &Target, script: &[&str], last_arg: &str, m: Method) {
        let cases: [(&str, Result<Jumped, JumpError>); 4] = [
            ("ok\n", Ok(Jumped::Focused(m))),
            ("gone\n", Err(JumpError::Gone)),
            ("denied\n", Err(JumpError::Denied)),
            ("what\n", Err(JumpError::Failed)),
        ];
        let mut expected_args = Vec::with_capacity(script.len() * 2 + 1);
        for l in script {
            expected_args.push("-e".to_string());
            expected_args.push((*l).to_string());
        }
        expected_args.push(last_arg.to_string());

        for (out, want) in cases {
            let bytes = out.as_bytes().to_vec();
            let rec = Rec::new(move |_, _| Ok(bytes.clone()));
            let run = |s: &Spec, d| rec.run(s, d);
            assert_eq!(jump(&run, &all_host(), t, true, None), want);
            let c = rec.calls.borrow();
            assert_eq!(c.len(), 1);
            assert_eq!(c[0].0, "osascript");
            assert_eq!(c[0].4, OSASCRIPT_TIMEOUT);
            assert_eq!(c[0].1, expected_args);
        }

        let rec = Rec::new(|_, _| Err(RunError::TimedOut));
        let run = |s: &Spec, d| rec.run(s, d);
        assert_eq!(
            jump(&run, &all_host(), t, true, None),
            Err(JumpError::Failed)
        );
        assert_eq!(rec.calls.borrow()[0].1, expected_args);
    }

    #[test]
    fn iterm_outcomes() {
        let t = target(json!({
            "program": "iTerm.app",
            "iterm_session": "w0t2p0:5E1B0C6A-7D2F-4A39-9B84-3C6F1D0E2A57"
        }));
        check_applescript_outcomes(
            &t,
            &ITERM_SCRIPT,
            "5E1B0C6A-7D2F-4A39-9B84-3C6F1D0E2A57",
            Method::Iterm2,
        );
    }

    /// I-2 and fix round 1: `repeat with w in windows` binds `w`, `t` and `s`
    /// to index references (`item k of windows`) that AppleScript resolves
    /// again on every use, so a window that moves between two Apple events
    /// could make them name another window's tab and session. Each window is
    /// taken by id first, its tabs are read through `window id wid`, and the
    /// session is selected by its unique id, so a move gives an error
    /// (`failed`), never another session.
    #[test]
    fn iterm_script_text() {
        let want = "\
on run argv
set want to item 1 of argv
if application id \"com.googlecode.iterm2\" is not running then return \"gone\"
try
tell application id \"com.googlecode.iterm2\"
repeat with w in windows
set wid to id of w
set ti to 0
repeat with t in tabs of window id wid
set ti to ti + 1
repeat with s in sessions of t
if (unique id of s) is want then
tell (first session of tab ti of window id wid whose unique id is want) to select
tell tab ti of window id wid to select
select window id wid
activate
return \"ok\"
end if
end repeat
end repeat
end repeat
end tell
on error number n
if n is -1743 then return \"denied\"
return \"failed\"
end try
return \"gone\"
end run";
        assert_eq!(ITERM_SCRIPT.join("\n"), want);
        let at = |line: &str| ITERM_SCRIPT.iter().position(|l| *l == line).unwrap();
        // The id is the first thing taken from each window.
        assert_eq!(at("set wid to id of w"), at("repeat with w in windows") + 1);
        // Every select names the window by id; the session also by its id.
        for l in ITERM_SCRIPT.iter().filter(|l| l.contains("select")) {
            assert!(l.contains("window id wid"), "{l}");
        }
        assert!(ITERM_SCRIPT
            .iter()
            .any(|l| l.starts_with("tell (first session of")
                && l.contains("whose unique id is want")));
    }

    /// Fix round 1: Terminal.app is hardened the same way. The tab list comes
    /// from `window id wid`, and the tab is selected by its tty.
    #[test]
    fn terminal_script_text() {
        let want = "\
on run argv
set want to item 1 of argv
if application id \"com.apple.Terminal\" is not running then return \"gone\"
try
tell application id \"com.apple.Terminal\"
repeat with w in windows
set ts to {}
try
set wid to id of w
set ts to tabs of window id wid
on error number n
if n is -1743 then error number n
end try
repeat with t in ts
if (tty of t) is want then
set selected of (first tab of window id wid whose tty is want) to true
set index of window id wid to 1
activate
return \"ok\"
end if
end repeat
end repeat
end tell
on error number n
if n is -1743 then return \"denied\"
return \"failed\"
end try
return \"gone\"
end run";
        assert_eq!(TERMINAL_SCRIPT.join("\n"), want);
        for l in TERMINAL_SCRIPT
            .iter()
            .filter(|l| l.contains("selected") || l.contains("index"))
        {
            assert!(l.contains("window id wid"), "{l}");
        }
    }

    #[test]
    fn terminal_outcomes() {
        let t = target(json!({"program": "Apple_Terminal", "tty": "/dev/ttys004"}));
        check_applescript_outcomes(&t, &TERMINAL_SCRIPT, "/dev/ttys004", Method::Terminal);
    }

    #[test]
    fn terminal_unlisted_falls_back() {
        let t = target(json!({"program": "Apple_Terminal", "tty": "/dev/ttys004"}));
        let rec = Rec::new(|_, _| Ok(vec![]));
        let run = |s: &Spec, d| rec.run(s, d);
        let r = jump(&run, &all_host(), &t, false, Some("claude attach e93a"));
        assert_eq!(
            r,
            Ok(Jumped::Fallback {
                app: Some("Terminal"),
                front: true,
                command: Some("claude attach e93a".into()),
                copied: true,
            })
        );
        let c = rec.calls.borrow();
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].0, "open");
        assert_eq!(c[0].1, ["-b", "com.apple.Terminal"]);
        assert_eq!(c[1].0, "pbcopy");
        assert!(!c.iter().any(|x| x.0 == "osascript"));
    }

    #[test]
    fn applescript_gets_ids_only() {
        let t = target(json!({
            "program": "iTerm.app",
            "label": "iTerm2 · tab 3",
            "iterm_session": "w0t2p0:5E1B0C6A-7D2F-4A39-9B84-3C6F1D0E2A57"
        }));
        let rec = Rec::new(|_, _| Ok(b"ok\n".to_vec()));
        let run = |s: &Spec, d| rec.run(s, d);
        let _ = jump(&run, &all_host(), &t, true, None);
        let c = rec.calls.borrow();
        let args = &c[0].1;
        for a in args {
            assert!(
                a == "-e"
                    || ITERM_SCRIPT.contains(&a.as_str())
                    || a == "5E1B0C6A-7D2F-4A39-9B84-3C6F1D0E2A57"
            );
            assert!(!a.contains("tab 3") && !a.contains("iTerm.app"));
        }
    }

    #[test]
    fn wezterm_exact_args() {
        let t = target(json!({
            "program": "WezTerm",
            "wezterm_pane": "3",
            "tty": "/dev/ttys007"
        }));
        let rec = Rec::new(|prog, args| {
            if prog == "wezterm" && args.get(1) == Some(&"list") {
                Ok(br#"[{"pane_id":3,"tty_name":"/dev/ttys007"}]"#.to_vec())
            } else {
                Ok(vec![])
            }
        });
        let run = |s: &Spec, d| rec.run(s, d);
        assert_eq!(
            jump(&run, &all_host(), &t, true, None),
            Ok(Jumped::Focused(Method::Wezterm))
        );
        let c = rec.calls.borrow();
        assert_eq!(c.len(), 3);
        assert_eq!(c[0].0, "wezterm");
        assert_eq!(c[0].1, ["cli", "list", "--format", "json"]);
        assert_eq!(c[1].0, "wezterm");
        assert_eq!(c[1].1, ["cli", "activate-pane", "--pane-id", "3"]);
        assert_eq!((c[2].0.as_str(), c[2].3), ("open", true));
        assert_eq!(c[2].1, ["-b", "com.github.wez.wezterm"]);
    }

    #[test]
    fn wezterm_wrong_tty_is_gone() {
        let t = target(json!({
            "program": "WezTerm",
            "wezterm_pane": "3",
            "tty": "/dev/ttys007"
        }));
        let cases: Vec<(Result<Vec<u8>, RunError>, JumpError)> = vec![
            (
                Ok(br#"[{"pane_id":3,"tty_name":"/dev/ttys001"}]"#.to_vec()),
                JumpError::Gone,
            ),
            (Ok(b"[]".to_vec()), JumpError::Gone),
            (Err(RunError::Failed), JumpError::Failed),
        ];
        for (ans, want) in cases {
            let rec = Rec::new(move |_, _| match &ans {
                Ok(v) => Ok(v.clone()),
                Err(_) => Err(RunError::Failed),
            });
            let run = |s: &Spec, d| rec.run(s, d);
            assert_eq!(jump(&run, &all_host(), &t, true, None), Err(want));
            assert_eq!(rec.calls.borrow().len(), 1);
        }
    }

    #[test]
    fn kitty_exact_args() {
        let t = target(json!({
            "kitty_window": "1",
            "kitty_listen_on": "unix:/tmp/kitty-77"
        }));
        let rec = Rec::new(|_, _| Ok(vec![]));
        let run = |s: &Spec, d| rec.run(s, d);
        assert_eq!(
            jump(&run, &all_host(), &t, true, None),
            Ok(Jumped::Focused(Method::Kitty))
        );
        let c = rec.calls.borrow();
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].0, "kitty");
        assert_eq!(
            c[0].1,
            [
                "@",
                "--to",
                "unix:/tmp/kitty-77",
                "focus-window",
                "--match",
                "id:1"
            ]
        );
        assert_eq!(c[1].0, "open");
        assert_eq!(c[1].1, ["-b", "net.kovidgoyal.kitty"]);

        let fail = Rec::new(|_, _| Err(RunError::Failed));
        let run = |s: &Spec, d| fail.run(s, d);
        assert_eq!(
            jump(&run, &all_host(), &t, true, None),
            Err(JumpError::Failed)
        );
        assert_eq!(fail.calls.borrow().len(), 1);
    }

    #[test]
    fn fallback_front_and_copy() {
        let rec = Rec::new(|_, _| Ok(vec![]));
        let run = |s: &Spec, d| rec.run(s, d);
        let r = jump(
            &run,
            &all_host(),
            &target(json!({"program": "ghostty"})),
            true,
            Some("claude attach e93a"),
        );
        assert_eq!(
            r,
            Ok(Jumped::Fallback {
                app: Some("Ghostty"),
                front: true,
                command: Some("claude attach e93a".into()),
                copied: true,
            })
        );
        let c = rec.calls.borrow();
        assert_eq!(c.len(), 2);
        assert_eq!(
            (c[0].0.as_str(), c[0].3, c[0].4),
            ("open", true, TOOL_TIMEOUT)
        );
        assert_eq!(c[0].1, ["-b", "com.mitchellh.ghostty"]);
        assert_eq!(
            (c[1].0.as_str(), c[1].2.as_deref(), c[1].3, c[1].4),
            (
                "pbcopy",
                Some(b"claude attach e93a".as_slice()),
                true,
                COPY_TIMEOUT
            )
        );
    }

    #[test]
    fn vscode_brings_no_app_forward() {
        let rec = Rec::new(|_, _| Ok(vec![]));
        let run = |s: &Spec, d| rec.run(s, d);
        let r = jump(
            &run,
            &all_host(),
            &target(json!({"program": "vscode"})),
            true,
            Some("claude attach e93a"),
        );
        assert_eq!(
            r,
            Ok(Jumped::Fallback {
                app: None,
                front: false,
                command: Some("claude attach e93a".into()),
                copied: true,
            })
        );
        let c = rec.calls.borrow();
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].0, "pbcopy");
    }

    #[test]
    fn nothing_to_do_runs_nothing() {
        let rec = Rec::new(|_, _| Ok(vec![]));
        let run = |s: &Spec, d| rec.run(s, d);
        assert_eq!(
            jump(
                &run,
                &all_host(),
                &target(json!({"program": "vscode"})),
                true,
                None
            ),
            Err(JumpError::Unsupported)
        );
        let mut linux = all_host();
        linux.mac = false;
        assert_eq!(
            jump(
                &run,
                &linux,
                &target(json!({"program": "ghostty"})),
                true,
                None
            ),
            Err(JumpError::Unsupported)
        );
        assert!(rec.calls.borrow().is_empty());
    }

    #[test]
    fn linux_without_display_copies_nothing() {
        let rec = Rec::new(|_, _| Ok(vec![]));
        let run = |s: &Spec, d| rec.run(s, d);
        let mut linux = all_host();
        linux.mac = false;
        let r = jump(
            &run,
            &linux,
            &target(json!({"program": "ghostty"})),
            true,
            Some("claude attach e93a"),
        );
        assert_eq!(
            r,
            Ok(Jumped::Fallback {
                app: None,
                front: false,
                command: Some("claude attach e93a".into()),
                copied: false,
            })
        );
        assert!(rec.calls.borrow().is_empty());
    }

    #[test]
    fn xclip_runs_quiet() {
        let rec = Rec::new(|_, _| Ok(vec![]));
        let run = |s: &Spec, d| rec.run(s, d);
        let h = Host {
            mac: false,
            found: vec!["xclip"],
            wayland: false,
            display: true,
        };
        assert!(copy_text(&run, &h, "claude attach e93a"));
        let c = rec.calls.borrow();
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].0, "xclip");
        assert_eq!(c[0].1, ["-selection", "clipboard"]);
        assert_eq!(c[0].2.as_deref(), Some(b"claude attach e93a".as_slice()));
        assert!(c[0].3);
    }

    #[test]
    fn open_tab_exact_args() {
        let all = all_host();
        let cwd = "/home/u/api";
        let claude = "/opt/fake/claude";
        let sid = "l-2";

        let rec = Rec::new(|_, _| Ok(vec![]));
        let run = |s: &Spec, d| rec.run(s, d);
        assert_eq!(
            open_tab(
                &run,
                &all,
                &target(json!({"tmux_pane": "%7", "tmux_socket": "/tmp/s"})),
                cwd,
                claude,
                sid
            ),
            Ok(Method::Tmux)
        );
        assert_eq!(
            rec.calls.borrow()[0].1,
            [
                "-S",
                "/tmp/s",
                "new-window",
                "-c",
                cwd,
                "--",
                claude,
                "-r",
                sid
            ]
        );

        let rec = Rec::new(|_, _| Ok(vec![]));
        let run = |s: &Spec, d| rec.run(s, d);
        assert_eq!(
            open_tab(
                &run,
                &all,
                &target(json!({"program": "WezTerm", "wezterm_pane": "3"})),
                cwd,
                claude,
                sid
            ),
            Ok(Method::Wezterm)
        );
        let c = rec.calls.borrow();
        assert_eq!(c[0].0, "wezterm");
        assert_eq!(
            c[0].1,
            ["cli", "spawn", "--cwd", cwd, "--", claude, "-r", sid]
        );
        assert_eq!(c[1].0, "open");
        assert_eq!(c[1].1, ["-b", "com.github.wez.wezterm"]);

        let rec = Rec::new(|_, _| Ok(vec![]));
        let run = |s: &Spec, d| rec.run(s, d);
        assert_eq!(
            open_tab(
                &run,
                &all,
                &target(json!({"kitty_window": "1", "kitty_listen_on": "unix:/tmp/k"})),
                cwd,
                claude,
                sid
            ),
            Ok(Method::Kitty)
        );
        let c = rec.calls.borrow();
        assert_eq!(c[0].0, "kitty");
        assert_eq!(
            c[0].1,
            [
                "@",
                "--to",
                "unix:/tmp/k",
                "launch",
                "--type=tab",
                "--cwd",
                cwd,
                claude,
                "-r",
                sid
            ]
        );
        assert_eq!(c[1].0, "open");
        assert_eq!(c[1].1, ["-b", "net.kovidgoyal.kitty"]);

        for t in [
            target(json!({"program": "iTerm.app", "iterm_session": "w0t0p0:AB"})),
            target(json!({"program": "Apple_Terminal", "tty": "/dev/ttys004"})),
            target(json!({"program": "ghostty"})),
            target(json!({})),
        ] {
            let rec = Rec::new(|_, _| Ok(vec![]));
            let run = |s: &Spec, d| rec.run(s, d);
            assert_eq!(
                open_tab(&run, &all, &t, cwd, claude, sid),
                Err(JumpError::Unsupported)
            );
            assert!(rec.calls.borrow().is_empty());
        }
    }

    /// I-3, RF-7b: tmux expands `new-window -c` as a format, so `#T` would
    /// become the pane title and `#(…)` would run a command. `##` is tmux's
    /// literal `#`, except right before `[`, where tmux keeps the `#` run as
    /// it is; and tmux splits commands at an argument that ends in `;`. tmux
    /// gets no folder it can't take literally: `unsupported`, nothing runs.
    /// WezTerm and kitty take every folder as it is.
    #[test]
    fn open_tab_tmux_folder_is_literal() {
        let all = all_host();
        let claude = "/opt/fake/claude";
        let sid = "l-2";
        let tmux = target(json!({"tmux_pane": "%7"}));
        for (cwd, tmux_c) in [
            ("/home/u/C#Tools", Some("/home/u/C##Tools")),
            ("/home/u/#(x)", Some("/home/u/##(x)")),
            (
                "/home/u/C#x/#(id)/#{pane_id}",
                Some("/home/u/C##x/##(id)/##{pane_id}"),
            ),
            ("/home/u/x;y", Some("/home/u/x;y")),
            ("/home/u/api", Some("/home/u/api")),
            ("/home/u/a#[b]", None),
            ("/home/u/a##[b", None),
            ("/home/u/x;", None),
        ] {
            let rec = Rec::new(|_, _| Ok(vec![]));
            let run = |s: &Spec, d| rec.run(s, d);
            let got = open_tab(&run, &all, &tmux, cwd, claude, sid);
            match tmux_c {
                Some(c) => {
                    assert_eq!(got, Ok(Method::Tmux), "{cwd}");
                    assert_eq!(new_tab_method(&tmux, &all, cwd), Some(Method::Tmux));
                    assert_eq!(
                        rec.calls.borrow()[0].1,
                        ["new-window", "-c", c, "--", claude, "-r", sid],
                        "{cwd}"
                    );
                }
                None => {
                    assert_eq!(got, Err(JumpError::Unsupported), "{cwd}");
                    assert_eq!(new_tab_method(&tmux, &all, cwd), None, "{cwd}");
                    assert!(rec.calls.borrow().is_empty(), "{cwd}");
                }
            }

            let rec = Rec::new(|_, _| Ok(vec![]));
            let run = |s: &Spec, d| rec.run(s, d);
            let t = target(json!({"program": "WezTerm", "wezterm_pane": "3"}));
            assert_eq!(
                open_tab(&run, &all, &t, cwd, claude, sid),
                Ok(Method::Wezterm)
            );
            assert_eq!(
                rec.calls.borrow()[0].1,
                ["cli", "spawn", "--cwd", cwd, "--", claude, "-r", sid]
            );

            let rec = Rec::new(|_, _| Ok(vec![]));
            let run = |s: &Spec, d| rec.run(s, d);
            let t = target(json!({"kitty_window": "1", "kitty_listen_on": "unix:/tmp/k"}));
            assert_eq!(
                open_tab(&run, &all, &t, cwd, claude, sid),
                Ok(Method::Kitty)
            );
            assert_eq!(
                rec.calls.borrow()[0].1,
                [
                    "@",
                    "--to",
                    "unix:/tmp/k",
                    "launch",
                    "--type=tab",
                    "--cwd",
                    cwd,
                    claude,
                    "-r",
                    sid
                ]
            );
        }
    }
}
