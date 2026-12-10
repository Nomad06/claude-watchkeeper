mod common;

use common::{fixture, Fixture};
use serde_json::json;

fn run(fx: &Fixture, args: &[&str], env: &[(&str, &str)]) -> (i32, String, String) {
    let mut c = fx.cmd(args);
    c.env("NO_COLOR", "1");
    for (k, v) in env {
        c.env(k, v);
    }
    let o = c.output().unwrap();
    (
        o.status.code().unwrap(),
        String::from_utf8(o.stdout).unwrap(),
        String::from_utf8(o.stderr).unwrap(),
    )
}

fn calls_empty(fx: &Fixture) -> bool {
    std::fs::read_dir(fx.dir.join("calls")).map_or(true, |mut d| d.next().is_none())
}

#[test]
fn jump_by_sid_short_and_folder() {
    let fx = fixture();
    let want_out = "→ infra · nightly backup job — waited 41m\n  switching to tmux ops:1 …\n";
    let want_calls = [
        "display-message -p -t %7 #{pane_tty}",
        "switch-client -t %7",
        "select-window -t %7",
        "select-pane -t %7",
    ];
    for (i, arg) in ["1f9d03ac-85b7-4a2e-9d14-6c0e3b8f7a52", "1f9d", "infra"]
        .iter()
        .enumerate()
    {
        let (code, out, err) = run(&fx, &["jump", arg], &[]);
        assert_eq!((code, out.as_str(), err.as_str()), (0, want_out, ""));
        assert_eq!(fx.calls_of("tmux").len(), (i + 1) * 4);
        assert_eq!(&fx.calls_of("tmux")[i * 4..], want_calls);
    }
}

#[test]
fn jump_fallback_ghostty() {
    let fx = fixture();
    #[cfg(target_os = "macos")]
    {
        let (code, out, err) = run(&fx, &["jump", "api"], &[]);
        assert_eq!(code, 0);
        assert!(err.is_empty());
        assert_eq!(fx.calls_of("open"), ["-b com.mitchellh.ghostty"]);
        assert_eq!(
            std::fs::read_to_string(fx.dir.join("calls/pbcopy.in")).unwrap(),
            "claude attach e93a"
        );
        assert_eq!(
            out,
            "→ api · flaky reconnect test\n  can't switch to Ghostty · brought Ghostty to the front\n  copied: claude attach e93a\n"
        );
    }
    #[cfg(not(target_os = "macos"))]
    {
        let (code, out, err) = run(&fx, &["jump", "api"], &[("DISPLAY", ":0")]);
        assert_eq!(code, 0);
        assert!(err.is_empty());
        assert_eq!(fx.calls_of("xclip"), ["-selection clipboard"]);
        assert_eq!(
            std::fs::read_to_string(fx.dir.join("calls/xclip.in")).unwrap(),
            "claude attach e93a"
        );
        assert_eq!(
            out,
            "→ api · flaky reconnect test\n  can't switch to Ghostty\n  copied: claude attach e93a\n"
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn jump_iterm_exact_args() {
    let fx = fixture();
    fx.script("osascript", "echo ok");
    let (code, out, err) = run(&fx, &["jump", "docs"], &[]);
    assert_eq!(code, 0);
    assert!(err.is_empty());
    let calls = fx.calls_of("osascript");
    assert_eq!(calls.len(), 1);
    assert!(calls[0].ends_with(" 5E1B0C6A-7D2F-4A39-9B84-3C6F1D0E2A57"));
    assert!(!fx.dir.join("sent.log").exists());
    assert_eq!(out.lines().nth(1), Some("  switching to iTerm2 · tab 3 …"));
}

#[test]
fn jump_ended_is_gone() {
    let fx = fixture();
    let sid = "aaaa0000-0000-4000-8000-000000000010";
    fx.set_agents(&json!([{"sessionId": sid, "cwd": "/w/ended", "status": "idle"}]).to_string());
    fx.add_session(
        sid,
        &json!({
            "state": "ended",
            "mission": "old task",
            "terminal": {"program": "tmux", "tmux_pane": "%7", "label": "tmux ops:1"}
        })
        .to_string(),
    );
    let (code, out, _) = run(&fx, &["jump", sid], &[]);
    assert_eq!(code, 1);
    assert_eq!(out.lines().nth(1), Some("  can't find tmux ops:1 anymore"));
    assert!(calls_empty(&fx));
}

#[cfg(target_os = "macos")]
#[test]
fn jump_terminal_unlisted_falls_back() {
    let fx = fixture();
    let sid = "aaaa0000-0000-4000-8000-000000000011";
    fx.claude_fails();
    fx.add_session(
        sid,
        &json!({
            "state": "needs-you",
            "cwd": "/w/term",
            "mission": "wait",
            "terminal": {"program": "Apple_Terminal", "tty": "/dev/ttys004"}
        })
        .to_string(),
    );
    let (code, out, _) = run(&fx, &["jump", sid], &[]);
    assert_eq!(code, 0);
    assert!(out.contains("brought Terminal to the front"), "{out}");
    assert!(fx.calls_of("osascript").is_empty());
    assert_eq!(fx.calls_of("open"), ["-b com.apple.Terminal"]);
}

#[test]
fn jump_wezterm_exact_args() {
    let fx = fixture();
    let sid = "aaaa0000-0000-4000-8000-000000000012";
    fx.set_agents(&json!([{"sessionId": sid, "cwd": "/w/wz", "status": "idle"}]).to_string());
    fx.add_session(
        sid,
        &json!({
            "state": "idle",
            "mission": "wz",
            "terminal": {"program": "WezTerm", "wezterm_pane": "3", "tty": "/dev/ttys007"}
        })
        .to_string(),
    );
    fx.script(
        "wezterm",
        "case \"$*\" in *list*) echo '[{\"pane_id\":3,\"tty_name\":\"/dev/ttys007\"}]';; esac",
    );
    let (code, _, _) = run(&fx, &["jump", sid], &[]);
    assert_eq!(code, 0);
    assert_eq!(
        fx.calls_of("wezterm"),
        ["cli list --format json", "cli activate-pane --pane-id 3"]
    );
    #[cfg(target_os = "macos")]
    assert_eq!(fx.calls_of("open"), ["-b com.github.wez.wezterm"]);
}

#[test]
fn jump_kitty_exact_args() {
    let fx = fixture();
    let sid = "aaaa0000-0000-4000-8000-000000000013";
    fx.set_agents(&json!([{"sessionId": sid, "cwd": "/w/kt", "status": "idle"}]).to_string());
    fx.add_session(
        sid,
        &json!({
            "state": "idle",
            "mission": "kt",
            "terminal": {"kitty_window": "1", "kitty_listen_on": "unix:/tmp/kitty-77"}
        })
        .to_string(),
    );
    let (code, _, _) = run(&fx, &["jump", sid], &[]);
    assert_eq!(code, 0);
    assert_eq!(
        fx.calls_of("kitty"),
        ["@ --to unix:/tmp/kitty-77 focus-window --match id:1"]
    );
    #[cfg(target_os = "macos")]
    assert_eq!(fx.calls_of("open"), ["-b net.kovidgoyal.kitty"]);
}

#[test]
fn jump_two_sessions_in_one_folder() {
    let fx = fixture();
    let now: i64 = fx.now.parse().unwrap();
    let s1 = "aaaa0000-0000-4000-8000-000000000021";
    let s2 = "aaaa0000-0000-4000-8000-000000000022";
    fx.set_agents(
        &json!([
            {"sessionId": s2, "cwd": "/home/u/twin", "status": "waiting"},
            {"sessionId": s1, "cwd": "/home/u/twin", "status": "waiting"}
        ])
        .to_string(),
    );
    fx.add_session(
        s1,
        &json!({
            "state": "needs-you",
            "mission": "older",
            "turn_ended_at": now - 600,
            "terminal": {"program": "tmux", "tmux_pane": "%21"}
        })
        .to_string(),
    );
    fx.add_session(
        s2,
        &json!({
            "state": "needs-you",
            "mission": "newer",
            "turn_ended_at": now - 60,
            "terminal": {"program": "tmux", "tmux_pane": "%22"}
        })
        .to_string(),
    );
    let (code, _, _) = run(&fx, &["jump", "twin"], &[]);
    assert_eq!(code, 0);
    let calls = fx.calls_of("tmux");
    assert!(calls.iter().any(|l| l == "select-pane -t %21"), "{calls:?}");
    assert!(!calls.iter().any(|l| l.contains("%22")), "{calls:?}");
}

#[test]
fn jump_failure_words() {
    let fx = fixture();
    fx.script("tmux", "case \"$*\" in *switch-client*) exit 1;; esac");
    let (code, out, _) = run(&fx, &["jump", "infra"], &[]);
    assert_eq!(code, 1);
    assert_eq!(
        out.lines().nth(2),
        Some("  no tmux client is attached · attach with: tmux attach -t %7")
    );

    let fx2 = fixture();
    fx2.script("tmux", "case \"$*\" in *display-message*) exit 1;; esac");
    let (code, out, _) = run(&fx2, &["jump", "infra"], &[]);
    assert_eq!(code, 1);
    assert_eq!(out.lines().nth(2), Some("  can't find tmux ops:1 anymore"));
}

#[test]
fn jump_no_match() {
    let fx = fixture();
    for arg in ["nope", "../x", "", "-t"] {
        let (code, out, err) = run(&fx, &["jump", arg], &[]);
        assert_eq!(code, 1, "{arg:?}");
        assert!(out.is_empty(), "{arg:?}");
        assert_eq!(err, format!("No session matches {arg}.\n"));
    }
    assert!(calls_empty(&fx));
}
