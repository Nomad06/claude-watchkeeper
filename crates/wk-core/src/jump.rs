//! Terminal jump capabilities, target validation, and host probing.
//! Spec: `docs/build/IMPLEMENTATION.md` §6 and `docs/build/spec/states-and-data.md` §3–4.

use crate::client::SOCK_MAX;
use crate::copy;
use crate::fmt;
use crate::sessions::{List, Session};
use serde_json::{Map, Value};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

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

/// Pure jump capability (IMPLEMENTATION.md §6 precedence).
pub fn method(t: &Target, h: &Host, listed: bool) -> Option<Method> {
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
    if t.program.as_deref() == Some("Apple_Terminal")
        && t.tty.is_some()
        && h.mac
        && h.has("osascript")
        && listed
    {
        return Some(Method::Terminal);
    }
    if t.program.as_deref() == Some("WezTerm") && t.wezterm_pane.is_some() && h.has("wezterm") {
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
                &target(json!({"program": "tmux", "tmux_pane": "%7"})),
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
                &target(json!({"program": "WezTerm", "wezterm_pane": "3"})),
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
        assert_eq!(jump_of("term"), Some(Method::Terminal));

        // Without a good poll listing, Terminal.app gets None even with a live file.
        let mut unlisted = build(&inp, Err(crate::problems::claude_cannot_list()));
        fill(&mut unlisted, &all);
        assert_eq!(
            unlisted
                .sessions
                .iter()
                .find(|s| s.sid == "term")
                .unwrap()
                .jump,
            None
        );
        assert_eq!(
            unlisted
                .sessions
                .iter()
                .find(|s| s.sid == "live")
                .unwrap()
                .jump,
            Some(Method::Tmux)
        );
    }
}
