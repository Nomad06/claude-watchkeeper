use serde_json::{Map, Value};

/// The `terminal` object (spec: states-and-data §3). Pure: reads only through `env`.
/// Only fields that have a value are emitted.
pub fn terminal_info(
    env: &dyn Fn(&str) -> Option<String>,
    tty: Option<String>,
) -> Map<String, Value> {
    let get = |k: &str| env(k).filter(|v| !v.is_empty());
    let mut m = Map::new();
    let mut put = |k: &str, v: Option<String>| {
        if let Some(v) = v {
            m.insert(k.to_string(), Value::String(v));
        }
    };
    let program = get("TERM_PROGRAM");
    put("program", program.clone());
    put("tty", tty);
    if let Some(t) = get("TMUX") {
        put("tmux_pane", get("TMUX_PANE"));
        let socket = t.split(',').next().unwrap_or("");
        put("tmux_socket", bounded(socket));
    }
    put("iterm_session", get("ITERM_SESSION_ID"));
    put("apple_terminal_session", get("TERM_SESSION_ID"));
    put("wezterm_pane", get("WEZTERM_PANE"));
    put("kitty_window", get("KITTY_WINDOW_ID"));
    put(
        "kitty_listen_on",
        get("KITTY_LISTEN_ON").and_then(|v| bounded(&v)),
    );
    put("label", label(&program, &get));
    m
}

/// A value worth recording: non-empty and at most 1024 bytes.
fn bounded(v: &str) -> Option<String> {
    (!v.is_empty() && v.len() <= 1024).then(|| v.to_string())
}

fn label(program: &Option<String>, get: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let kitty = || get("KITTY_WINDOW_ID").map(|w| format!("kitty · window {w}"));
    match program.as_deref() {
        None => kitty(),
        Some("iTerm.app") => Some(match get("ITERM_SESSION_ID").and_then(|s| iterm_tab(&s)) {
            Some(t) => format!("iTerm2 · tab {}", t.saturating_add(1)),
            None => "iTerm2".to_string(),
        }),
        Some("Apple_Terminal") => Some("Terminal".into()),
        Some("WezTerm") => Some(match get("WEZTERM_PANE") {
            Some(p) => format!("WezTerm · pane {p}"),
            None => "WezTerm".into(),
        }),
        Some("ghostty") => Some("Ghostty".into()),
        Some("vscode") => Some("VS Code".into()),
        Some(p) => kitty().or_else(|| Some(p.to_string())),
    }
}

/// Tab number `t` from `w<d>t<d>p<d>[:…]`.
fn iterm_tab(s: &str) -> Option<u64> {
    let s = s.split(':').next()?;
    let rest = s.strip_prefix('w')?;
    let (w, rest) = rest.split_once('t')?;
    let (t, p) = rest.split_once('p')?;
    let digits = |x: &str| !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit());
    if digits(w) && digits(t) && digits(p) {
        t.parse().ok()
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iterm_tab_does_not_overflow() {
        let t = with(&[
            ("TERM_PROGRAM", "iTerm.app"),
            ("ITERM_SESSION_ID", "w0t18446744073709551615p0:X"),
        ]);
        assert_eq!(t["label"], "iTerm2 · tab 18446744073709551615");
    }

    #[test]
    fn iterm_label() {
        let env = |k: &str| match k {
            "TERM_PROGRAM" => Some("iTerm.app".into()),
            "ITERM_SESSION_ID" => Some("w0t2p0:6F1C".into()),
            _ => None,
        };
        let t = terminal_info(&env, Some("/dev/ttys004".into()));
        assert_eq!(t["label"], "iTerm2 · tab 3");
        assert_eq!(t["iterm_session"], "w0t2p0:6F1C");
        assert_eq!(t["tty"], "/dev/ttys004");
    }

    #[test]
    fn tmux_pane_only_inside_tmux() {
        let env = |k: &str| (k == "TMUX_PANE").then(|| "%12".to_string());
        assert!(terminal_info(&env, None).get("tmux_pane").is_none());
        let env = |k: &str| match k {
            "TMUX_PANE" => Some("%12".to_string()),
            "TMUX" => Some("/tmp/tmux-1/default,1,0".to_string()),
            _ => None,
        };
        assert_eq!(terminal_info(&env, None)["tmux_pane"], "%12");
    }

    #[test]
    fn records_tmux_socket_and_kitty_socket() {
        let t = with(&[("TMUX", "/tmp/tmux-501/work,1234,0"), ("TMUX_PANE", "%12")]);
        assert_eq!(t["tmux_socket"], "/tmp/tmux-501/work");
        assert_eq!(t["tmux_pane"], "%12");
        let t = with(&[("TMUX_PANE", "%12")]);
        assert!(t.get("tmux_socket").is_none() && t.get("tmux_pane").is_none());
        let t = with(&[
            ("KITTY_LISTEN_ON", "unix:/tmp/kitty-77"),
            ("KITTY_WINDOW_ID", "1"),
        ]);
        assert_eq!(t["kitty_listen_on"], "unix:/tmp/kitty-77");
        assert_eq!(t["label"], "kitty · window 1");
        let long = "unix:/".to_string() + &"a".repeat(1994);
        let env = |k: &str| (k == "KITTY_LISTEN_ON").then(|| long.clone());
        assert!(terminal_info(&env, None).get("kitty_listen_on").is_none());
    }

    fn with(pairs: &'static [(&'static str, &'static str)]) -> Map<String, Value> {
        let env = move |k: &str| pairs.iter().find(|p| p.0 == k).map(|p| p.1.to_string());
        terminal_info(&env, None)
    }

    #[test]
    fn labels_by_program() {
        assert_eq!(
            with(&[("TERM_PROGRAM", "Apple_Terminal")])["label"],
            "Terminal"
        );
        assert_eq!(
            with(&[("TERM_PROGRAM", "WezTerm"), ("WEZTERM_PANE", "3")])["label"],
            "WezTerm · pane 3"
        );
        assert_eq!(with(&[("TERM_PROGRAM", "ghostty")])["label"], "Ghostty");
        assert_eq!(with(&[("TERM_PROGRAM", "vscode")])["label"], "VS Code");
        assert_eq!(
            with(&[("KITTY_WINDOW_ID", "1")])["label"],
            "kitty · window 1"
        );
        assert_eq!(with(&[("TERM_PROGRAM", "Foo")])["label"], "Foo");
    }

    #[test]
    fn fallbacks_and_no_nulls() {
        let t = with(&[("TERM_PROGRAM", "iTerm.app"), ("ITERM_SESSION_ID", "bogus")]);
        assert_eq!(t["label"], "iTerm2");
        assert!(with(&[]).is_empty());
    }
}
