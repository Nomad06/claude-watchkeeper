mod common;

use common::{fixture, Fixture};
use std::os::unix::fs::PermissionsExt;

fn run(fx: &Fixture, args: &[&str]) -> (i32, String, String) {
    let o = fx.cmd(args).env("NO_COLOR", "1").output().unwrap();
    (
        o.status.code().unwrap(),
        String::from_utf8(o.stdout).unwrap(),
        String::from_utf8(o.stderr).unwrap(),
    )
}

fn config(fx: &Fixture) -> Vec<u8> {
    std::fs::read(fx.data().join("config")).unwrap()
}

#[test]
fn list_golden() {
    let fx = fixture();
    let want = std::fs::read_to_string(fx.dir.join("expected/config-list.txt")).unwrap();
    assert_eq!(run(&fx, &["config", "list"]), (0, want, String::new()));
}

#[test]
fn list_paints_when_forced() {
    let fx = fixture();
    let o = fx
        .cmd(&["config", "list"])
        .env("CLICOLOR_FORCE", "1")
        .output()
        .unwrap();
    let out = String::from_utf8(o.stdout).unwrap();
    assert!(out.contains("\x1b[38;5;215m•\x1b[39m"));
    assert!(out.contains("\x1b[38;5;102mwatch\x1b[39m"));
}

#[test]
fn list_json() {
    let fx = fixture();
    let (code, out, _) = run(&fx, &["config", "list", "--json"]);
    assert_eq!(code, 0);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    let a = v.as_array().unwrap();
    assert_eq!(a.len(), 20);
    assert_eq!(
        a[11],
        serde_json::json!({
            "key": "quiet_hours", "value": "22-8", "default": "",
            "group": "signals", "description": "no pings from 22:00 to 08:00",
            "changed": true
        })
    );
    assert_eq!(a[5]["changed"], false);
    assert_eq!(a[5]["value"], "10");
}

#[test]
fn get_default_and_value() {
    let fx = fixture();
    assert_eq!(run(&fx, &["config", "get", "notify_after"]).1, "10\n");
    assert_eq!(run(&fx, &["config", "get", "notify"]).1, "desktop,slack\n");
}

#[test]
fn get_and_list_do_not_create_the_file() {
    let fx = fixture();
    std::fs::remove_dir_all(fx.data()).unwrap();
    assert_eq!(run(&fx, &["config", "get", "notify"]).1, "desktop\n");
    assert_eq!(run(&fx, &["config", "list"]).0, 0);
    assert!(!fx.data().exists());
}

#[test]
fn set_refused_leaves_file() {
    let fx = fixture();
    let before = config(&fx);
    for (k, v) in [
        ("stale_minutes", "5 6"),
        ("notify", "both"),
        ("notify_done", "yes"),
        ("quiet_hours", "22:30-08:00"),
    ] {
        let (code, out, err) = run(&fx, &["config", "set", k, v]);
        assert_eq!((code, out.as_str()), (1, ""), "{k}={v}");
        assert!(!err.is_empty());
        assert_eq!(config(&fx), before);
    }
    let (_, _, err) = run(&fx, &["config", "set", "stale_minutes", "5 6"]);
    assert_eq!(
        err,
        "Use letters, digits and , : + . _ - only (no spaces or #)\n"
    );
}

#[test]
fn unknown_key_refused() {
    let fx = fixture();
    let before = config(&fx);
    let (code, out, err) = run(&fx, &["config", "set", "no_such_key", "question"]);
    assert_eq!((code, out.as_str()), (1, ""));
    assert_eq!(err, "unknown setting: no_such_key\n");
    assert_eq!(config(&fx), before);
    let (code, _, err) = run(&fx, &["config", "get", "no_such_key"]);
    assert_eq!((code, err.as_str()), (1, "unknown setting: no_such_key\n"));
}

#[test]
fn set_edits_in_place_and_get_sees_it() {
    let fx = fixture();
    std::fs::write(
        fx.data().join("config"),
        "# mine\r\nnotify = \"desktop\"  # both\r\nodd=a\tb\r\nnotify=slack\r\n",
    )
    .unwrap();
    assert_eq!(
        run(&fx, &["config", "set", "quiet_hours", "22:00-07:00"]).0,
        0
    );
    assert_eq!(run(&fx, &["config", "set", "notify", "none"]).0, 0);
    assert_eq!(
        String::from_utf8(config(&fx)).unwrap(),
        "# mine\r\nnotify = \"desktop\"  # both\r\nodd=a\tb\r\nnotify=none\r\nquiet_hours=22-7\r\n"
    );
    assert_eq!(run(&fx, &["config", "get", "quiet_hours"]).1, "22-7\n");
    assert_eq!(run(&fx, &["config", "get", "notify"]).1, "none\n");
}

#[test]
fn set_creates_folder_and_file_and_keeps_mode() {
    let fx = fixture();
    std::fs::remove_dir_all(fx.data()).unwrap();
    assert_eq!(run(&fx, &["config", "set", "notify_done", "1"]).0, 0);
    assert_eq!(config(&fx), b"notify_done=1\n");
    let path = fx.data().join("config");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(run(&fx, &["config", "set", "notify_done", "0"]).0, 0);
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    // No temp file is left; `state/config.lock` serialises the writers.
    let names = |d: std::path::PathBuf| {
        let mut v: Vec<_> = std::fs::read_dir(d)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        v.sort();
        v
    };
    assert_eq!(names(fx.data()), ["config", "state"]);
    assert_eq!(names(fx.data().join("state")), ["config.lock"]);
}

#[test]
fn set_default_and_empty_are_written_as_values() {
    let fx = fixture();
    assert_eq!(run(&fx, &["config", "set", "notify", "desktop"]).0, 0);
    assert_eq!(run(&fx, &["config", "set", "quiet_hours", ""]).0, 0);
    assert_eq!(
        String::from_utf8(config(&fx)).unwrap(),
        "notify=desktop\nquiet_hours=\nlogbook_summary=ai\n"
    );
    let (_, out, _) = run(&fx, &["config", "list"]);
    assert!(out.contains(
        "logbook_summary    ai              Haiku writes a 4-line summary (uses your plan)\n"
    ));
    assert!(out.contains("   quiet_hours        "));
    assert!(out.ends_with("\n\n• changed from the default\n"));

    assert_eq!(run(&fx, &["config", "set", "slack_mode", "app"]).0, 0);
    assert_eq!(run(&fx, &["config", "set", "digest", "9:05"]).0, 0);
    assert_eq!(run(&fx, &["config", "get", "slack_mode"]).1, "app\n");
    assert_eq!(run(&fx, &["config", "get", "digest"]).1, "09:05\n");
    assert_eq!(run(&fx, &["config", "set", "digest", "25:00"]).0, 1);
    assert_eq!(run(&fx, &["config", "set", "reply", "1"]).0, 0);
    assert_eq!(run(&fx, &["config", "get", "reply"]).1, "1\n");
    assert_eq!(run(&fx, &["config", "set", "reply", "yes"]).0, 1);
}
