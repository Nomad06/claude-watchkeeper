mod common;

use common::{fixture, Fixture};
use serde_json::Value;

fn run(fx: &Fixture, args: &[&str], env: &[(&str, &str)]) -> (i32, String) {
    let mut c = fx.cmd(args);
    for (k, v) in env {
        c.env(k, v);
    }
    let o = c.output().unwrap();
    (
        o.status.code().unwrap(),
        String::from_utf8(o.stdout).unwrap(),
    )
}

fn expected(fx: &Fixture, name: &str) -> String {
    std::fs::read_to_string(fx.dir.join("expected").join(name)).unwrap()
}

const PLAIN: &[(&str, &str)] = &[("NO_COLOR", "1")];

#[test]
fn status_golden() {
    let fx = fixture();
    assert_eq!(
        run(&fx, &["status"], PLAIN),
        (0, expected(&fx, "status.txt"))
    );
}

#[test]
fn status_all_golden() {
    let fx = fixture();
    assert_eq!(
        run(&fx, &["status", "--all"], PLAIN),
        (0, expected(&fx, "status-all.txt"))
    );
}

#[test]
fn next_golden() {
    let fx = fixture();
    assert_eq!(run(&fx, &["next"], PLAIN), (0, expected(&fx, "next.txt")));
    assert_eq!(
        fx.calls_of("tmux"),
        [
            "display-message -p -t %7 #{pane_tty}",
            "switch-client -t %7",
            "select-window -t %7",
            "select-pane -t %7",
        ]
    );
}

#[test]
fn status_color_golden() {
    let fx = fixture();
    let got = run(&fx, &["status"], &[("CLICOLOR_FORCE", "1")]);
    assert_eq!(got, (0, expected(&fx, "status-color.txt")));
}

#[test]
fn next_color_bolds_the_folder_and_dims_the_wait() {
    let fx = fixture();
    let (_, out) = run(&fx, &["next"], &[("CLICOLOR_FORCE", "1")]);
    assert_eq!(
        out,
        "→ \x1b[1minfra\x1b[22m · nightly backup job \x1b[38;5;102m— waited 41m\x1b[39m\n  \x1b[38;5;102mswitching to tmux ops:1 …\x1b[39m\n"
    );
}

/// True when every ESC byte starts one of our codes.
fn only_our_codes(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] != 0x1b {
            i += 1;
            continue;
        }
        let rest = &s[i + 1..];
        let ok = ["[39m", "[1m", "[22m"].iter().any(|c| rest.starts_with(c))
            || ["[38;5;", "[38;2;"].iter().any(|p| {
                rest.strip_prefix(p).is_some_and(|r| {
                    let end = r.find('m').unwrap_or(0);
                    end > 0
                        && r[..end]
                            .split(';')
                            .all(|n| !n.is_empty() && n.bytes().all(|d| d.is_ascii_digit()))
                        && r[..end].split(';').count() == if *p == "[38;5;" { 1 } else { 3 }
                })
            });
        if !ok {
            return false;
        }
        i += 1;
    }
    true
}

#[test]
fn hostile_text_is_cleaned() {
    let fx = fixture();
    let mut agents: Vec<Value> =
        serde_json::from_str(&std::fs::read_to_string(fx.dir.join("agents.json")).unwrap())
            .unwrap();
    agents.push(serde_json::json!({"pid": 4201, "cwd": "/tmp/x\u{1b}[2Jy", "kind": "interactive",
        "sessionId": "aaaa0000-0000-4000-8000-000000000001", "id": "aaaa", "name": "ok", "status": "waiting"}));
    agents.push(serde_json::json!({"pid": 4202, "cwd": "/tmp/plain", "kind": "interactive",
        "sessionId": "aaaa0000-0000-4000-8000-000000000002", "id": "bbbb", "name": "n\u{1b}[2Jm\nx", "status": "waiting"}));
    fx.set_agents(&serde_json::to_string(&agents).unwrap());
    fx.add_session(
        "aaaa0000-0000-4000-8000-000000000001",
        &serde_json::json!({"state": "needs-you", "mission": "a\u{1b}]0;pwn\u{7}b", "turn_ended_at": 1764847000}).to_string(),
    );
    fx.add_session(
        "1f9d03ac-85b7-4a2e-9d14-6c0e3b8f7a52",
        &serde_json::json!({
            "state": "blocked",
            "mission": "nightly backup job",
            "next": "needs S3 write access",
            "turn_ended_at": 1764845460,
            "terminal": {"program": "tmux", "tmux_pane": "%7", "label": "x\u{1b}]0;pwn\u{7}y"}
        })
        .to_string(),
    );
    let (code, plain) = run(&fx, &["status", "--all"], PLAIN);
    assert_eq!(code, 0);
    assert!(!plain.bytes().any(|b| b == 0x1b || b == 0x07), "{plain:?}");
    assert!(plain.contains("n [2Jm x"), "{plain}");
    assert!(plain.contains("a ]0;pwn b"), "{plain}");
    assert!(plain.contains("x [2Jy"), "{plain}");
    let (_, colored) = run(&fx, &["status", "--all"], &[("CLICOLOR_FORCE", "1")]);
    assert!(colored.contains('\x1b'));
    assert!(only_our_codes(&colored), "{colored:?}");
    assert!(!colored.bytes().any(|b| b == 0x07));
    let (_, next) = run(&fx, &["next"], &[("CLICOLOR_FORCE", "1")]);
    assert!(only_our_codes(&next), "{next:?}");
    assert!(!next.bytes().any(|b| b == 0x07));
    let (_, next_plain) = run(&fx, &["next"], PLAIN);
    assert_eq!(
        next_plain.lines().nth(1),
        Some("  switching to x ]0;pwn y …")
    );
}

#[test]
fn scanner_rejects_foreign_codes() {
    assert!(only_our_codes("\x1b[38;5;1mx\x1b[39m"));
    assert!(only_our_codes("\x1b[38;2;1;2;3mx\x1b[39m\x1b[1m\x1b[22m"));
    assert!(!only_our_codes("\x1b[2J"));
    assert!(!only_our_codes("\x1b]0;t\x07"));
    assert!(!only_our_codes("\x1b[38;5;1;2m"));
}

#[test]
fn status_shows_problem_and_files() {
    let fx = fixture();
    fx.claude_fails();
    let (code, out) = run(&fx, &["status"], PLAIN);
    assert_eq!(code, 0);
    let mut lines = out.lines();
    assert_eq!(
        lines.next(),
        Some("! Claude Code can't list sessions · claude update")
    );
    assert!(lines.next().unwrap().contains("docs"), "{out}");
    let (code, json) = run(&fx, &["status", "--json"], &[]);
    assert_eq!(code, 0);
    let v: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["problems"][0]["id"], "claude_cannot_list");
    assert_eq!(v["sessions"].as_array().unwrap().len(), 7);
}

#[test]
fn status_json_has_sessions_and_problems() {
    let fx = fixture();
    let (_, json) = run(&fx, &["status", "--json"], &[]);
    let v: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["sessions"].as_array().unwrap().len(), 8);
    assert_eq!(v["problems"].as_array().unwrap().len(), 1);
    assert_eq!(v["problems"][0]["id"], "sessions_before_install");
}

#[test]
fn status_empty() {
    let fx = fixture();
    fx.set_agents("[]");
    for f in std::fs::read_dir(fx.data().join("sessions")).unwrap() {
        std::fs::remove_file(f.unwrap().path()).unwrap();
    }
    assert_eq!(
        run(&fx, &["status"], PLAIN),
        (0, "No Claude Code sessions running\n".to_string())
    );
}

#[test]
fn next_none() {
    let fx = fixture();
    fx.set_agents("[]");
    for f in std::fs::read_dir(fx.data().join("sessions")).unwrap() {
        std::fs::remove_file(f.unwrap().path()).unwrap();
    }
    assert_eq!(
        run(&fx, &["next"], PLAIN),
        (0, "Nothing needs you right now.\n".to_string())
    );
    assert!(
        std::fs::read_dir(fx.dir.join("calls")).map_or(true, |mut d| d.next().is_none()),
        "no fake called"
    );
}

#[test]
fn next_without_a_wait_time_omits_it() {
    let fx = fixture();
    fx.set_agents(r#"[{"cwd":"/w/lone","sessionId":"aaaa0000-0000-4000-8000-000000000003","name":"lone","status":"waiting"}]"#);
    for f in std::fs::read_dir(fx.data().join("sessions")).unwrap() {
        std::fs::remove_file(f.unwrap().path()).unwrap();
    }
    let (code, out) = run(&fx, &["next"], PLAIN);
    assert_eq!(code, 1);
    assert_eq!(out, "→ lone · lone\n  can't switch to its terminal\n");
    assert!(
        std::fs::read_dir(fx.dir.join("calls")).map_or(true, |mut d| d.next().is_none()),
        "no calls/* file"
    );
}

#[test]
fn the_fixture_pins_its_fake_claude() {
    let fx = fixture();
    // A failing `claude` first on PATH must not matter: the variable wins.
    let other = fx.dir.join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("claude"), "#!/bin/bash\nexit 1\n").unwrap();
    std::fs::set_permissions(
        other.join("claude"),
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    let path = format!("{}:/usr/bin:/bin", other.display());
    let (code, out) = run(&fx, &["status", "--json"], &[("PATH", &path)]);
    assert_eq!(code, 0);
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["sessions"].as_array().unwrap().len(), 8);
    assert!(v["problems"]
        .as_array()
        .unwrap()
        .iter()
        .all(|p| p["id"] != "claude_cannot_list"));
}

fn write_cache(fx: &Fixture, text: &str) {
    let state = fx.data().join("state");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(state.join("status.cache"), text).unwrap();
}

fn warm(fx: &Fixture) {
    assert_eq!(run(fx, &["status"], PLAIN).0, 0);
}

#[test]
fn tmux_and_prompt_golden() {
    let fx = fixture();
    warm(&fx);
    assert_eq!(
        run(&fx, &["status", "--tmux"], &[]),
        (0, expected(&fx, "tmux.txt"))
    );
    assert_eq!(
        run(&fx, &["status", "--prompt"], &[]),
        (0, expected(&fx, "prompt-zsh.txt"))
    );
    assert_eq!(
        run(&fx, &["status", "--prompt=plain"], &[]),
        (0, "▲2 ■1\n".to_string())
    );
    assert_eq!(
        run(&fx, &["status", "--prompt"], PLAIN),
        (0, "▲2 ■1\n".to_string())
    );
    let (_, bash) = run(&fx, &["status", "--prompt=bash"], &[]);
    assert!(bash.starts_with("\x01\x1b[38;5;215m\x02▲2\x01\x1b[39m\x02 "));
}

#[test]
fn tmux_prints_counts_only() {
    let fx = fixture();
    fx.add_session(
        "aaaa0000-0000-4000-8000-000000000009",
        r##"{"state": "needs-you", "mission": "#[fg=red]x", "turn_ended_at": 1764847000}"##,
    );
    fx.add_session(
        "aaaa0000-0000-4000-8000-00000000000a",
        r##"{"state": "blocked", "mission": "#(touch pwned)", "turn_ended_at": 1764847000}"##,
    );
    warm(&fx);
    let (code, out) = run(&fx, &["status", "--tmux"], &[]);
    assert_eq!(code, 0);
    assert!(!out.is_empty());
    assert!(!out.contains("#("), "{out}");
    for part in out.split("#[").skip(1) {
        assert!(
            part.starts_with("fg=#") || part.starts_with("default]"),
            "{out}"
        );
    }
    assert!(!fx.dir.join("pwned").exists());
}

#[test]
fn warm_cache_never_calls_claude() {
    let fx = fixture();
    warm(&fx);
    assert_eq!(fx.calls(), 1);
    for _ in 0..20 {
        run(&fx, &["status", "--tmux"], &[]);
        run(&fx, &["status", "--prompt"], &[]);
    }
    assert_eq!(fx.calls(), 1);
}

fn stale_text(fx: &Fixture) -> String {
    let now: i64 = fx.now.parse().unwrap();
    format!("1 {} 2 1 2 3 1 4 0\n", now - 60)
}

#[test]
fn stale_cache_refreshes_once() {
    let fx = fixture();
    write_cache(&fx, &stale_text(&fx));
    let start = std::time::Instant::now();
    let kids: Vec<_> = (0..5)
        .map(|_| {
            let mut c = fx.cmd(&["status", "--tmux"]);
            c.env("FAKE_SLEEP", "1");
            std::thread::spawn(move || c.output().unwrap())
        })
        .collect();
    for k in kids {
        let o = k.join().unwrap();
        assert_eq!(o.status.code(), Some(0));
        assert!(String::from_utf8(o.stdout).unwrap().contains("▲2"));
    }
    assert!(start.elapsed() < std::time::Duration::from_secs(1));
    assert!(fx.wait_cache_at(&fx.now, 5));
    assert_eq!(fx.calls(), 1);
}

#[test]
fn cold_cache_prints_nothing() {
    let fx = fixture();
    assert_eq!(run(&fx, &["status", "--tmux"], &[]), (0, String::new()));
    assert!(fx.wait_cache_at(&fx.now, 5));
}

#[test]
fn old_lock_expires_by_wall_clock() {
    let fx = fixture();
    write_cache(&fx, &stale_text(&fx));
    let lock = fx.data().join("state/status.lock");
    let f = std::fs::File::create(&lock).unwrap();
    f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(60))
        .unwrap();
    run(&fx, &["status", "--tmux"], &[]);
    assert!(fx.wait_cache_at(&fx.now, 5));
}

#[test]
fn a_young_lock_blocks_the_refresh() {
    let fx = fixture();
    let old = stale_text(&fx);
    write_cache(&fx, &old);
    std::fs::File::create(fx.data().join("state/status.lock")).unwrap();
    let (code, out) = run(&fx, &["status", "--tmux"], &[]);
    assert_eq!(code, 0);
    assert!(out.contains("▲2"));
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert_eq!(fx.calls(), 0);
    assert_eq!(
        std::fs::read_to_string(fx.data().join("state/status.cache")).unwrap(),
        old
    );
}

#[test]
fn runtime_problems_exit_0() {
    let fx = fixture();
    write_cache(&fx, "1 garbage\n");
    for flag in ["--tmux", "--prompt"] {
        assert_eq!(run(&fx, &["status", flag], &[]), (0, String::new()));
    }
    // The malformed cache is replaced by the refresh it started.
    assert!(fx.wait_cache_at(&fx.now, 5));
    let gone = fx.dir.join("no-such-folder");
    for flag in ["--tmux", "--prompt"] {
        let (code, out) = run(
            &fx,
            &["status", flag],
            &[("WATCHKEEPER_DIR", gone.to_str().unwrap())],
        );
        assert_eq!((code, out.as_str()), (0, ""));
    }
    assert!(!gone.exists());
}

#[test]
fn cache_holds_counts_only() {
    let fx = fixture();
    warm(&fx);
    run(&fx, &["status", "--json"], &[]);
    run(&fx, &["status", "--tmux"], &[]);
    let text = std::fs::read_to_string(fx.data().join("state/status.cache")).unwrap();
    assert!(text.ends_with('\n') && text.matches('\n').count() == 1);
    let f: Vec<&str> = text.trim_end().split(' ').collect();
    assert_eq!(f.len(), 9, "{text}");
    assert_eq!(f[0], "1");
    assert!(f[1..]
        .iter()
        .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())));
    let state = fx.data().join("state");
    for e in std::fs::read_dir(&state).unwrap() {
        let p = e.unwrap().path();
        if p.is_file() {
            let t = std::fs::read_to_string(&p).unwrap_or_default();
            for bad in ["deprecated", "npm run migrate", "nightly backup job"] {
                assert!(!t.contains(bad), "{p:?} has {bad}");
            }
        }
    }
}

#[test]
fn an_unwritable_cache_is_retried_at_most_once_per_lock_age() {
    let fx = fixture();
    // A directory where the cache file goes: the rename can never succeed.
    std::fs::create_dir_all(fx.data().join("state/status.cache")).unwrap();
    run(&fx, &["status", "--tmux"], &[]);
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while fx.calls() < 1 && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(fx.calls(), 1);
    std::thread::sleep(std::time::Duration::from_millis(300));
    for _ in 0..5 {
        assert_eq!(run(&fx, &["status", "--tmux"], &[]), (0, String::new()));
    }
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert_eq!(fx.calls(), 1);
    assert!(fx.data().join("state/status.lock").exists());
}

#[test]
fn a_far_future_cache_time_is_just_stale() {
    let fx = fixture();
    write_cache(&fx, &format!("1 {} 2 1 2 3 1 4 0\n", i64::MIN));
    let (code, _) = run(&fx, &["status", "--tmux"], &[]);
    assert_eq!(code, 0);
    assert!(fx.wait_cache_at(&fx.now, 5));
}

#[test]
fn the_refresh_does_not_hold_a_callers_pipe() {
    let fx = fixture();
    write_cache(&fx, &stale_text(&fx));
    let bin = env!("CARGO_BIN_EXE_watchkeeper");
    let start = std::time::Instant::now();
    // fd 3 is a copy of the caller's stdout pipe; the refresh sleeps 2 s.
    let mut c = std::process::Command::new("/bin/sh");
    c.args(["-c", "\"$0\" status --tmux 3>&1 >/dev/null", bin]);
    c.env_clear();
    for (k, v) in fx.cmd(&[]).get_envs() {
        if let Some(v) = v {
            c.env(k, v);
        }
    }
    c.env("FAKE_SLEEP", "2");
    let o = c.output().unwrap();
    assert_eq!(o.status.code(), Some(0));
    assert!(start.elapsed() < std::time::Duration::from_millis(1500));
    assert!(fx.wait_cache_at(&fx.now, 6));
}
