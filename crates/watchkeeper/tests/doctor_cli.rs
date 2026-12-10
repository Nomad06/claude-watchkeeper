mod common;
use common::fixture;
use serde_json::Value;
use std::os::unix::fs::PermissionsExt;

const IDS: [&str; 8] = [
    "claude",
    "jq",
    "plugin",
    "binary",
    "agent",
    "desktop",
    "slack",
    "before_install",
];

#[test]
fn doctor_json_shape() {
    let f = fixture();
    f.doctor_setup();
    // An installed binary and no service file under the temp HOME: the
    // `agent` row runs and says the agent isn't installed. No agent starts.
    let bin = f.data().join("bin/watchkeeper");
    std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_watchkeeper"), &bin).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let o = f.cmd(&["doctor", "--json"]).output().unwrap();
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    let keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(keys, ["checked_at", "checks"]);
    assert_eq!(v["checked_at"], f.now.parse::<i64>().unwrap());
    let checks = v["checks"].as_array().unwrap();
    // `menu_bar` appears only where Watchkeeper.app is installed.
    let ids: Vec<&str> = checks
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .filter(|id| *id != "menu_bar")
        .collect();
    assert_eq!(ids, IDS);
    for c in checks {
        assert_eq!(c["ok"], c["level"] == "ok", "{c}");
    }
    let by = |id: &str| checks.iter().find(|c| c["id"] == id).unwrap();
    assert_eq!(by("claude")["title"], "Claude Code lists sessions");
    assert_eq!(by("claude")["detail"], "claude agents");
    assert_eq!(
        by("plugin")["title"],
        format!("plugin watchkeeper {}", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(by("plugin")["detail"], "6 hooks");
    assert_eq!(by("jq")["detail"], format!("{}/bin/jq", f.dir.display()));
    assert_eq!(by("desktop")["detail"], "on");
    assert_eq!(by("slack")["detail"], "in a secret file");
    assert_eq!(by("before_install")["level"], "info");
    assert_eq!(
        by("before_install")["title"],
        "1 session started before install"
    );
    assert!(by("slack").get("fix_command").is_none());
    let agent = by("agent");
    assert_eq!(agent["level"], "info");
    assert_eq!(agent["title"], "agent not installed");
    assert_eq!(
        agent["detail"],
        "Pings use the bash timers. Run the watchkeeper installer again to add it."
    );
    assert!(agent.get("fix_command").is_none());
}

#[test]
fn doctor_exit_codes() {
    let f = fixture();
    f.doctor_setup();
    assert_eq!(f.cmd(&["doctor"]).output().unwrap().status.code(), Some(0));
    f.claude_fails();
    let o = f.cmd(&["doctor", "--json"]).output().unwrap();
    assert_eq!(o.status.code(), Some(1));
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    let c = &v["checks"][0];
    assert_eq!(c["level"], "error");
    assert_eq!(c["title"], "Claude Code can't list sessions");
    assert_eq!(c["fix_command"], "claude update");
}

#[test]
fn doctor_text_lines() {
    let f = fixture();
    f.doctor_setup();
    let o = f.cmd(&["doctor"]).env("NO_COLOR", "1").output().unwrap();
    let text = String::from_utf8(o.stdout).unwrap();
    assert_eq!(
        text.lines().next(),
        Some("✓  Claude Code lists sessions claude agents")
    );
    assert!(
        text.contains("!  1 session started before install\n"),
        "{text}"
    );
    assert!(
        text.contains("   They show up fully after a restart, or resume them with claude -r.\n")
    );
    // A warning with a fix prints its command.
    let secret = f.data().join("secrets/slack-webhook");
    std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o644)).unwrap();
    let o = f.cmd(&["doctor"]).env("NO_COLOR", "1").output().unwrap();
    let text = String::from_utf8(o.stdout).unwrap();
    assert!(text
        .contains("!  Slack link\n   the secret file can be read by others\n   run: chmod 600 "));
    assert_eq!(o.status.code(), Some(0));
}
