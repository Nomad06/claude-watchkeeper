use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

struct Tmp(PathBuf);
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
static N: AtomicU32 = AtomicU32::new(0);
fn tmp() -> Tmp {
    let p = std::env::temp_dir().join(format!(
        "wk-hook-test-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&p).unwrap();
    Tmp(p)
}

/// Set by the caller's own terminal (the list in `tests/guard.sh`): `run()`
/// removes them, so a developer's terminal never shows up in a recorded file.
const TERMINAL_VARS: [&str; 11] = [
    "TMUX",
    "TMUX_PANE",
    "TERM_PROGRAM",
    "ITERM_SESSION_ID",
    "TERM_SESSION_ID",
    "WEZTERM_PANE",
    "WEZTERM_UNIX_SOCKET",
    "KITTY_WINDOW_ID",
    "KITTY_LISTEN_ON",
    "WAYLAND_DISPLAY",
    "DISPLAY",
];

fn run(dir: &Path, event: &str, stdin: &[u8], env: &[(&str, &str)]) -> (i32, String) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_watchkeeper"));
    c.arg("hook").arg(event);
    for (k, _) in std::env::vars() {
        if k.starts_with("WATCHKEEPER_") || k == "CLAUDE_CODE_ENTRYPOINT" || k.starts_with("TMUX") {
            c.env_remove(k);
        }
    }
    for k in TERMINAL_VARS {
        c.env_remove(k);
    }
    c.env("WATCHKEEPER_DIR", dir);
    c.env("HOME", dir);
    for (k, v) in env {
        c.env(k, v);
    }
    c.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = c.spawn().unwrap();
    let mut si = child.stdin.take().unwrap();
    let data = stdin.to_vec();
    let t = std::thread::spawn(move || {
        let _ = si.write_all(&data);
    });
    let out = child.wait_with_output().unwrap();
    t.join().unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

fn session(dir: &Path, sid: &str) -> serde_json::Value {
    let t = std::fs::read_to_string(dir.join("sessions").join(format!("{sid}.json"))).unwrap();
    serde_json::from_str(&t).unwrap()
}

fn input(sid: &str, extra: serde_json::Value) -> Vec<u8> {
    let mut v = serde_json::json!({"session_id": sid, "cwd": "/tmp/x"});
    for (k, x) in extra.as_object().unwrap() {
        v[k] = x.clone();
    }
    v.to_string().into_bytes()
}

fn session_files(dir: &Path) -> Vec<String> {
    match std::fs::read_dir(dir.join("sessions")) {
        Ok(rd) => rd
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect(),
        Err(_) => vec![],
    }
}

#[test]
fn garbage_stdin_writes_nothing() {
    let d = tmp();
    for bad in [
        &b""[..],
        b"not json",
        b"[1,2]",
        b"{\"session_id\":5}",
        b"{\"session_id\":\"../x\"}",
    ] {
        let (code, out) = run(&d.0, "Stop", bad, &[]);
        assert_eq!(code, 0);
        assert!(out.is_empty());
    }
    assert!(session_files(&d.0).iter().all(|f| !f.ends_with(".json")));

    let big = "x".repeat(10 << 20);
    let (code, _) = run(
        &d.0,
        "Stop",
        &input("big", serde_json::json!({"last_assistant_message": big})),
        &[],
    );
    assert_eq!(code, 0);
    let s = session(&d.0, "big");
    assert!(s["mission"].is_null() || s["mission"].as_str().unwrap().chars().count() <= 60);

    // over 16 MiB: nothing written
    let huge = "x".repeat(17 << 20);
    let (code, _) = run(
        &d.0,
        "Stop",
        &input("huge", serde_json::json!({"last_assistant_message": huge})),
        &[],
    );
    assert_eq!(code, 0);
    assert!(!d.0.join("sessions/huge.json").exists());
}

#[test]
fn big_message_mission_is_clipped() {
    let d = tmp();
    let msg = format!("{} ⟦mission: {}⟧", "y".repeat(10 << 20), "m".repeat(500));
    run(
        &d.0,
        "Stop",
        &input("b", serde_json::json!({"last_assistant_message": msg})),
        &[],
    );
    let s = session(&d.0, "b");
    assert!(s["mission"].as_str().unwrap().chars().count() <= 60);
}

#[test]
fn parallel_hooks_leave_valid_json() {
    let d = tmp();
    let dir = d.0.clone();
    let hs: Vec<_> = (0..50)
        .map(|i| {
            let dir = dir.clone();
            std::thread::spawn(move || {
                let ev = if i % 2 == 0 { "Stop" } else { "PostToolUse" };
                let (code, _) = run(&dir, ev, &input("s-1", serde_json::json!({})), &[]);
                assert_eq!(code, 0);
            })
        })
        .collect();
    for h in hs {
        h.join().unwrap();
    }
    session(&d.0, "s-1");
    assert!(session_files(&d.0).iter().all(|f| f == "s-1.json"));
}

#[test]
fn hostile_text_stays_text() {
    let d = tmp();
    let msg = "ok ⟦mission: a|b\u{7}c ⟦x⟧";
    run(
        &d.0,
        "Stop",
        &input("h", serde_json::json!({"last_assistant_message": msg})),
        &[],
    );
    assert_eq!(session(&d.0, "h")["mission"], "a|b\u{7}c ⟦x");
}

const RULE_HEAD: &str = "## Session status footer (watchkeeper)\n";

#[test]
fn session_start_footer_rule() {
    let d = tmp();
    let (_, out) = run(
        &d.0,
        "SessionStart",
        &input("s", serde_json::json!({"source":"startup"})),
        &[("CLAUDE_CODE_ENTRYPOINT", "cli")],
    );
    assert!(out.starts_with(RULE_HEAD));
    assert!(out.contains("⟦mission: <what this whole session is for"));
    assert!(out.ends_with("Never compress, translate or drop it.\n"));
    assert_eq!(out.lines().count(), 8);
    let (_, out) = run(
        &d.0,
        "SessionStart",
        &input("s", serde_json::json!({})),
        &[("CLAUDE_CODE_ENTRYPOINT", "sdk-cli")],
    );
    assert!(out.is_empty());
    let (_, out) = run(
        &d.0,
        "SessionStart",
        &input("s", serde_json::json!({})),
        &[
            ("CLAUDE_CODE_ENTRYPOINT", "sdk-cli"),
            ("WATCHKEEPER_FORCE", "1"),
        ],
    );
    assert!(out.contains("⟦mission:"));
    assert_eq!(session(&d.0, "s")["state"], "idle");
}

#[test]
fn session_start_removes_disabled() {
    let d = tmp();
    std::fs::write(d.0.join("disabled"), "").unwrap();
    run(
        &d.0,
        "SessionStart",
        &input("s", serde_json::json!({})),
        &[],
    );
    assert!(!d.0.join("disabled").exists());
}

#[test]
fn enforce_blocks_once() {
    let d = tmp();
    let want = "{\"decision\":\"block\",\"reason\":\"Add the session status footer line (⟦mission: …⟧ ⟦state: …⟧ ⟦next: …⟧) and nothing else.\"}\n";
    let (code, out) = run(
        &d.0,
        "Stop",
        &input(
            "e",
            serde_json::json!({"stop_hook_active": false, "last_assistant_message": "ok"}),
        ),
        &[("WATCHKEEPER_ENFORCE", "1")],
    );
    assert_eq!((code, out.as_str()), (0, want));
    let (_, out) = run(
        &d.0,
        "Stop",
        &input(
            "e",
            serde_json::json!({"stop_hook_active": true, "last_assistant_message": "ok"}),
        ),
        &[("WATCHKEEPER_ENFORCE", "1")],
    );
    assert!(out.is_empty());
    let (_, out) = run(
        &d.0,
        "Stop",
        &input("e", serde_json::json!({"last_assistant_message": "ok"})),
        &[],
    );
    assert!(out.is_empty());
    std::fs::write(d.0.join("config"), "enforce_footer = 1\n").unwrap();
    let (_, out) = run(
        &d.0,
        "Stop",
        &input("e", serde_json::json!({"last_assistant_message": "ok"})),
        &[],
    );
    assert_eq!(out, want);
    let (_, out) = run(
        &d.0,
        "Stop",
        &input(
            "e",
            serde_json::json!({"last_assistant_message": "⟦state: done⟧"}),
        ),
        &[],
    );
    assert!(out.is_empty());
}

fn events_text(d: &Path) -> String {
    let mut s = String::new();
    if let Ok(rd) = std::fs::read_dir(d.join("events")) {
        for e in rd {
            s += &std::fs::read_to_string(e.unwrap().path()).unwrap();
        }
    }
    s
}

#[test]
fn state_event_only_on_change() {
    let d = tmp();
    run(
        &d.0,
        "UserPromptSubmit",
        &input("s", serde_json::json!({"prompt":"hi"})),
        &[],
    );
    let ev = events_text(&d.0);
    assert_eq!(ev.lines().count(), 1, "{ev}");
    let v: serde_json::Value = serde_json::from_str(ev.lines().next().unwrap()).unwrap();
    assert_eq!(v["kind"], "state");
    assert_eq!(v["sid"], "s");
    assert_eq!(v["state"], "working");
    assert_eq!(v["reason"], "");
    run(
        &d.0,
        "Notification",
        &input(
            "s",
            serde_json::json!({"notification_type":"idle_prompt","message":"waiting"}),
        ),
        &[],
    );
    assert_eq!(events_text(&d.0).lines().count(), 1);
}

#[test]
fn session_end_removes_mute() {
    let d = tmp();
    let m = d.0.join("state/muted");
    std::fs::create_dir_all(&m).unwrap();
    std::fs::write(m.join("s"), "").unwrap();
    run(
        &d.0,
        "SessionEnd",
        &input("s", serde_json::json!({"reason":"x"})),
        &[],
    );
    assert!(!m.join("s").exists());
}

#[test]
fn dispatch_called_with_args() {
    let d = tmp();
    let scripts = d.0.join("scripts");
    std::fs::create_dir_all(&scripts).unwrap();
    let log = d.0.join("dispatch.log");
    std::fs::write(
        scripts.join("dispatch.sh"),
        "#!/bin/bash\necho \"$*\" >> \"$DLOG\"\n",
    )
    .unwrap();
    let sc = scripts.to_str().unwrap();
    let lg = log.to_str().unwrap();
    let data = d.0.join("data");
    let env = [("WATCHKEEPER_SCRIPTS", sc), ("DLOG", lg)];
    let msg = serde_json::json!({"last_assistant_message": "⟦state: done⟧"});
    run(&data, "Stop", &input("s", msg.clone()), &env);
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "schedule s Stop\n");
    // a repeat Notification without "permission" leaves the session unchanged, so nothing is scheduled
    run(
        &data,
        "Notification",
        &input("s", serde_json::json!({"message":"idle"})),
        &env,
    );
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "schedule s Stop\n");
    // sdk entrypoint: not invoked
    let mut env2 = env.to_vec();
    env2.push(("CLAUDE_CODE_ENTRYPOINT", "sdk-cli"));
    run(
        &data,
        "SessionEnd",
        &input("s", serde_json::json!({"reason":"r"})),
        &env2,
    );
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "schedule s Stop\n");
    // forced: invoked
    env2.push(("WATCHKEEPER_FORCE", "1"));
    run(
        &data,
        "SessionEnd",
        &input("s", serde_json::json!({"reason":"r2"})),
        &env2,
    );
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        "schedule s Stop\nschedule s SessionEnd\n"
    );
}

#[test]
fn child_and_posttooluse_fast_paths() {
    let d = tmp();
    run(
        &d.0,
        "Stop",
        &input("c", serde_json::json!({})),
        &[("WATCHKEEPER_CHILD", "1")],
    );
    assert!(!d.0.join("sessions/c.json").exists());
    run(&d.0, "Stop", &input("p", serde_json::json!({})), &[]);
    let before = std::fs::read(d.0.join("sessions/p.json")).unwrap();
    run(
        &d.0,
        "PostToolUse",
        &input("p2", serde_json::json!({})),
        &[],
    );
    assert!(!d.0.join("sessions/p2.json").exists());
    assert_eq!(std::fs::read(d.0.join("sessions/p.json")).unwrap(), before);
}

#[test]
fn no_event_rewrites_old() {
    let d = tmp();
    let mut c = Command::new(env!("CARGO_BIN_EXE_watchkeeper"));
    c.arg("hook")
        .env("WATCHKEEPER_DIR", &d.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::null());
    let mut ch = c.spawn().unwrap();
    ch.stdin
        .take()
        .unwrap()
        .write_all(&input("n", serde_json::json!({})))
        .unwrap();
    assert_eq!(ch.wait().unwrap().code(), Some(0));
    assert!(d.0.join("sessions/n.json").exists());
}

#[test]
fn non_string_message_is_ignored_like_jq() {
    let d = tmp();
    let env = [("WATCHKEEPER_ENFORCE", "1")];
    // Stop: array message -> jq errors, bash writes and prints nothing
    let (code, out) = run(
        &d.0,
        "Stop",
        &input("s", serde_json::json!({"last_assistant_message": ["x"]})),
        &env,
    );
    assert_eq!(code, 0);
    assert_eq!(out, "");
    assert!(session_files(&d.0).is_empty());
    assert!(!d.0.join("events").exists());
    // Notification: non-string message (not a permission_prompt) -> no change at all
    run(
        &d.0,
        "Stop",
        &input(
            "s",
            serde_json::json!({"last_assistant_message": "⟦state: done⟧"}),
        ),
        &[],
    );
    let before = std::fs::read(d.0.join("sessions/s.json")).unwrap();
    let (code, out) = run(
        &d.0,
        "Notification",
        &input("s", serde_json::json!({"message": {"a": 1}})),
        &env,
    );
    assert_eq!((code, out.as_str()), (0, ""));
    assert_eq!(std::fs::read(d.0.join("sessions/s.json")).unwrap(), before);
    // a permission_prompt never looks at message, so it still works
    run(
        &d.0,
        "Notification",
        &input(
            "s",
            serde_json::json!({"message": ["x"], "notification_type": "permission_prompt"}),
        ),
        &[],
    );
    assert_eq!(session(&d.0, "s")["state"], "needs-you");
}

#[test]
fn no_home_and_no_dir_writes_nothing() {
    let d = tmp();
    let cwd = d.0.join("cwd");
    std::fs::create_dir_all(&cwd).unwrap();
    for home in [None, Some("")] {
        let mut c = Command::new(env!("CARGO_BIN_EXE_watchkeeper"));
        c.arg("hook").arg("Stop").current_dir(&cwd);
        c.env_remove("WATCHKEEPER_DIR");
        match home {
            None => c.env_remove("HOME"),
            Some(h) => c.env("HOME", h),
        };
        c.env("WATCHKEEPER_DIR", "");
        c.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = c.spawn().unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(&input("s", serde_json::json!({})))
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert_eq!(out.status.code(), Some(0));
        assert_eq!(std::fs::read_dir(&cwd).unwrap().count(), 0);
    }
}

fn fake_bin(dir: &Path, name: &str, body: &str) -> String {
    use std::os::unix::fs::PermissionsExt;
    let bin = dir.join("fakebin");
    std::fs::create_dir_all(&bin).unwrap();
    let p = bin.join(name);
    std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    )
}

#[test]
fn session_start_prunes_events() {
    let d = tmp();
    std::fs::write(d.0.join("config"), "logbook_days=30\n").unwrap();
    let ev = d.0.join("events");
    std::fs::create_dir_all(&ev).unwrap();
    std::fs::write(ev.join("2000-01-01.jsonl"), "{}\n").unwrap();
    std::fs::write(ev.join("9999-12-31.jsonl"), "{}\n").unwrap();
    std::fs::write(ev.join("notes.txt"), "x").unwrap();
    run(
        &d.0,
        "SessionStart",
        &input("s-1", serde_json::json!({})),
        &[],
    );
    assert!(!ev.join("2000-01-01.jsonl").exists());
    assert!(ev.join("9999-12-31.jsonl").exists());
    assert!(ev.join("notes.txt").exists());
}

#[test]
fn tmux_label_times_out() {
    let d = tmp();
    let path = fake_bin(&d.0, "tmux", "sleep 5");
    let t = std::time::Instant::now();
    let (code, _) = run(
        &d.0,
        "SessionStart",
        &input("s-1", serde_json::json!({})),
        &[("PATH", &path), ("TMUX", "/x,1,0"), ("TMUX_PANE", "%1")],
    );
    assert_eq!(code, 0);
    assert!(t.elapsed() < std::time::Duration::from_millis(1500));
    let label = session(&d.0, "s-1")["terminal"]["label"]
        .as_str()
        .unwrap_or("")
        .to_string();
    assert!(!label.starts_with("tmux"), "{label}");
}

#[test]
fn session_start_records_sockets() {
    let d = tmp();
    let path = fake_bin(&d.0, "tmux", "echo work:3");
    let env = [
        ("PATH", path.as_str()),
        ("TMUX", "/tmp/tmux-501/work,1,0"),
        ("TMUX_PANE", "%3"),
        ("KITTY_LISTEN_ON", "unix:/tmp/k"),
    ];
    // The tmux label has a 250 ms probe; on a loaded machine it can miss, so try again.
    let mut t = serde_json::Value::Null;
    for _ in 0..5 {
        run(
            &d.0,
            "SessionStart",
            &input("s-1", serde_json::json!({})),
            &env,
        );
        t = session(&d.0, "s-1")["terminal"].clone();
        if t.get("label").is_some() {
            break;
        }
    }
    assert_eq!(t["tmux_socket"], "/tmp/tmux-501/work");
    assert_eq!(t["tmux_pane"], "%3");
    assert_eq!(t["kitty_listen_on"], "unix:/tmp/k");
    assert_eq!(t["label"], "tmux work:3");
}

#[test]
fn ps_is_not_taken_from_path() {
    let d = tmp();
    let marker = d.0.join("ps-ran");
    let path = fake_bin(&d.0, "ps", &format!("touch '{}'", marker.display()));
    run(
        &d.0,
        "SessionStart",
        &input("s-1", serde_json::json!({})),
        &[("PATH", &path)],
    );
    assert!(!marker.exists());
}

fn sdk_of(d: &Path, sid: &str) -> Option<serde_json::Value> {
    session(d, sid).get("sdk").cloned()
}

#[test]
fn sdk_runs_marked() {
    let d = tmp();
    let stop = input("s", serde_json::json!({"last_assistant_message": "hi"}));
    run(
        &d.0,
        "Stop",
        &stop,
        &[("CLAUDE_CODE_ENTRYPOINT", "sdk-cli")],
    );
    assert_eq!(sdk_of(&d.0, "s"), Some(serde_json::json!(true)));
    let c = tmp();
    run(&c.0, "Stop", &stop, &[("CLAUDE_CODE_ENTRYPOINT", "cli")]);
    assert_eq!(sdk_of(&c.0, "s"), None);
    let f = tmp();
    run(
        &f.0,
        "Stop",
        &stop,
        &[
            ("CLAUDE_CODE_ENTRYPOINT", "sdk-cli"),
            ("WATCHKEEPER_FORCE", "1"),
        ],
    );
    assert_eq!(sdk_of(&f.0, "s"), None);
}

#[test]
fn sdk_cleared_on_cli_event() {
    for later in [
        vec![("CLAUDE_CODE_ENTRYPOINT", "cli")],
        vec![
            ("CLAUDE_CODE_ENTRYPOINT", "sdk-cli"),
            ("WATCHKEEPER_FORCE", "1"),
        ],
    ] {
        let d = tmp();
        run(
            &d.0,
            "Stop",
            &input("s", serde_json::json!({})),
            &[("CLAUDE_CODE_ENTRYPOINT", "sdk-cli")],
        );
        assert_eq!(sdk_of(&d.0, "s"), Some(serde_json::json!(true)));
        run(
            &d.0,
            "UserPromptSubmit",
            &input("s", serde_json::json!({"prompt": "go"})),
            &later,
        );
        assert_eq!(sdk_of(&d.0, "s"), None, "{later:?}");
    }
}

#[test]
fn events_kept_eight_days() {
    let d = tmp();
    std::fs::write(d.0.join("config"), "logbook_days=1\n").unwrap();
    let ev = d.0.join("events");
    std::fs::create_dir_all(&ev).unwrap();
    let day = |n: i64| {
        let tm = wk_core::localtime::local(wk_core::now() - n * 86400).unwrap();
        format!("{}.jsonl", wk_core::localtime::ymd(&tm))
    };
    for n in [7, 9] {
        std::fs::write(ev.join(day(n)), "{}\n").unwrap();
    }
    run(
        &d.0,
        "SessionStart",
        &input("s-1", serde_json::json!({})),
        &[],
    );
    assert!(ev.join(day(7)).exists());
    assert!(!ev.join(day(9)).exists());
}
