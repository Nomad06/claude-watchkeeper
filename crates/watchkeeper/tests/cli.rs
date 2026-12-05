use std::io::Write;
use std::process::{Command, Stdio};

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_watchkeeper"))
}

#[test]
fn bad_invocations_exit_1() {
    for args in [
        &[][..],
        &["bogus"][..],
        &["sessions", "--bogus"][..],
        &["status", "--bogus"][..],
        &["status", "--prompt=fish"][..],
        &["status", "--tmux", "--bogus"][..],
        &["next", "extra"][..],
        &["config"][..],
        &["config", "set", "notify"][..],
        &["config", "frob"][..],
        &["config", "get"][..],
        &["config", "list", "--bogus"][..],
        &["doctor", "--bogus"][..],
        &["agent", "--bogus"][..],
    ] {
        let o = bin().args(args).output().unwrap();
        assert_eq!(o.status.code(), Some(1), "{args:?}");
        assert!(String::from_utf8_lossy(&o.stderr).starts_with("usage: watchkeeper"));
        assert!(o.stdout.is_empty());
    }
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
