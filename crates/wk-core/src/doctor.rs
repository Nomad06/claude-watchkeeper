//! The `watchkeeper doctor` checks (spec `states-and-data.md` §7). Every
//! machine-specific lookup goes through `Probe`, so tests don't need the machine.

use crate::agents::Agent;
use crate::config::Config;
use crate::copy;
use crate::notify;
use crate::problems::Problem;
use crate::proc::RunError;
use crate::sessions::List;
use crate::steps::{self, Channel};
use serde_json::{Map, Value};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Ok,
    Info,
    Warn,
    Error,
}

impl Level {
    pub fn word(self) -> &'static str {
        match self {
            Level::Ok => "ok",
            Level::Info => "info",
            Level::Warn => "warn",
            Level::Error => "error",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Check {
    pub id: &'static str,
    pub level: Level,
    pub title: String,
    pub detail: String,
    pub fix_command: Option<String>,
}

impl Check {
    /// `{id, ok, level, title, detail, fix_command?}`.
    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("id".into(), self.id.into());
        m.insert("ok".into(), (self.level == Level::Ok).into());
        m.insert("level".into(), self.level.word().into());
        m.insert("title".into(), self.title.as_str().into());
        m.insert("detail".into(), self.detail.as_str().into());
        if let Some(f) = &self.fix_command {
            m.insert("fix_command".into(), f.as_str().into());
        }
        Value::Object(m)
    }
}

/// Runs a program with arguments and gives its stdout.
pub type RunFn<'a> = &'a dyn Fn(&str, &[&str]) -> Result<Vec<u8>, RunError>;

pub struct Probe<'a> {
    pub env: &'a dyn Fn(&str) -> Option<String>,
    pub run: RunFn<'a>,
    pub exists: &'a dyn Fn(&Path) -> bool,
    /// An executable regular file.
    pub executable: &'a dyn Fn(&Path) -> bool,
    /// The running agent's `version`, asked over `agent.sock` within 200 ms.
    pub agent: &'a dyn Fn() -> Option<String>,
    pub mac: bool,
    pub root: &'a Path,
    pub home: &'a Path,
    pub version: &'a str,
}

fn check(id: &'static str, level: Level, title: &str, detail: &str) -> Check {
    Check {
        id,
        level,
        title: title.into(),
        detail: detail.into(),
        fix_command: None,
    }
}

/// `notify` read like `channels()` in `scripts/lib.sh`: `(desktop, slack)`.
fn channels(cfg: &Config) -> (bool, bool) {
    let chs = steps::channels(cfg);
    (
        chs.contains(&Channel::Desktop),
        chs.contains(&Channel::Slack),
    )
}

/// `$PATH` entries followed by `extra`, each joined with `name`.
fn candidates(p: &Probe, name: &str, extra: &[PathBuf]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = (p.env)("PATH")
        .unwrap_or_default()
        .split(':')
        .filter(|d| !d.is_empty())
        .map(|d| Path::new(d).join(name))
        .collect();
    out.extend(extra.iter().cloned());
    out
}

fn claude_check(agents: &Result<Vec<Agent>, Problem>) -> Check {
    match agents {
        Ok(_) => check(
            "claude",
            Level::Ok,
            copy::DOCTOR_CLAUDE_OK_TITLE,
            copy::DOCTOR_CLAUDE_OK_DETAIL,
        ),
        Err(p) if p.id == "claude_missing" => check(
            "claude",
            Level::Error,
            copy::CLAUDE_MISSING_TITLE,
            copy::CLAUDE_MISSING_DETAIL,
        ),
        Err(_) => Check {
            fix_command: Some(copy::CLAUDE_UPDATE.into()),
            ..check(
                "claude",
                Level::Error,
                copy::CLAUDE_CANNOT_LIST_TITLE,
                copy::DOCTOR_CLAUDE_CANNOT_LIST_DETAIL,
            )
        },
    }
}

fn jq_check(p: &Probe) -> Check {
    let extra = [
        PathBuf::from("/usr/bin/jq"),
        PathBuf::from("/opt/homebrew/bin/jq"),
        PathBuf::from("/usr/local/bin/jq"),
        p.root.join("bin/jq"),
    ];
    match candidates(p, "jq", &extra).iter().find(|c| (p.exists)(c)) {
        Some(found) => check(
            "jq",
            Level::Ok,
            copy::DOCTOR_JQ_TITLE,
            &found.display().to_string(),
        ),
        None => check(
            "jq",
            Level::Error,
            copy::DOCTOR_JQ_MISSING,
            copy::DOCTOR_RUN_INSTALLER,
        ),
    }
}

struct Plugin {
    version: Option<String>,
    hooks: usize,
    enabled: bool,
}

/// The plugin as Claude Code installed it: `installed_plugins.json` gives the
/// folder, `settings.json` says whether it is switched off.
fn read_plugin(home: &Path) -> Option<Plugin> {
    if home.as_os_str().is_empty() {
        return None;
    }
    let claude = home.join(".claude");
    let text = std::fs::read(claude.join("plugins/installed_plugins.json")).ok()?;
    let v: Value = serde_json::from_slice(&text).ok()?;
    let loc = v
        .get("plugins")?
        .get(copy::PLUGIN_ID)?
        .get(0)?
        .get("installPath")?
        .as_str()?;
    let dir = Path::new(loc);
    let manifest = std::fs::read(dir.join(".claude-plugin/plugin.json")).ok()?;
    let manifest: Value = serde_json::from_slice(&manifest).ok()?;
    let version = manifest
        .get("version")
        .and_then(Value::as_str)
        .map(String::from);
    let hooks = std::fs::read(dir.join("hooks/hooks.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .map_or(0, |h| count_hooks(&h));
    let off = std::fs::read(claude.join("settings.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|s| s.pointer("/enabledPlugins")?.get(copy::PLUGIN_ID).cloned())
        == Some(Value::Bool(false));
    Some(Plugin {
        version,
        hooks,
        enabled: !off,
    })
}

/// Every object in a `hooks` array under an event.
fn count_hooks(v: &Value) -> usize {
    let Some(events) = v.get("hooks").and_then(Value::as_object) else {
        return 0;
    };
    events
        .values()
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(|group| group.get("hooks").and_then(Value::as_array))
        .map(Vec::len)
        .sum()
}

fn plugin_check(plugin: &Option<Plugin>) -> Check {
    match plugin {
        Some(pl) if !pl.enabled => Check {
            fix_command: Some(copy::doctor_plugin_enable_fix()),
            ..check(
                "plugin",
                Level::Error,
                copy::DOCTOR_PLUGIN_OFF_TITLE,
                copy::DOCTOR_PLUGIN_OFF_DETAIL,
            )
        },
        Some(pl) => check(
            "plugin",
            Level::Ok,
            &copy::doctor_plugin_title(pl.version.as_deref().unwrap_or("?")),
            &copy::doctor_plugin_hooks(pl.hooks),
        ),
        None => check(
            "plugin",
            Level::Error,
            copy::DOCTOR_PLUGIN_MISSING,
            copy::DOCTOR_RUN_INSTALLER,
        ),
    }
}

fn binary_check(p: &Probe, plugin: &Option<Plugin>) -> Check {
    let title = copy::doctor_binary_title(p.version);
    if let Some(pv) = plugin.as_ref().and_then(|pl| pl.version.as_deref()) {
        if pv != p.version {
            return check(
                "binary",
                Level::Warn,
                &copy::doctor_binary_mismatch(p.version, pv),
                copy::DOCTOR_RUN_INSTALLER,
            );
        }
    }
    let detail = if installed(p) {
        copy::DOCTOR_BINARY_HOOKS
    } else {
        copy::DOCTOR_BASH_HOOKS
    };
    check("binary", Level::Ok, &title, detail)
}

/// `{home}/Library/LaunchAgents/{label}.plist` on macOS, else the systemd
/// user unit. No home, no service file.
fn service_file(p: &Probe) -> Option<PathBuf> {
    if p.home.as_os_str().is_empty() {
        return None;
    }
    Some(if p.mac {
        p.home
            .join("Library/LaunchAgents")
            .join(format!("{}.plist", copy::SERVICE_LABEL))
    } else {
        p.home.join(".config/systemd/user").join(copy::SYSTEMD_UNIT)
    })
}

fn installed(p: &Probe) -> bool {
    (p.executable)(&p.root.join("bin/watchkeeper"))
}

/// Runs only when the binary is installed; the fix is text, never run.
fn agent_check(p: &Probe) -> Option<Check> {
    if !installed(p) {
        return None;
    }
    if let Some(v) = (p.agent)() {
        return Some(check(
            "agent",
            Level::Ok,
            &copy::doctor_agent_title(&v),
            copy::DOCTOR_AGENT_RUNNING,
        ));
    }
    Some(match service_file(p).filter(|f| (p.exists)(f)) {
        Some(_) => Check {
            fix_command: Some(copy::doctor_agent_fix(p.mac)),
            ..check(
                "agent",
                Level::Warn,
                copy::DOCTOR_AGENT_DOWN_TITLE,
                copy::DOCTOR_AGENT_DOWN_DETAIL,
            )
        },
        None => check(
            "agent",
            Level::Info,
            copy::DOCTOR_AGENT_MISSING_TITLE,
            copy::DOCTOR_AGENT_MISSING_DETAIL,
        ),
    })
}

fn app_installed(p: &Probe) -> bool {
    if !p.mac || p.home.as_os_str().is_empty() {
        return false;
    }
    // `WATCHKEEPER_SYSTEM_APPS` stands in for /Applications in tests only,
    // as in install.sh, so a test never looks at (or `pgrep`s for) the
    // machine's own app.
    let system = (p.env)("WATCHKEEPER_SYSTEM_APPS")
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| "/Applications".into());
    let apps = [
        Path::new(&system).join("Watchkeeper.app"),
        p.home.join("Applications/Watchkeeper.app"),
    ];
    apps.iter().any(|a| (p.exists)(a))
}

/// (M4) On Linux when binary + systemd unit exist, or on macOS when binary + launchd plist + Watchkeeper.app exist, nothing needs jq.
fn jq_needed(p: &Probe) -> bool {
    !installed(p)
        || !service_file(p).is_some_and(|f| (p.exists)(&f))
        || (p.mac && !app_installed(p))
}

fn menu_bar_check(p: &Probe) -> Option<Check> {
    if !app_installed(p) {
        return None;
    }
    let running = (p.run)("/usr/bin/pgrep", &["-x", "Watchkeeper"]).is_ok();
    Some(if running {
        check(
            "menu_bar",
            Level::Ok,
            copy::DOCTOR_MENU_BAR,
            copy::DOCTOR_WATCHKEEPER_APP_RUNNING,
        )
    } else {
        check(
            "menu_bar",
            Level::Warn,
            copy::DOCTOR_MENU_BAR,
            copy::DOCTOR_WATCHKEEPER_APP_NOT_RUNNING,
        )
    })
}

fn desktop_check(p: &Probe, on: bool) -> Check {
    let title = if p.mac {
        copy::DOCTOR_MAC_NOTIFICATIONS
    } else {
        copy::DOCTOR_DESKTOP_NOTIFICATIONS
    };
    if !on {
        return check("desktop", Level::Info, title, copy::DOCTOR_OFF);
    }
    if !p.mac {
        let extra = [
            PathBuf::from("/usr/bin/notify-send"),
            PathBuf::from("/usr/local/bin/notify-send"),
        ];
        if !candidates(p, "notify-send", &extra)
            .iter()
            .any(|c| (p.exists)(c))
        {
            return check(
                "desktop",
                Level::Warn,
                title,
                copy::DOCTOR_NOTIFY_SEND_MISSING,
            );
        }
    }
    check("desktop", Level::Ok, title, copy::DOCTOR_ON)
}

/// Where a set of secrets is. Existence only: their values are never read.
enum Stored {
    Keychain,
    File,
    /// A secret file others can read.
    Open(PathBuf),
    Missing,
}

fn stored(p: &Probe, names: &[&str]) -> Stored {
    let keychain = p.mac && (p.env)("WATCHKEEPER_SECRET_BACKEND").as_deref() != Some("file");
    if keychain {
        let all = names.iter().all(|name| {
            let args = [
                "find-generic-password",
                "-s",
                "claude-watchkeeper",
                "-a",
                name,
            ];
            (p.run)("security", &args).is_ok()
        });
        return if all {
            Stored::Keychain
        } else {
            Stored::Missing
        };
    }
    for name in names {
        let path = p.root.join("secrets").join(name);
        match std::fs::metadata(&path) {
            Ok(meta) if meta.is_file() => {
                if meta.permissions().mode() & 0o077 != 0 {
                    return Stored::Open(path);
                }
            }
            _ => return Stored::Missing,
        }
    }
    Stored::File
}

/// A check for stored secrets: ok in Keychain or a secret file, warn when a
/// file is open to others, else `missing`.
fn stored_check(p: &Probe, names: &[&str], ok_title: &str, missing: Check) -> Check {
    match stored(p, names) {
        Stored::Keychain => check(
            missing.id,
            Level::Ok,
            ok_title,
            copy::DOCTOR_SLACK_IN_KEYCHAIN,
        ),
        Stored::File => check(missing.id, Level::Ok, ok_title, copy::DOCTOR_SLACK_IN_FILE),
        Stored::Open(path) => Check {
            fix_command: Some(copy::doctor_chmod_fix(&path.display().to_string())),
            ..check(
                missing.id,
                Level::Warn,
                ok_title,
                copy::DOCTOR_SLACK_FILE_OPEN,
            )
        },
        Stored::Missing => missing,
    }
}

/// The `slack` check, and in app mode `slack_fallback`: the agent sends with
/// the app tokens, the bash timers (no agent) only through a webhook link. A
/// missing link is a warning while the agent isn't running (`agent_up`).
fn slack_checks(p: &Probe, cfg: &Config, agent_up: bool) -> Vec<Check> {
    if cfg.get("slack_mode") != Some("app") {
        let missing = check(
            "slack",
            Level::Error,
            copy::DOCTOR_SLACK_MISSING_TITLE,
            copy::DOCTOR_SLACK_MISSING_DETAIL,
        );
        return vec![stored_check(
            p,
            &["slack-webhook"],
            copy::DOCTOR_SLACK_OK_TITLE,
            missing,
        )];
    }
    let app = stored_check(
        p,
        &[
            notify::SLACK_BOT_SECRET,
            notify::SLACK_APP_SECRET,
            notify::SLACK_CHANNEL_SECRET,
        ],
        copy::DOCTOR_SLACK_APP_TITLE,
        check(
            "slack",
            Level::Error,
            copy::DOCTOR_SLACK_APP_MISSING_TITLE,
            copy::DOCTOR_SLACK_MISSING_DETAIL,
        ),
    );
    let (level, detail) = if agent_up {
        (Level::Info, copy::DOCTOR_SLACK_FALLBACK_MISSING_DETAIL)
    } else {
        (Level::Warn, copy::DOCTOR_SLACK_FALLBACK_DOWN_DETAIL)
    };
    let fallback = stored_check(
        p,
        &["slack-webhook"],
        copy::DOCTOR_SLACK_FALLBACK_TITLE,
        check(
            "slack_fallback",
            level,
            copy::DOCTOR_SLACK_FALLBACK_MISSING_TITLE,
            detail,
        ),
    );
    vec![app, fallback]
}

/// The checks in spec §7 order.
pub fn checks(
    p: &Probe,
    agents: &Result<Vec<Agent>, Problem>,
    list: &List,
    cfg: &Config,
) -> Vec<Check> {
    let (desktop, slack) = channels(cfg);
    let plugin = read_plugin(p.home);
    let mut out = vec![claude_check(agents)];
    if jq_needed(p) {
        out.push(jq_check(p));
    }
    out.push(plugin_check(&plugin));
    out.push(binary_check(p, &plugin));
    let agent = agent_check(p);
    let agent_up = agent.as_ref().is_some_and(|c| c.level == Level::Ok);
    out.extend(agent);
    out.extend(menu_bar_check(p));
    out.push(desktop_check(p, desktop));
    if slack {
        out.extend(slack_checks(p, cfg, agent_up));
    }
    if let Some(pr) = list
        .problems
        .iter()
        .find(|pr| pr.id == "sessions_before_install")
    {
        out.push(check("before_install", Level::Info, &pr.title, &pr.detail));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::problems;
    use crate::testutil::{tempdir, TempDir};
    use std::cell::RefCell;

    struct World {
        dir: TempDir,
        calls: RefCell<Vec<String>>,
        mac: bool,
        env: Vec<(&'static str, String)>,
        existing: Vec<PathBuf>,
        executables: Vec<PathBuf>,
        home_unset: bool,
        run_ok: bool,
        version: &'static str,
        /// What the running agent answers to `version`.
        agent: Option<String>,
        agent_asked: std::cell::Cell<usize>,
    }

    impl World {
        fn new() -> World {
            let dir = tempdir();
            let w = World {
                dir,
                calls: RefCell::new(Vec::new()),
                mac: true,
                env: vec![("WATCHKEEPER_SECRET_BACKEND", "file".into())],
                existing: vec![
                    PathBuf::from("/usr/bin/jq"),
                    PathBuf::from("/Applications/Watchkeeper.app"),
                ],
                executables: Vec::new(),
                home_unset: false,
                run_ok: true,
                version: "1.2.3",
                agent: None,
                agent_asked: std::cell::Cell::new(0),
            };
            let plug = w.dir.path().join("plugin");
            std::fs::create_dir_all(plug.join(".claude-plugin")).unwrap();
            std::fs::create_dir_all(plug.join("hooks")).unwrap();
            std::fs::write(
                plug.join(".claude-plugin/plugin.json"),
                r#"{"version":"1.2.3"}"#,
            )
            .unwrap();
            let hook = r#"{"hooks":[{"type":"command","command":"x"}]}"#;
            std::fs::write(
                plug.join("hooks/hooks.json"),
                format!(r#"{{"hooks":{{"A":[{hook}],"B":[{hook},{hook}]}}}}"#),
            )
            .unwrap();
            let mk = w.dir.path().join("home/.claude/plugins");
            std::fs::create_dir_all(&mk).unwrap();
            std::fs::write(
                mk.join("installed_plugins.json"),
                format!(
                    r#"{{"version":2,"plugins":{{"{}":[{{"scope":"user","installPath":"{}","version":"1.2.3"}}]}}}}"#,
                    copy::PLUGIN_ID,
                    plug.display()
                ),
            )
            .unwrap();
            w
        }

        fn root(&self) -> PathBuf {
            self.dir.path().join("wk")
        }

        fn secret(&self, mode: u32) {
            let d = self.root().join("secrets");
            std::fs::create_dir_all(&d).unwrap();
            let f = d.join("slack-webhook");
            std::fs::write(&f, "x").unwrap();
            std::fs::set_permissions(&f, std::fs::Permissions::from_mode(mode)).unwrap();
        }

        fn go(&self, agents: Result<Vec<Agent>, Problem>, list: &List, cfg: &str) -> Vec<Check> {
            let env = |k: &str| {
                self.env
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| v.clone())
            };
            let run = |prog: &str, args: &[&str]| {
                self.calls
                    .borrow_mut()
                    .push(format!("{prog} {}", args.join(" ")));
                if self.run_ok {
                    Ok(Vec::new())
                } else {
                    Err(RunError::Failed)
                }
            };
            let exists = |p: &Path| self.existing.iter().any(|e| e == p);
            let executable = |p: &Path| self.executables.iter().any(|e| e == p);
            let agent = || {
                self.agent_asked.set(self.agent_asked.get() + 1);
                self.agent.clone()
            };
            let root = self.root();
            let home = if self.home_unset {
                PathBuf::new()
            } else {
                self.dir.path().join("home")
            };
            let probe = Probe {
                env: &env,
                run: &run,
                exists: &exists,
                executable: &executable,
                agent: &agent,
                mac: self.mac,
                root: &root,
                home: &home,
                version: self.version,
            };
            checks(&probe, &agents, list, &Config::parse(cfg))
        }

        fn install_binary(&mut self) {
            let bin = self.root().join("bin/watchkeeper");
            self.executables.push(bin);
        }

        fn service_file(&self, mac: bool) -> PathBuf {
            let home = self.dir.path().join("home");
            if mac {
                home.join("Library/LaunchAgents/io.github.nomad06.watchkeeper.plist")
            } else {
                home.join(".config/systemd/user/watchkeeper-agent.service")
            }
        }
    }

    fn no_list() -> List {
        List {
            sessions: Vec::new(),
            problems: Vec::new(),
        }
    }

    fn ids(c: &[Check]) -> Vec<&'static str> {
        c.iter().map(|c| c.id).collect()
    }

    fn find<'a>(c: &'a [Check], id: &str) -> &'a Check {
        c.iter().find(|c| c.id == id).unwrap()
    }

    #[test]
    fn all_ok_mac() {
        let w = World::new();
        w.secret(0o600);
        let list = List {
            sessions: Vec::new(),
            problems: vec![problems::before_install(1)],
        };
        let c = w.go(Ok(Vec::new()), &list, "notify=desktop,slack");
        assert_eq!(
            ids(&c),
            [
                "claude",
                "jq",
                "plugin",
                "binary",
                "menu_bar",
                "desktop",
                "slack",
                "before_install"
            ]
        );
        for x in &c {
            if x.id == "before_install" {
                assert_eq!(x.level, Level::Info);
                assert_eq!(x.title, "1 session started before install");
            } else {
                assert_eq!(x.level, Level::Ok, "{}", x.id);
            }
        }
        let words: Vec<(String, String)> = c
            .iter()
            .take(7)
            .map(|x| (x.title.clone(), x.detail.clone()))
            .collect();
        let want = [
            ("Claude Code lists sessions", "claude agents"),
            ("jq", "/usr/bin/jq"),
            ("plugin watchkeeper 1.2.3", "3 hooks"),
            ("watchkeeper 1.2.3", "hooks run in bash"),
            ("menu bar", "Watchkeeper.app is running"),
            ("Mac notifications", "on"),
            ("Slack link", "in a secret file"),
        ];
        for (got, w) in words.iter().zip(want) {
            assert_eq!((got.0.as_str(), got.1.as_str()), w);
        }
    }

    #[test]
    fn claude_missing_and_bad_shape() {
        let w = World::new();
        let c = w.go(Err(problems::claude_missing()), &no_list(), "");
        let x = find(&c, "claude");
        assert_eq!(x.level, Level::Error);
        assert_eq!(x.title, "Claude Code not found");
        assert_eq!(
            x.detail,
            "Install it, then run the watchkeeper installer again."
        );
        assert!(x.fix_command.is_none());
        let c = w.go(Err(problems::claude_cannot_list()), &no_list(), "");
        let x = find(&c, "claude");
        assert_eq!(x.level, Level::Error);
        assert_eq!(x.title, "Claude Code can't list sessions");
        assert_eq!(x.detail, "Update Claude Code, then run the checks again.");
        assert_eq!(x.fix_command.as_deref(), Some("claude update"));
    }

    #[test]
    fn slack_link_existence_only() {
        let w = World::new();
        let cfg = "notify=slack";
        // File backend, no file.
        let c = w.go(Ok(Vec::new()), &no_list(), cfg);
        let x = find(&c, "slack");
        assert_eq!(x.level, Level::Error);
        assert_eq!(x.title, "Slack link is missing");
        assert_eq!(
            x.detail,
            "Run the installer with --notifications to connect it again."
        );
        // Mode 0644.
        w.secret(0o644);
        let c = w.go(Ok(Vec::new()), &no_list(), cfg);
        let x = find(&c, "slack");
        assert_eq!(x.level, Level::Warn);
        assert_eq!(x.title, "Slack link");
        assert_eq!(x.detail, "the secret file can be read by others");
        assert_eq!(
            x.fix_command.as_deref(),
            Some(format!("chmod 600 {}/secrets/slack-webhook", w.root().display()).as_str())
        );
        // Keychain on a Mac without the file backend.
        let mut k = World::new();
        k.env.clear();
        let c = k.go(Ok(Vec::new()), &no_list(), cfg);
        let x = find(&c, "slack");
        assert_eq!((x.level, x.detail.as_str()), (Level::Ok, "in Keychain"));
        k.run_ok = false;
        let c = k.go(Ok(Vec::new()), &no_list(), cfg);
        assert_eq!(find(&c, "slack").level, Level::Error);
        for w in [&w, &k] {
            for call in w.calls.borrow().iter() {
                assert!(!call.split(' ').any(|a| a == "-w"), "{call}");
            }
        }
        assert!(k.calls.borrow().contains(
            &"security find-generic-password -s claude-watchkeeper -a slack-webhook".to_string()
        ));
    }

    #[test]
    fn linux_wording() {
        let mut w = World::new();
        w.mac = false;
        w.existing.push(PathBuf::from("/usr/bin/notify-send"));
        w.secret(0o600);
        let c = w.go(Ok(Vec::new()), &no_list(), "notify=desktop,slack");
        assert!(!ids(&c).contains(&"menu_bar"));
        let d = find(&c, "desktop");
        assert_eq!(
            (d.title.as_str(), d.level),
            ("Desktop notifications", Level::Ok)
        );
        assert_eq!(find(&c, "slack").detail, "in a secret file");
        w.existing.retain(|p| !p.ends_with("notify-send"));
        let c = w.go(Ok(Vec::new()), &no_list(), "");
        let d = find(&c, "desktop");
        assert_eq!(d.level, Level::Warn);
        assert_eq!(d.detail, "notify-send is missing");
    }

    #[test]
    fn menu_bar_check_only_when_installed() {
        let mut w = World::new();
        w.existing.retain(|p| !p.ends_with("Watchkeeper.app"));
        let c = w.go(Ok(Vec::new()), &no_list(), "");
        assert!(!ids(&c).contains(&"menu_bar"));
        // Installed in the home folder, not running.
        w.existing
            .push(w.dir.path().join("home/Applications/Watchkeeper.app"));
        w.run_ok = false;
        let c = w.go(Ok(Vec::new()), &no_list(), "");
        let x = find(&c, "menu_bar");
        assert_eq!(x.level, Level::Warn);
        assert_eq!(x.title, "menu bar");
        assert_eq!(
            x.detail,
            "Watchkeeper.app is not running. Open it from Applications."
        );
        assert_eq!(*w.calls.borrow(), ["/usr/bin/pgrep -x Watchkeeper"]);
    }

    #[test]
    fn system_apps_override_replaces_slash_applications() {
        // World::new() has /Applications/Watchkeeper.app. With the override
        // pointing elsewhere, that copy no longer counts and pgrep never runs.
        let mut w = World::new();
        let sys = w.dir.path().join("system-apps");
        w.env
            .push(("WATCHKEEPER_SYSTEM_APPS", sys.display().to_string()));
        let c = w.go(Ok(Vec::new()), &no_list(), "");
        assert!(!ids(&c).contains(&"menu_bar"));
        assert!(w.calls.borrow().iter().all(|c| !c.contains("pgrep")));
        // The app in the override folder counts.
        w.existing.push(sys.join("Watchkeeper.app"));
        let c = w.go(Ok(Vec::new()), &no_list(), "");
        assert!(ids(&c).contains(&"menu_bar"));
    }

    #[test]
    fn version_mismatch_warns() {
        let mut w = World::new();
        w.version = "9.9.9";
        let c = w.go(Ok(Vec::new()), &no_list(), "");
        let x = find(&c, "binary");
        assert_eq!(x.level, Level::Warn);
        assert_eq!(x.title, "watchkeeper 9.9.9 doesn't match the plugin 1.2.3");
        assert_eq!(x.detail, "Run the watchkeeper installer again.");
        // No plugin: an error for the plugin, no compare for the binary.
        std::fs::remove_dir_all(w.dir.path().join("home/.claude")).unwrap();
        let c = w.go(Ok(Vec::new()), &no_list(), "");
        let p = find(&c, "plugin");
        assert_eq!(p.level, Level::Error);
        assert_eq!(p.title, "watchkeeper plugin not found");
        assert_eq!(p.detail, "Run the watchkeeper installer again.");
        assert_eq!(find(&c, "binary").level, Level::Ok);
    }

    #[test]
    fn plugin_installed_enabled_is_ok() {
        let w = World::new();
        let settings = w.dir.path().join("home/.claude/settings.json");
        // No settings file, then an explicit true: both are on.
        let c = w.go(Ok(Vec::new()), &no_list(), "");
        assert_eq!(find(&c, "plugin").level, Level::Ok);
        std::fs::write(
            &settings,
            format!(r#"{{"enabledPlugins":{{"{}":true}}}}"#, copy::PLUGIN_ID),
        )
        .unwrap();
        let c = w.go(Ok(Vec::new()), &no_list(), "");
        assert_eq!(find(&c, "plugin").level, Level::Ok);
        // A missing key is on too.
        std::fs::write(&settings, r#"{"enabledPlugins":{"other@x":false}}"#).unwrap();
        let c = w.go(Ok(Vec::new()), &no_list(), "");
        assert_eq!(find(&c, "plugin").level, Level::Ok);
    }

    #[test]
    fn plugin_explicit_false_is_off() {
        let w = World::new();
        std::fs::write(
            w.dir.path().join("home/.claude/settings.json"),
            format!(r#"{{"enabledPlugins":{{"{}":false}}}}"#, copy::PLUGIN_ID),
        )
        .unwrap();
        let c = w.go(Ok(Vec::new()), &no_list(), "");
        let x = find(&c, "plugin");
        assert_eq!(x.level, Level::Error);
        assert_eq!(x.title, "plugin watchkeeper is off");
        assert_eq!(x.detail, "Switch it on again.");
        assert_eq!(
            x.fix_command.as_deref(),
            Some("claude plugin enable watchkeeper@claude-watchkeeper")
        );
    }

    #[test]
    fn plugin_marketplace_only_is_missing() {
        let w = World::new();
        let plugins = w.dir.path().join("home/.claude/plugins");
        std::fs::remove_file(plugins.join("installed_plugins.json")).unwrap();
        std::fs::write(
            plugins.join("known_marketplaces.json"),
            r#"{"claude-watchkeeper":{"installLocation":"/nowhere"}}"#,
        )
        .unwrap();
        let c = w.go(Ok(Vec::new()), &no_list(), "");
        let x = find(&c, "plugin");
        assert_eq!(x.level, Level::Error);
        assert_eq!(x.title, "watchkeeper plugin not found");
        // Bad JSON and a missing key give the same answer.
        std::fs::write(plugins.join("installed_plugins.json"), "{").unwrap();
        let c = w.go(Ok(Vec::new()), &no_list(), "");
        assert_eq!(find(&c, "plugin").title, "watchkeeper plugin not found");
        std::fs::write(plugins.join("installed_plugins.json"), r#"{"plugins":{}}"#).unwrap();
        let c = w.go(Ok(Vec::new()), &no_list(), "");
        assert_eq!(find(&c, "plugin").title, "watchkeeper plugin not found");
    }

    #[test]
    fn binary_hooks_words() {
        let mut w = World::new();
        w.executables.push(w.root().join("bin/watchkeeper"));
        let c = w.go(Ok(Vec::new()), &no_list(), "");
        let x = find(&c, "binary");
        assert_eq!(x.level, Level::Ok);
        assert_eq!(x.title, "watchkeeper 1.2.3");
        assert_eq!(x.detail, "hooks run in the binary");
    }

    #[test]
    fn unset_home_fails_cleanly() {
        let mut w = World::new();
        w.home_unset = true;
        w.existing
            .push(PathBuf::from("Applications/Watchkeeper.app"));
        let c = w.go(Ok(Vec::new()), &no_list(), "");
        assert_eq!(find(&c, "plugin").level, Level::Error);
        assert!(!ids(&c).contains(&"menu_bar"));
    }

    #[test]
    fn jq_found_or_missing() {
        let mut w = World::new();
        w.existing.clear();
        let c = w.go(Ok(Vec::new()), &no_list(), "");
        let x = find(&c, "jq");
        assert_eq!(x.level, Level::Error);
        assert_eq!(x.title, "jq is missing");
        assert_eq!(x.detail, "Run the watchkeeper installer again.");
        w.existing.push(w.root().join("bin/jq"));
        let c = w.go(Ok(Vec::new()), &no_list(), "");
        assert_eq!(
            find(&c, "jq").detail,
            format!("{}/bin/jq", w.root().display())
        );
    }

    #[test]
    fn desktop_reads_notify_like_bash() {
        let w = World::new();
        let c = w.go(Ok(Vec::new()), &no_list(), "notify=macos");
        let d = find(&c, "desktop");
        assert_eq!((d.level, d.detail.as_str()), (Level::Ok, "on"));
        assert!(!ids(&c).contains(&"slack"));
        let c = w.go(Ok(Vec::new()), &no_list(), "notify=none");
        let d = find(&c, "desktop");
        assert_eq!((d.level, d.detail.as_str()), (Level::Info, "off"));
        assert_eq!(d.title, "Mac notifications");
    }

    #[test]
    fn before_install_shares_words() {
        let w = World::new();
        let pr = problems::before_install(3);
        let list = List {
            sessions: Vec::new(),
            problems: vec![pr.clone()],
        };
        let c = w.go(Ok(Vec::new()), &list, "");
        let x = find(&c, "before_install");
        assert_eq!(x.detail, pr.detail);
        assert_eq!(x.title, "3 sessions started before install");
        assert_eq!(x.level, Level::Info);
    }

    #[test]
    fn agent_running() {
        let mut w = World::new();
        w.install_binary();
        w.agent = Some("1.2.4".into());
        let c = w.go(Ok(Vec::new()), &no_list(), "");
        assert_eq!(
            ids(&c)[..6],
            ["claude", "jq", "plugin", "binary", "agent", "menu_bar"]
        );
        let x = find(&c, "agent");
        assert_eq!(
            (x.level, x.title.as_str(), x.detail.as_str()),
            (Level::Ok, "agent 1.2.4", "running")
        );
        assert!(x.fix_command.is_none());
        assert_eq!(w.agent_asked.get(), 1);
    }

    #[test]
    fn agent_down_with_service() {
        for (mac, fix) in [
            (
                true,
                "launchctl kickstart gui/$(id -u)/io.github.nomad06.watchkeeper",
            ),
            (false, "systemctl --user start watchkeeper-agent.service"),
        ] {
            let mut w = World::new();
            w.mac = mac;
            w.install_binary();
            w.existing.push(w.service_file(mac));
            let c = w.go(Ok(Vec::new()), &no_list(), "");
            let x = find(&c, "agent");
            assert_eq!(x.level, Level::Warn, "{mac}");
            assert_eq!(x.title, "agent is not running");
            assert_eq!(x.detail, "Pings use the bash timers until it starts again.");
            assert_eq!(x.fix_command.as_deref(), Some(fix));
            // The fix is text only: nothing ran it.
            assert!(w
                .calls
                .borrow()
                .iter()
                .all(|c| !c.contains("kickstart") && !c.starts_with("systemctl")));
        }
    }

    #[test]
    fn agent_not_installed() {
        let mut w = World::new();
        w.install_binary();
        // The other platform's service file doesn't count.
        w.existing.push(w.service_file(false));
        let c = w.go(Ok(Vec::new()), &no_list(), "");
        let x = find(&c, "agent");
        assert_eq!(x.level, Level::Info);
        assert_eq!(x.title, "agent not installed");
        assert_eq!(
            x.detail,
            "Pings use the bash timers. Run the watchkeeper installer again to add it."
        );
        assert!(x.fix_command.is_none());
    }

    #[test]
    fn no_agent_check_without_binary() {
        let mut w = World::new();
        w.agent = Some("1.2.3".into());
        w.existing.push(w.service_file(true));
        let c = w.go(Ok(Vec::new()), &no_list(), "");
        assert!(!ids(&c).contains(&"agent"));
        assert_eq!(w.agent_asked.get(), 0, "no socket asked");
    }

    #[test]
    fn jq_skipped_on_linux_with_agent() {
        let mut w = World::new();
        w.mac = false;
        w.existing.push(PathBuf::from("/usr/bin/notify-send"));
        w.install_binary();
        // The binary without the unit: jq is still checked.
        let c = w.go(Ok(Vec::new()), &no_list(), "");
        assert!(ids(&c).contains(&"jq"));
        w.existing.push(w.service_file(false));
        let c = w.go(Ok(Vec::new()), &no_list(), "");
        assert_eq!(ids(&c), ["claude", "plugin", "binary", "agent", "desktop"]);
        // The unit without the binary: jq is checked.
        w.executables.clear();
        let c = w.go(Ok(Vec::new()), &no_list(), "");
        assert!(ids(&c).contains(&"jq"));
        // macOS skips jq only when binary, launchd plist, and Watchkeeper.app all exist.
        let mut m = World::new();
        m.install_binary();
        m.existing.push(m.service_file(true));
        m.existing.push(m.service_file(false));
        let c = m.go(Ok(Vec::new()), &no_list(), "");
        assert!(!ids(&c).contains(&"jq"));
        m.existing.retain(|p| !p.ends_with("Watchkeeper.app"));
        let c = m.go(Ok(Vec::new()), &no_list(), "");
        assert!(ids(&c).contains(&"jq"));
    }

    #[test]
    fn check_json() {
        let c = Check {
            id: "slack",
            level: Level::Warn,
            title: "t".into(),
            detail: "d".into(),
            fix_command: Some("f".into()),
        };
        let j = c.to_json();
        let keys: Vec<&str> = j.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            ["id", "ok", "level", "title", "detail", "fix_command"]
        );
        assert_eq!(j["ok"], false);
        assert_eq!(j["level"], "warn");
    }

    #[test]
    fn slack_app_mode_check() {
        let mut w = World::new();
        let d = w.root().join("secrets");
        std::fs::create_dir_all(&d).unwrap();
        // Missing all tokens -> error
        let c = w.go(Ok(Vec::new()), &no_list(), "notify=slack\nslack_mode=app\n");
        let x = find(&c, "slack");
        assert_eq!(x.level, Level::Error);
        assert_eq!(x.title, copy::DOCTOR_SLACK_APP_MISSING_TITLE);

        // Only 2 of 3 tokens -> still error
        for name in [notify::SLACK_BOT_SECRET, notify::SLACK_APP_SECRET] {
            let f = d.join(name);
            std::fs::write(&f, "secret\n").unwrap();
            std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        let c = w.go(Ok(Vec::new()), &no_list(), "notify=slack\nslack_mode=app\n");
        assert_eq!(find(&c, "slack").level, Level::Error);

        // Channel token open mode (0644) -> warn with chmod fix
        let ch = d.join(notify::SLACK_CHANNEL_SECRET);
        std::fs::write(&ch, "C01234567\n").unwrap();
        std::fs::set_permissions(&ch, std::fs::Permissions::from_mode(0o644)).unwrap();
        let c = w.go(Ok(Vec::new()), &no_list(), "notify=slack\nslack_mode=app\n");
        let x = find(&c, "slack");
        assert_eq!(x.level, Level::Warn);
        assert_eq!(x.title, copy::DOCTOR_SLACK_APP_TITLE);
        assert!(x.fix_command.as_deref().unwrap().contains("chmod 600"));

        // All 3 at 0600 -> ok
        std::fs::set_permissions(&ch, std::fs::Permissions::from_mode(0o600)).unwrap();
        let c = w.go(Ok(Vec::new()), &no_list(), "notify=slack\nslack_mode=app\n");
        let x = find(&c, "slack");
        assert_eq!(x.level, Level::Ok);
        assert_eq!(x.title, copy::DOCTOR_SLACK_APP_TITLE);
        assert_eq!(x.detail, copy::DOCTOR_SLACK_IN_FILE);

        // The bash timers (no agent) only have a webhook link: none yet, and
        // no agent runs (no binary here), so Slack gets nothing right now.
        let x = find(&c, "slack_fallback");
        assert_eq!(x.level, Level::Warn);
        assert_eq!(x.title, "No Slack link for the bash timers");
        assert_eq!(
            x.detail,
            "The agent is not running, so Slack gets no pings. Start it, or add a link: run the installer with --notifications, choose 2 or 3, then 5 or 6."
        );
        let at = |id: &str| c.iter().position(|x| x.id == id).unwrap();
        assert_eq!(at("slack_fallback"), at("slack") + 1);
        // The agent installed but down: the same warning.
        w.install_binary();
        let c = w.go(Ok(Vec::new()), &no_list(), "notify=slack\nslack_mode=app\n");
        assert_eq!(find(&c, "agent").level, Level::Info);
        assert_eq!(find(&c, "slack_fallback").level, Level::Warn);
        // With the agent running, a missing link only matters while it is down.
        w.agent = Some("1.2.3".into());
        let c = w.go(Ok(Vec::new()), &no_list(), "notify=slack\nslack_mode=app\n");
        assert_eq!(find(&c, "agent").level, Level::Ok);
        let x = find(&c, "slack_fallback");
        assert_eq!(x.level, Level::Info);
        assert_eq!(
            x.detail,
            "While the agent is down, Slack gets no pings. To add one, run the installer with --notifications, choose 2 or 3, then 5 or 6."
        );
        let f = d.join("slack-webhook");
        std::fs::write(&f, "https://hooks.slack.com/services/T0/B0/x\n").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).unwrap();
        let c = w.go(Ok(Vec::new()), &no_list(), "notify=slack\nslack_mode=app\n");
        let x = find(&c, "slack_fallback");
        assert_eq!(x.level, Level::Ok);
        assert_eq!(x.title, "Slack link for the bash timers");
        assert_eq!(x.detail, copy::DOCTOR_SLACK_IN_FILE);
        std::fs::remove_file(&f).unwrap();

        // Webhook mode remains separate and still reports missing webhook
        let c = w.go(
            Ok(Vec::new()),
            &no_list(),
            "notify=slack\nslack_mode=webhook\n",
        );
        assert_eq!(find(&c, "slack").title, copy::DOCTOR_SLACK_MISSING_TITLE);
        assert!(!c.iter().any(|x| x.id == "slack_fallback"));
    }
}
