mod common;

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_watchkeeper"))
}

#[test]
fn plugin_dir_prints_or_fails() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let home = common::tempdir();
    let run = || {
        bin()
            .arg("plugin-dir")
            .env("HOME", home.path())
            .env_remove("WATCHKEEPER_DIR")
            .output()
            .unwrap()
    };

    // No known_marketplaces.json: exit 1, nothing printed.
    let o = run();
    assert_eq!(o.status.code(), Some(1));
    assert!(o.stdout.is_empty());

    // Claude Code's record points at the repo, which has scripts/setup.sh.
    let plugins = home.path().join(".claude/plugins");
    std::fs::create_dir_all(&plugins).unwrap();
    let known = plugins.join("known_marketplaces.json");
    let record = |loc: &Path| {
        let v = serde_json::json!({
            "other": {"installLocation": "/nowhere"},
            "claude-watchkeeper": {"installLocation": loc.to_str().unwrap()},
        });
        std::fs::write(&known, v.to_string()).unwrap();
    };
    record(&repo);
    let o = run();
    assert_eq!(o.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(o.stdout).unwrap(),
        format!("{}\n", repo.display())
    );

    // A folder without scripts/setup.sh is not the plugin.
    record(home.path());
    let o = run();
    assert_eq!(o.status.code(), Some(1));
    assert!(o.stdout.is_empty());

    // An unreadable record: exit 1.
    std::fs::write(&known, "{not json").unwrap();
    let o = run();
    assert_eq!(o.status.code(), Some(1));
    assert!(o.stdout.is_empty());
}

#[test]
fn no_args_without_tty_exits_1() {
    let o = bin().output().unwrap();
    assert_eq!(o.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&o.stderr).contains("interactive terminal required"),
        "stderr={:?}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert!(o.stdout.is_empty());
}

#[test]
fn bad_invocations_exit_1() {
    for args in [
        &["bogus"][..],
        &["tui", "--bogus"][..],
        &["tui", "--render-once", "0x0"][..],
        &["sessions", "--bogus"][..],
        &["status", "--bogus"][..],
        &["status", "--prompt=fish"][..],
        &["status", "--tmux", "--bogus"][..],
        &["config"][..],
        &["config", "set", "notify"][..],
        &["config", "frob"][..],
        &["config", "get"][..],
        &["config", "list", "--bogus"][..],
        &["doctor", "--bogus"][..],
    ] {
        let o = bin().args(args).output().unwrap();
        assert_eq!(o.status.code(), Some(1), "{args:?}");
        assert!(String::from_utf8_lossy(&o.stderr).starts_with("usage: watchkeeper"));
        assert!(o.stdout.is_empty());
    }
    // `agent`, `next` and `jump` only under the fail-closed guard (ruling R2-1).
    let t = common::tempdir();
    let f = common::Fakes::new(t.path());
    for args in [
        &["next", "extra"][..],
        &["jump"][..],
        &["jump", "a", "b"][..],
    ] {
        let o = f.cmd(args).output().unwrap();
        assert_eq!(o.status.code(), Some(1), "{args:?}");
        assert!(String::from_utf8_lossy(&o.stderr).starts_with("usage: watchkeeper"));
        assert!(o.stdout.is_empty());
    }
    let o = f.cmd(&["agent", "--bogus"]).output().unwrap();
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&o.stderr),
        "usage: watchkeeper agent [--demo TYPE]\n"
    );
    assert!(o.stdout.is_empty());
    assert!(
        std::fs::read_dir(f.calls()).map_or(true, |mut d| d.next().is_none()),
        "no tool called"
    );
    let left: Vec<_> = std::fs::read_dir(f.data()).unwrap().collect();
    assert!(left.is_empty(), "the data folder stays empty: {left:?}");
}

#[test]
fn help_exits_0() {
    for a in ["help", "-h", "--help"] {
        let o = bin().arg(a).output().unwrap();
        assert_eq!(o.status.code(), Some(0));
        assert!(String::from_utf8_lossy(&o.stdout).starts_with("usage: watchkeeper"));
    }
}

#[test]
fn version_matches_plugin() {
    let p = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../.claude-plugin/plugin.json"
    );
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap();
    let o = bin().arg("--version").output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&o.stdout),
        format!("watchkeeper {}\n", v["version"].as_str().unwrap())
    );
}

#[test]
fn hook_stays_stable() {
    for args in [&["hook"][..], &["hook", "Bogus"][..]] {
        let mut c = bin()
            .args(args)
            .env(
                "WATCHKEEPER_DIR",
                std::env::temp_dir().join("wk-cli-stable"),
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        drop(c.stdin.take());
        let o = c.wait_with_output().unwrap();
        assert_eq!(o.status.code(), Some(0), "{args:?}");
        assert!(o.stdout.is_empty(), "{args:?}");
    }
    let _ = std::io::stdout().flush();
}
