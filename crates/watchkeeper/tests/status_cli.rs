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
        "→ \x1b[1minfra\x1b[22m · nightly backup job \x1b[38;5;102m— waited 41m\x1b[39m\n"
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
}

#[test]
fn next_without_a_wait_time_omits_it() {
    let fx = fixture();
    fx.set_agents(r#"[{"cwd":"/w/lone","sessionId":"aaaa0000-0000-4000-8000-000000000003","name":"lone","status":"waiting"}]"#);
    for f in std::fs::read_dir(fx.data().join("sessions")).unwrap() {
        std::fs::remove_file(f.unwrap().path()).unwrap();
    }
    let (code, out) = run(&fx, &["next"], PLAIN);
    assert_eq!(code, 0);
    assert_eq!(out, "→ lone · lone\n");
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
