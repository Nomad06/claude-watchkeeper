//! A temp copy of the design fixture (`tests/fixtures/design`), a fake
//! `claude` and a command that sees only that.
#![allow(dead_code)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

static N: AtomicU32 = AtomicU32::new(0);

pub struct Fixture {
    pub dir: PathBuf,
    pub now: String,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let target = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &target);
        } else {
            std::fs::copy(e.path(), &target).unwrap();
        }
    }
}

pub fn fixture() -> Fixture {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/design");
    let dir = std::env::temp_dir().join(format!(
        "wk-fixture-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    copy_dir(&src, &dir);
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    let claude = dir.join("bin/claude");
    std::fs::write(
        &claude,
        "#!/bin/bash\n[ \"$1 $2\" = \"agents --json\" ] || exit 1\necho run >>\"$(dirname \"$0\")/../calls.log\"\nif [ -n \"$FAKE_SLEEP\" ]; then sleep \"$FAKE_SLEEP\"; fi\ncat \"$FAKE_AGENTS\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let env = std::fs::read_to_string(dir.join("fixture.env")).unwrap();
    let now = env
        .lines()
        .find_map(|l| l.strip_prefix("WATCHKEEPER_NOW="))
        .unwrap()
        .trim()
        .to_string();
    Fixture { dir, now }
}

impl Fixture {
    pub fn home(&self) -> PathBuf {
        self.dir.join("home")
    }

    pub fn data(&self) -> PathBuf {
        self.dir.join("wk")
    }

    pub fn cmd(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_watchkeeper"));
        c.args(args)
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.dir.join("bin").display()),
            )
            .env("HOME", self.home())
            .env("WATCHKEEPER_DIR", self.data())
            .env("WATCHKEEPER_NOW", &self.now)
            .env("FAKE_AGENTS", self.dir.join("agents.json"))
            .env("TZ", "UTC")
            .env("WATCHKEEPER_SECRET_BACKEND", "file")
            .env("WATCHKEEPER_CLAUDE", self.dir.join("bin/claude"))
            .env_remove("WATCHKEEPER_STALE_MIN")
            .env_remove("NO_COLOR")
            .env_remove("CLICOLOR_FORCE")
            .env_remove("COLORTERM");
        c
    }
}

impl Fixture {
    /// Replaces what the fake `claude agents --json` answers.
    pub fn set_agents(&self, json: &str) {
        std::fs::write(self.dir.join("agents.json"), json).unwrap();
    }

    /// Writes a session file under the data folder.
    pub fn add_session(&self, sid: &str, json: &str) {
        std::fs::write(
            self.data().join("sessions").join(format!("{sid}.json")),
            json,
        )
        .unwrap();
    }

    /// How many times the fake `claude agents --json` has run.
    pub fn calls(&self) -> usize {
        std::fs::read_to_string(self.dir.join("calls.log")).map_or(0, |t| t.lines().count())
    }

    /// Waits up to `secs` for the status cache to hold `at`.
    pub fn wait_cache_at(&self, at: &str, secs: u64) -> bool {
        let want = format!("1 {at} ");
        let end = std::time::Instant::now() + std::time::Duration::from_secs(secs);
        loop {
            let got = std::fs::read_to_string(self.data().join("state/status.cache"));
            if got.is_ok_and(|t| t.starts_with(&want)) {
                return true;
            }
            if std::time::Instant::now() > end {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    /// Makes the fake `claude` exit 1.
    pub fn claude_fails(&self) {
        std::fs::write(self.dir.join("bin/claude"), "#!/bin/bash\nexit 1\n").unwrap();
    }
}

impl Fixture {
    /// What `doctor` needs to find: the plugin (the repo root, through
    /// `installed_plugins.json`), the Slack secret as a 0600 file and a `jq` and `notify-send`.
    pub fn doctor_setup(&self) {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .unwrap();
        let plugins = self.home().join(".claude/plugins");
        std::fs::create_dir_all(&plugins).unwrap();
        std::fs::write(
            plugins.join("installed_plugins.json"),
            format!(
                "{{\"version\":2,\"plugins\":{{\"watchkeeper@claude-watchkeeper\":[{{\"scope\":\"user\",\"installPath\":\"{}\"}}]}}}}",
                repo.display()
            ),
        )
        .unwrap();
        let secrets = self.data().join("secrets");
        std::fs::create_dir_all(&secrets).unwrap();
        let hook = secrets.join("slack-webhook");
        std::fs::write(&hook, "x\n").unwrap();
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o600)).unwrap();
        for tool in ["jq", "notify-send"] {
            let f = self.dir.join("bin").join(tool);
            std::fs::write(&f, "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
}
