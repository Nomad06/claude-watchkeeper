//! A temp copy of the design fixture (`tests/fixtures/design`), a fake
//! `claude`, recording fakes for every other guarded tool and a command that
//! sees only that.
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

pub fn copy_dir(from: &Path, to: &Path) {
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
    let others: Vec<&str> = GUARDED.into_iter().filter(|n| *n != "claude").collect();
    write_fakes(
        &dir.join("bin"),
        &dir.join("calls"),
        &dir.join("answers"),
        &dir.join("sent.log"),
        &others,
    );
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

    /// The binary with only the fixture's variables, after `guard` passes on
    /// them (ruling R2-1).
    pub fn cmd(&self, args: &[&str]) -> Command {
        let bin = self.dir.join("bin");
        let mut c = Command::new(env!("CARGO_BIN_EXE_watchkeeper"));
        c.args(args)
            .env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .env("HOME", self.home())
            .env("WATCHKEEPER_DIR", self.data())
            .env("WATCHKEEPER_NOW", &self.now)
            .env("FAKE_AGENTS", self.dir.join("agents.json"))
            .env("TZ", "UTC")
            .env("WATCHKEEPER_SECRET_BACKEND", "file")
            .env("WATCHKEEPER_CLAUDE", bin.join("claude"))
            .env("WATCHKEEPER_SLACK_API_BASE", DEAD_SLACK_API)
            .env("WATCHKEEPER_SYSTEM_APPS", self.dir.join("system-apps"));
        let env: Vec<(String, String)> = c
            .get_envs()
            .filter_map(|(k, v)| Some((k.to_str()?.to_string(), v?.to_str()?.to_string())))
            .collect();
        guard(&bin, &env);
        c
    }

    /// Makes the fake `name` source `sh` after it records a call.
    pub fn script(&self, name: &str, sh: &str) {
        std::fs::write(self.dir.join("answers").join(format!("{name}.sh")), sh).unwrap();
    }

    /// The lines of `calls/{name}`: one per call of that fake.
    pub fn calls_of(&self, name: &str) -> Vec<String> {
        lines_of(&self.dir.join("calls").join(name))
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

/// A folder under the system temp folder, removed on drop.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn tempdir() -> TempDir {
    let dir = std::env::temp_dir().join(format!(
        "wk-t-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    TempDir(dir)
}

/// A folder under `/tmp` (`/tmp/wkt-{pid}-{n}`), removed on drop: short
/// enough that `{tmp}/data/agent.sock` fits a socket address.
pub fn short_tempdir() -> TempDir {
    let dir = PathBuf::from(format!(
        "/tmp/wkt-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    TempDir(dir)
}

/// A child process killed (SIGKILL) and reaped on drop.
pub struct KillOnDrop(pub std::process::Child);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// `watchkeeper agent` under the fail-closed guard (ruling R2-1): a short
/// `/tmp` root, the `Fakes` env (temp `HOME`, file secrets, fakes first on
/// `PATH`, the fake `claude`), `check()` before every spawn, and killed and
/// reaped on drop. Layout: `{tmp}/data` is the data folder; `fakebin`,
/// `home`, `calls`, `answers`, `sent.log` and `agent.err` sit beside it.
pub struct AgentProc {
    child: Option<std::process::Child>,
    fakes: Fakes,
    _tmp: TempDir,
}

impl AgentProc {
    /// An agent on a new short root, with `state/agent_since` at `0`.
    pub fn start(now: Option<i64>) -> AgentProc {
        AgentProc::start_with(now, true, |_| {})
    }

    /// The same without `state/agent_since` (a first start).
    pub fn start_fresh(now: Option<i64>) -> AgentProc {
        AgentProc::start_with(now, false, |_| {})
    }

    /// `prepare` runs on the fakes before the agent starts: plant files,
    /// set the agent list, break a fake.
    pub fn start_with(now: Option<i64>, since: bool, prepare: impl FnOnce(&Fakes)) -> AgentProc {
        let t = short_tempdir();
        let tmp = t.path().to_path_buf();
        AgentProc::start_in(t, &tmp, now, since, prepare)
    }

    /// The same with the fakes under `tmp`, a folder inside `owner`.
    pub fn start_in(
        owner: TempDir,
        tmp: &Path,
        now: Option<i64>,
        since: bool,
        prepare: impl FnOnce(&Fakes),
    ) -> AgentProc {
        let fakes = Fakes::new(tmp);
        if since {
            let state = fakes.data().join("state");
            std::fs::create_dir_all(&state).unwrap();
            std::fs::write(state.join("agent_since"), "0\n").unwrap();
        }
        prepare(&fakes);
        let mut a = AgentProc {
            child: None,
            fakes,
            _tmp: owner,
        };
        a.spawn(now);
        a
    }

    fn spawn(&mut self, now: Option<i64>) {
        self.fakes.check();
        let n = wk_core::client::sock_path(&self.fakes.data())
            .as_os_str()
            .len();
        assert!(
            n <= wk_core::client::SOCK_MAX,
            "socket path too long: {n} bytes"
        );
        let err = self.err_path();
        let mut c = self.fakes.cmd(&["agent"]);
        if let Some(t) = now {
            c.env("WATCHKEEPER_NOW", t.to_string());
        }
        c.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::fs::File::create(&err).unwrap());
        self.child = Some(c.spawn().unwrap());
        let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let version = serde_json::json!({"op": "version", "id": 0});
        loop {
            let reply = wk_core::client::request(
                &self.fakes.data(),
                &version,
                std::time::Duration::from_millis(200),
            );
            if reply.is_some_and(|r| r["pid"] == self.pid()) {
                return;
            }
            let exited = self.child.as_mut().unwrap().try_wait().unwrap();
            if let Some(st) = exited {
                self.child = None;
                panic!(
                    "agent exited ({st}): {}",
                    std::fs::read_to_string(&err).unwrap_or_default()
                );
            }
            assert!(
                std::time::Instant::now() < end,
                "agent did not answer version"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    fn err_path(&self) -> PathBuf {
        self.fakes.data().parent().unwrap().join("agent.err")
    }

    pub fn fakes(&self) -> &Fakes {
        &self.fakes
    }

    pub fn data(&self) -> PathBuf {
        self.fakes.data()
    }

    pub fn pid(&self) -> u32 {
        self.child.as_ref().map_or(0, |c| c.id())
    }

    /// One request and its reply line, within 10 s; panics without a reply.
    pub fn request(&self, req: &serde_json::Value) -> serde_json::Value {
        wk_core::client::request(&self.data(), req, std::time::Duration::from_secs(10))
            .unwrap_or_else(|| panic!("no reply to {req}"))
    }

    /// SIGKILL, then reap.
    pub fn kill9(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }

    /// A new agent on the same folders (any running one is killed first).
    pub fn restart(&mut self, now: Option<i64>) {
        self.kill9();
        self.spawn(now);
    }

    /// Another `watchkeeper agent` on the same folders, after `check()`,
    /// killed if it runs past `limit`: its exit code (`None` when killed),
    /// its stderr and how long it ran.
    pub fn another(
        &self,
        limit: std::time::Duration,
    ) -> (Option<i32>, String, std::time::Duration) {
        let mut c = self.fakes.cmd(&["agent"]);
        c.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped());
        let t = std::time::Instant::now();
        let mut k = KillOnDrop(c.spawn().unwrap());
        let code = loop {
            if let Some(st) = k.0.try_wait().unwrap() {
                break st.code();
            }
            if t.elapsed() > limit {
                break None;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        let took = t.elapsed();
        let mut err = String::new();
        if code.is_some() {
            use std::io::Read;
            let _ = k.0.stderr.take().unwrap().read_to_string(&mut err);
        }
        (code, err, took)
    }
}

impl Drop for AgentProc {
    fn drop(&mut self) {
        self.kill9();
    }
}

/// The Slack Web API base every guarded run gets: a loopback port nothing
/// listens on (rule 8: no test can reach slack.com). A test with a fake Slack
/// server sets its own loopback base after `cmd()`.
pub const DEAD_SLACK_API: &str = "http://127.0.0.1:9/api";

/// Every tool a sender, the agent, the installer or a jump may start by bare
/// name: the 7 from M2, then the terminal tools, then the installer's `pkill`
/// and `defaults` (they reach the real SwiftBar and its settings).
pub const GUARDED: [&str; 17] = [
    "osascript",
    "notify-send",
    "curl",
    "security",
    "claude",
    "launchctl",
    "systemctl",
    "tmux",
    "wezterm",
    "kitty",
    "open",
    "pbcopy",
    "wl-copy",
    "xclip",
    "xsel",
    "pkill",
    "defaults",
];

/// One recording fake per name in `bin`. Each appends its arguments to
/// `calls/{name}` (a clipboard tool also appends its stdin to
/// `calls/{name}.in`), then sources `answers/{name}.sh` when that exists: a test's own `sh`
/// snippet, which can `echo`, `sleep` or `exit`. Then `osascript` logs to
/// `sent_log` only a `display notification`, `notify-send` all but `--help`; `curl`
/// (its stdin also recorded) answers 200 and `claude` answers `agents` with
/// the `agents.json` beside `bin`.
pub fn write_fakes(bin: &Path, calls: &Path, answers: &Path, sent_log: &Path, names: &[&str]) {
    for p in [bin, calls, answers, sent_log] {
        let shown = p.to_str().unwrap();
        assert!(!shown.contains('\''), "guard: a quote in {shown}");
    }
    for d in [bin, calls, answers] {
        std::fs::create_dir_all(d).unwrap();
    }
    let sent = sent_log.display();
    for name in names {
        let log = calls.join(name).display().to_string();
        let mut s = format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >>'{log}'\n");
        match *name {
            "pbcopy" | "wl-copy" | "xclip" | "xsel" => s.push_str(&format!("cat >>'{log}.in'\n")),
            "curl" => s.push_str(&format!("cat >>'{log}'\n")),
            _ => {}
        }
        let answer = answers.join(format!("{name}.sh"));
        s.push_str(&format!(
            "if [ -f '{0}' ]; then . '{0}'; fi\n",
            answer.display()
        ));
        match *name {
            "osascript" => s.push_str(&format!(
                "case \"$*\" in *'display notification'*) printf '%s\\n' \"$*\" >>'{sent}' ;; esac\n"
            )),
            // `--help` (the agent's probe for the Jump button) is no send.
            "notify-send" => s.push_str(&format!(
                "[ \"$1\" = --help ] || printf '%s\\n' \"$*\" >>'{sent}'\n"
            )),
            "curl" => s.push_str("printf 200\n"),
            "claude" => s.push_str(&format!(
                "case \"$1\" in\n  agents) cat '{}' ;;\n  -p) cat >/dev/null; printf 'Goal: g\\nDone: d\\nNext: n\\nBlocked: none\\n' ;;\nesac\n",
                bin.parent().unwrap().join("agents.json").display()
            )),
            _ => {}
        }
        write_exec(&bin.join(name), &s);
    }
}

/// The fail-closed check (ruling R2-1) on a command's environment: panics
/// unless secrets use the file, every guarded name resolves inside `bin` on
/// its `PATH` and `WATCHKEEPER_CLAUDE` is inside `bin`.
fn guard(bin: &Path, env: &[(String, String)]) {
    // The last value of a key is the one the child gets (`set_env` appends).
    let get = |k: &str| {
        env.iter()
            .rev()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.as_str())
    };
    assert_eq!(get("WATCHKEEPER_SECRET_BACKEND"), Some("file"), "guard");
    for name in GUARDED {
        match lookup(name, get("PATH").unwrap_or("")) {
            Some(p) if p.starts_with(bin) => {}
            other => panic!(
                "guard: {name} resolves to {}, not a fake",
                other.map_or_else(|| "nothing".to_string(), |p| p.display().to_string())
            ),
        }
    }
    let claude = PathBuf::from(get("WATCHKEEPER_CLAUDE").unwrap_or(""));
    assert!(
        claude.starts_with(bin),
        "guard: WATCHKEEPER_CLAUDE is not a fake"
    );
    let slack = get("WATCHKEEPER_SLACK_API_BASE").unwrap_or("");
    assert!(
        slack.starts_with("http://127.0.0.1:") && !slack.contains('@'),
        "guard: WATCHKEEPER_SLACK_API_BASE is not a loopback address"
    );
    // The doctor looks for Watchkeeper.app here instead of /Applications.
    let apps = Path::new(get("WATCHKEEPER_SYSTEM_APPS").unwrap_or(""));
    assert!(
        bin.parent()
            .is_some_and(|t| apps.starts_with(t) && apps != t),
        "guard: WATCHKEEPER_SYSTEM_APPS is not inside the test folder"
    );
}

/// The fail-closed test guard (ruling R2-1): recording fakes for every
/// guarded tool, first on a `PATH` of their own, a temp `HOME`, file secrets.
/// Layout under `tmp`: `data` (the data folder), `fakebin`, `home`, `calls`,
/// `answers` and `sent.log`, so nothing the fakes write sits inside the data
/// folder.
pub struct Fakes {
    tmp: PathBuf,
}

fn is_exec_file(p: &Path) -> bool {
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// The first executable `name` in `path`, the way `PATH` lookup finds it.
fn lookup(name: &str, path: &str) -> Option<PathBuf> {
    std::env::split_paths(path)
        .filter(|d| !d.as_os_str().is_empty())
        .map(|d| d.join(name))
        .find(|p| is_exec_file(p))
}

/// The lines of a file; none when it doesn't exist.
fn lines_of(p: &Path) -> Vec<String> {
    std::fs::read_to_string(p)
        .map_or_else(|_| Vec::new(), |t| t.lines().map(String::from).collect())
}

fn write_exec(p: &Path, text: &str) {
    let _ = std::fs::remove_file(p);
    std::fs::write(p, text).unwrap();
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
}

impl Fakes {
    pub fn new(tmp: &Path) -> Fakes {
        let f = Fakes {
            tmp: tmp.to_path_buf(),
        };
        write_fakes(
            &f.fakebin(),
            &f.calls(),
            &f.answers(),
            &f.sent_log(),
            &GUARDED,
        );
        for d in [f.data(), f.home()] {
            std::fs::create_dir_all(d).unwrap();
        }
        let path = std::env::var("PATH").unwrap_or_default();
        let jq = lookup("jq", &path).unwrap_or_else(|| panic!("guard: jq not found"));
        std::os::unix::fs::symlink(jq, f.fakebin().join("jq")).unwrap();
        f.set_agents(&serde_json::json!([]));
        f
    }

    pub fn data(&self) -> PathBuf {
        self.tmp.join("data")
    }

    pub fn fakebin(&self) -> PathBuf {
        self.tmp.join("fakebin")
    }

    pub fn home(&self) -> PathBuf {
        self.tmp.join("home")
    }

    /// `calls/{name}`: one line of arguments per call (and `curl`'s stdin);
    /// `calls/{name}.in`: a clipboard tool's stdin.
    pub fn calls(&self) -> PathBuf {
        self.tmp.join("calls")
    }

    /// `answers/{name}.sh`: what the fake `name` does after recording a call.
    pub fn answers(&self) -> PathBuf {
        self.tmp.join("answers")
    }

    /// Makes the fake `name` source `sh` after it records a call.
    pub fn script(&self, name: &str, sh: &str) {
        std::fs::write(self.answers().join(format!("{name}.sh")), sh).unwrap();
    }

    /// One line per desktop notification.
    pub fn sent_log(&self) -> PathBuf {
        self.tmp.join("sent.log")
    }

    /// The lines of `calls/{name}`: one per call of that fake.
    pub fn calls_of(&self, name: &str) -> Vec<String> {
        lines_of(&self.calls().join(name))
    }

    /// How many desktop notifications the fakes have shown.
    pub fn sends(&self) -> usize {
        std::fs::read_to_string(self.sent_log()).map_or(0, |t| t.lines().count())
    }

    /// How many times the fake `claude agents --json` ran (not `claude -p`).
    pub fn polls(&self) -> usize {
        std::fs::read_to_string(self.calls().join("claude"))
            .map_or(0, |t| t.lines().filter(|l| *l == "agents --json").count())
    }

    /// What the fake `claude agents` prints.
    pub fn set_agents(&self, v: &serde_json::Value) {
        std::fs::write(self.tmp.join("agents.json"), v.to_string()).unwrap();
    }

    /// Opt-in: `jq` exits 127, as if it were missing.
    pub fn break_jq(&self) {
        write_exec(&self.fakebin().join("jq"), "#!/bin/sh\nexit 127\n");
    }

    /// Opt-in: one more `WATCHKEEPER_*` variable in `env()`, for a test that
    /// tunes the agent (kept in a file, so every later `env()` sees it).
    pub fn set_env(&self, key: &str, value: &str) {
        use std::io::Write;
        assert!(
            key.starts_with("WATCHKEEPER_"),
            "only WATCHKEEPER_* variables"
        );
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.tmp.join("extra.env"))
            .unwrap();
        writeln!(f, "{key}={value}").unwrap();
    }

    pub fn env(&self) -> Vec<(String, String)> {
        let s = |p: PathBuf| p.to_str().unwrap().to_string();
        let mut env: Vec<(String, String)> = vec![
            ("WATCHKEEPER_DIR".into(), s(self.data())),
            (
                "PATH".into(),
                format!("{}:/usr/bin:/bin", self.fakebin().display()),
            ),
            ("HOME".into(), s(self.home())),
            ("WATCHKEEPER_SECRET_BACKEND".into(), "file".into()),
            (
                "WATCHKEEPER_CLAUDE".into(),
                s(self.fakebin().join("claude")),
            ),
            ("WATCHKEEPER_SLACK_API_BASE".into(), DEAD_SLACK_API.into()),
            (
                "WATCHKEEPER_SYSTEM_APPS".into(),
                s(self.tmp.join("system-apps")),
            ),
        ];
        if let Ok(extra) = std::fs::read_to_string(self.tmp.join("extra.env")) {
            env.extend(
                extra
                    .lines()
                    .filter_map(|l| l.split_once('='))
                    .map(|(k, v)| (k.to_string(), v.to_string())),
            );
        }
        env
    }

    /// Panics unless every guarded name resolves to a fake on `env()`'s `PATH`.
    pub fn check(&self) {
        guard(&self.fakebin(), &self.env());
    }

    /// The binary with only `env()` and `TZ=UTC`, after `check()`.
    pub fn cmd(&self, args: &[&str]) -> Command {
        self.check();
        let mut c = Command::new(env!("CARGO_BIN_EXE_watchkeeper"));
        c.args(args).env_clear().envs(self.env()).env("TZ", "UTC");
        c
    }
}

#[test]
#[should_panic(expected = "guard: WATCHKEEPER_SYSTEM_APPS")]
fn guard_refuses_the_real_applications_folder() {
    let t = tempdir();
    let f = Fakes::new(t.path());
    let env: Vec<(String, String)> = f
        .env()
        .into_iter()
        .map(|(k, v)| match k.as_str() {
            "WATCHKEEPER_SYSTEM_APPS" => (k, "/Applications".into()),
            _ => (k, v),
        })
        .collect();
    guard(&f.fakebin(), &env);
}

#[test]
#[should_panic(expected = "guard: osascript")]
fn fakes_guard_refuses_real_tools() {
    let t = tempdir();
    let f = Fakes::new(t.path());
    f.check();
    std::fs::remove_file(f.fakebin().join("osascript")).unwrap();
    f.check();
}

#[test]
#[should_panic(expected = "guard: WATCHKEEPER_SLACK_API_BASE")]
fn fakes_guard_refuses_a_slack_base_off_loopback() {
    let t = tempdir();
    let f = Fakes::new(t.path());
    f.check();
    let mut env = f.env();
    env.retain(|(k, _)| k != "WATCHKEEPER_SLACK_API_BASE");
    guard(&f.fakebin(), &env);
}

/// `set_env` appends, and the child gets a key's last value: the guard
/// checks that value of `env()`. (A value a test sets on the `Command` after
/// `cmd()` is not seen by the guard.)
#[test]
#[should_panic(expected = "guard: WATCHKEEPER_SLACK_API_BASE")]
fn fakes_guard_reads_the_value_the_child_gets() {
    let t = tempdir();
    let f = Fakes::new(t.path());
    f.check();
    f.set_env("WATCHKEEPER_SLACK_API_BASE", "https://slack.com/api");
    f.check();
}

#[test]
#[should_panic(expected = "guard: tmux")]
fn fakes_guard_covers_terminal_tools() {
    let t = tempdir();
    let f = Fakes::new(t.path());
    f.check();
    std::fs::remove_file(f.fakebin().join("tmux")).unwrap();
    f.check();
}

#[test]
#[should_panic(expected = "guard: pbcopy")]
fn fixture_guard_covers_terminal_tools() {
    let fx = fixture();
    fx.cmd(&["status"]);
    std::fs::remove_file(fx.dir.join("bin/pbcopy")).unwrap();
    fx.cmd(&["status"]);
}

#[test]
fn osascript_fake_counts_only_notifications() {
    let t = tempdir();
    let f = Fakes::new(t.path());
    // The fake by its full path: a bare `osascript` could be the real one.
    let run = |script: &str| {
        let st = Command::new(f.fakebin().join("osascript"))
            .args(["-e", script])
            .env_clear()
            .stdin(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(st.success());
    };
    run("tell application id \"x\" to activate");
    assert_eq!(f.sends(), 0);
    assert_eq!(f.calls_of("osascript").len(), 1);
    run("display notification \"b\"");
    assert_eq!(f.sends(), 1);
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
