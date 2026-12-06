//! `watchkeeper sessions`, and `load_list`, the one loader the other
//! session commands share.

use crate::render::{self, Cache, Paint, PromptFlavor};
use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};
use wk_core::agents::{self, Agent};
use wk_core::config::Config;
use wk_core::paths;
use wk_core::problems::{Problem, Severity};
use wk_core::sessions::{self, Counts, Inputs, List};

/// What the session commands share: `status` and `next` use `now` and
/// `list`; `doctor` also reads `root`, `cfg` and `agents`.
pub struct Loaded {
    pub now: i64,
    pub root: PathBuf,
    pub cfg: Config,
    pub agents: Result<Vec<Agent>, Problem>,
    pub list: List,
    /// This run wrote `state/status.cache`.
    pub cache_written: bool,
}

/// Where the menu looks for a bare program name after the user's own folders.
const SYSTEM_DIRS: [&str; 4] = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"];

/// Every step the session commands share: the clock, the data folder, the
/// config, `claude agents --json`, and the merged list.
pub fn load_list(read_tail: bool) -> Loaded {
    let env = |k: &str| std::env::var(k).ok();
    let now = wk_core::now();
    let root = paths::root();
    let claude_home = paths::claude_home();
    let cfg = Config::load(&root);
    let stale_minutes = sessions::stale_minutes(&env, &cfg);
    let agents = agents::fetch(&claude_program(), agents::TIMEOUT);
    let inputs = Inputs {
        root: &root,
        claude_home: claude_home.as_deref(),
        now,
        stale_minutes,
        read_tail,
    };
    let mut list = sessions::build(&inputs, agents.clone());
    let host = wk_core::jump::Host::here();
    wk_core::jump::fill(&mut list, &host);
    wk_core::reply::fill(&mut list, &host, cfg.get("reply") == Some("1"));
    let cache = Cache {
        at: now,
        counts: list.counts(),
        error: list.problems.iter().any(|p| p.severity == Severity::Error),
    };
    let cache_written = write_cache(&root, &cache).is_ok();
    Loaded {
        now,
        root,
        cfg,
        agents,
        list,
        cache_written,
    }
}

/// A cache younger than this is printed as it is.
const CACHE_FRESH_SECS: i64 = 10;
/// A refresh lock older than this (by the wall clock) is a crashed refresh.
const LOCK_EXPIRES: std::time::Duration = std::time::Duration::from_secs(30);

fn cache_path(root: &Path) -> PathBuf {
    root.join("state/status.cache")
}

fn lock_path(root: &Path) -> PathBuf {
    root.join("state/status.lock")
}

/// `state/status.cache`: counts only, one line, never session text.
pub fn read_cache(root: &Path) -> Option<Cache> {
    let text = std::fs::read_to_string(cache_path(root)).ok()?;
    let line = text.strip_suffix('\n')?;
    let f: Vec<&str> = line.split(' ').collect();
    if f.len() != 9 || f[0] != "1" {
        return None;
    }
    let n = |i: usize| f[i].parse::<usize>().ok();
    Some(Cache {
        at: f[1].parse().ok()?,
        counts: Counts {
            needs_you: n(2)?,
            blocked: n(3)?,
            done: n(4)?,
            idle: n(5)?,
            working: n(6)?,
            stale: n(7)?,
        },
        error: match f[8] {
            "0" => false,
            "1" => true,
            _ => return None,
        },
    })
}

/// Writes the cache to a temp file and renames it. Does nothing outside an
/// existing data folder.
pub fn write_cache(root: &Path, c: &Cache) -> std::io::Result<()> {
    if !root.is_dir() {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    let n = &c.counts;
    let line = format!(
        "1 {} {} {} {} {} {} {} {}\n",
        c.at,
        n.needs_you,
        n.blocked,
        n.done,
        n.idle,
        n.working,
        n.stale,
        u8::from(c.error)
    );
    std::fs::create_dir_all(root.join("state"))?;
    let tmp = root.join(format!("state/status.cache.{}", std::process::id()));
    let res = std::fs::write(&tmp, line).and_then(|()| std::fs::rename(&tmp, cache_path(root)));
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

fn is_fresh(c: &Cache, now: i64) -> bool {
    now.checked_sub(c.at)
        .is_some_and(|d| (0..CACHE_FRESH_SECS).contains(&d))
}

/// A lock modified `LOCK_EXPIRES` ago is a crashed refresh. A modification
/// time in the future (a clock that jumped back) counts as expired too.
fn mtime_expired(mtime: std::time::SystemTime, now: std::time::SystemTime) -> bool {
    now.duration_since(mtime)
        .map_or(true, |age| age > LOCK_EXPIRES)
}

/// True when the lock is missing or expired by the wall clock (never
/// `WATCHKEEPER_NOW`).
fn lock_is_free(root: &Path) -> bool {
    match std::fs::metadata(lock_path(root)).and_then(|m| m.modified()) {
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        Ok(t) => mtime_expired(t, std::time::SystemTime::now()),
    }
}

/// Takes `state/status.lock` for one refresh. An expired lock is moved
/// aside by an atomic rename to a name of our own, so only one taker wins
/// it, and the moved file is checked to be the expired one before it is
/// deleted. A lock that turns out to be fresh is put back, never removed.
fn take_lock(root: &Path) -> bool {
    let lock = lock_path(root);
    let create = || {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock)
            .is_ok()
    };
    if std::fs::create_dir_all(root.join("state")).is_err() {
        return false;
    }
    if create() {
        return true;
    }
    if !lock_is_free(root) {
        return false;
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let aside = root.join(format!("state/status.lock.{}.{nanos}", std::process::id()));
    if std::fs::rename(&lock, &aside).is_err() {
        return false;
    }
    let was_expired = std::fs::metadata(&aside)
        .and_then(|m| m.modified())
        .is_ok_and(|t| mtime_expired(t, std::time::SystemTime::now()));
    if !was_expired {
        let _ = std::fs::hard_link(&aside, &lock);
    }
    let _ = std::fs::remove_file(&aside);
    was_expired && create()
}

/// Starts `watchkeeper status --refresh-cache` with no stdio, in its own
/// session, and never waits for it.
fn spawn_refresh() {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let mut c = Command::new(exe);
    c.args(["status", "--refresh-cache"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // SAFETY: setsid, getdtablesize and fcntl are async-signal-safe and
    // touch no memory of ours.
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            // The refresh must never hold a caller's pipe open: close every
            // inherited descriptor above 2 on exec (marking, not closing, so
            // the spawn's own error pipe keeps working).
            let max = libc::getdtablesize().clamp(3, 65536);
            for fd in 3..max {
                libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
            }
            Ok(())
        });
    }
    let _ = c.spawn();
}

/// The hidden `status --refresh-cache`: one `claude agents` run for any
/// number of readers that saw a stale cache at the same time.
fn refresh_cache() -> i32 {
    let root = paths::root();
    if !root.is_dir() || !take_lock(&root) {
        return 0;
    }
    let lock = lock_path(&root);
    if read_cache(&root).is_some_and(|c| is_fresh(&c, wk_core::now())) {
        let _ = std::fs::remove_file(&lock);
        return 0;
    }
    end_refresh(&root, load_list(false).cache_written);
    0
}

/// Frees the refresh lock when this refresh wrote the cache, whatever the
/// file holds now: the agent rewrites it after its own polls, and both
/// writers use a temp file and a rename, so the file is always whole. When
/// the write failed the lock stays: its 30 s age is then the shortest time
/// between two refreshes.
fn end_refresh(root: &Path, wrote: bool) {
    if wrote {
        let _ = std::fs::remove_file(lock_path(root));
    }
}

/// `status --tmux` and `status --prompt`: print the cache, refresh behind
/// it. Never runs `claude` here and never fails.
fn print_cached(render: &dyn Fn(&Cache) -> String) -> i32 {
    let root = paths::root();
    let cache = read_cache(&root);
    let now = wk_core::now();
    if root.is_dir() && !cache.is_some_and(|c| is_fresh(&c, now)) && lock_is_free(&root) {
        spawn_refresh();
    }
    if let Some(c) = cache {
        let line = render(&c);
        if !line.is_empty() {
            let _ = writeln!(std::io::stdout(), "{line}");
        }
    }
    0
}

/// `claude` for this process: `WATCHKEEPER_CLAUDE`, else found like the menu finds it.
pub(crate) fn claude_program() -> String {
    let env = |k: &str| std::env::var(k).ok();
    resolve_claude(
        &agents::claude_program(&env),
        env("HOME").as_deref(),
        env("PATH").as_deref(),
        &SYSTEM_DIRS,
    )
}

/// Finds a bare program name the way the menu script does (line 15): in the
/// watchkeeper `bin`, `~/.local/bin`, the Homebrew folders, `/usr/bin` and
/// `/bin`, then in `path`. A name with a `/` is used as it is, and so is a
/// name found nowhere (the spawn then reports "not found").
fn resolve_claude(
    program: &str,
    home: Option<&str>,
    path: Option<&str>,
    system: &[&str],
) -> String {
    if program.contains('/') {
        return program.to_string();
    }
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(h) = home.filter(|h| !h.is_empty()) {
        dirs.push(Path::new(h).join(".claude/watchkeeper/bin"));
        dirs.push(Path::new(h).join(".local/bin"));
    }
    dirs.extend(system.iter().map(PathBuf::from));
    if let Some(p) = path {
        dirs.extend(std::env::split_paths(p).filter(|d| !d.as_os_str().is_empty()));
    }
    dirs.iter()
        .map(|d| d.join(program))
        .find(|c| is_executable(c))
        .map_or_else(|| program.to_string(), |c| c.to_string_lossy().into_owned())
}

fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// `watchkeeper sessions [--json]`: the spec §4 array, with the transcript tail.
pub fn sessions(args: &[String]) -> i32 {
    if !(args.is_empty() || args == ["--json"]) {
        eprintln!("usage: watchkeeper sessions [--json]");
        return 1;
    }
    let loaded = load_list(true);
    let array = Value::Array(loaded.list.sessions.iter().map(|s| s.to_json()).collect());
    let text = serde_json::to_string_pretty(&array).unwrap_or_else(|_| "[]".into());
    let _ = writeln!(std::io::stdout(), "{text}");
    0
}

pub fn paint_now() -> Paint {
    let env = |k: &str| std::env::var(k).ok();
    // SAFETY: isatty only reads the descriptor.
    let tty = unsafe { libc::isatty(1) } == 1;
    render::paint(&env, tty)
}

fn say(lines: &[String]) {
    let mut out = std::io::stdout().lock();
    for l in lines {
        let _ = writeln!(out, "{l}");
    }
}

/// `watchkeeper status [--all | --json | --tmux | --prompt[=zsh|bash|plain]]`.
pub fn status(args: &[String]) -> i32 {
    let (all, json) = match args {
        [] => (false, false),
        [a] if a == "--all" => (true, false),
        [a] if a == "--json" => (false, true),
        [a] if a == "--refresh-cache" => return refresh_cache(),
        [a] if a == "--tmux" => return print_cached(&render::tmux_line),
        [a] if a == "--prompt" || a.starts_with("--prompt=") => {
            let flavor = match a.strip_prefix("--prompt=") {
                None | Some("zsh") => Some(PromptFlavor::Zsh),
                Some("bash") => Some(PromptFlavor::Bash),
                Some("plain") => Some(PromptFlavor::Plain),
                Some(_) => None,
            };
            if let Some(mut f) = flavor {
                if std::env::var("NO_COLOR").is_ok_and(|v| !v.is_empty()) {
                    f = PromptFlavor::Plain;
                }
                return print_cached(&|c| render::prompt_line(c, f));
            }
            return usage_status();
        }
        _ => return usage_status(),
    };
    let loaded = load_list(json);
    if json {
        let v = serde_json::json!({
            "sessions": loaded.list.sessions.iter().map(|s| s.to_json()).collect::<Vec<_>>(),
            "problems": loaded.list.problems.iter().map(|p| p.to_json()).collect::<Vec<_>>(),
        });
        let text = serde_json::to_string_pretty(&v).unwrap_or_else(|_| "{}".into());
        let _ = writeln!(std::io::stdout(), "{text}");
        return 0;
    }
    say(&render::status_lines(
        &loaded.list,
        loaded.now,
        all,
        paint_now(),
    ));
    0
}

fn usage_status() -> i32 {
    eprintln!("usage: watchkeeper status [--all | --json | --tmux | --prompt[=zsh|bash|plain]]");
    1
}

/// `watchkeeper next`: the session that has waited longest, then jumps to it.
pub fn next(args: &[String]) -> i32 {
    if !args.is_empty() {
        eprintln!("usage: watchkeeper next");
        return 1;
    }
    let loaded = load_list(false);
    let p = paint_now();
    let Some(s) = loaded.list.longest_wait() else {
        say(&[render::next_line(None, loaded.now, p)]);
        return 0;
    };
    crate::jump_cmd::go(&loaded, s, p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wk-status-cmd-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn put(dir: &Path, name: &str, mode: u32) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let p = dir.join(name);
        std::fs::write(&p, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
        p
    }

    #[test]
    fn finds_claude_in_the_menu_folders_before_path() {
        let d = tmp("order");
        let home = d.join("home");
        let on_path = d.join("onpath");
        put(&on_path, "claude", 0o755);
        let local = put(&home.join(".local/bin"), "claude", 0o755);
        let got = resolve_claude(
            "claude",
            home.to_str(),
            Some(on_path.to_str().unwrap()),
            &[],
        );
        assert_eq!(got, local.to_string_lossy());
        let wk = put(&home.join(".claude/watchkeeper/bin"), "claude", 0o755);
        let got = resolve_claude("claude", home.to_str(), None, &[]);
        assert_eq!(got, wk.to_string_lossy());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn falls_back_to_the_inherited_path() {
        let d = tmp("path");
        let bin = put(&d.join("bin"), "claude", 0o755);
        let path = format!("{}:/nonexistent", d.join("bin").display());
        let got = resolve_claude("claude", Some("/nonexistent-home"), Some(&path), &[]);
        assert_eq!(got, bin.to_string_lossy());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn skips_files_that_are_not_executable_and_keeps_unfound_names() {
        let d = tmp("mode");
        let home = d.join("home");
        put(&home.join(".local/bin"), "claude", 0o644);
        assert_eq!(
            resolve_claude("claude-nowhere", home.to_str(), None, &[]),
            "claude-nowhere"
        );
        let got = resolve_claude("claude", home.to_str(), Some(""), &[]);
        assert!(!got.starts_with(home.to_str().unwrap()), "{got}");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_path_is_used_as_given() {
        assert_eq!(
            resolve_claude("/nonexistent/claude", Some("/h"), None, &[]),
            "/nonexistent/claude"
        );
        assert_eq!(
            resolve_claude("./claude", Some("/h"), None, &[]),
            "./claude"
        );
    }

    #[test]
    fn one_taker_wins_an_expired_lock() {
        let d = tmp("lock");
        std::fs::create_dir_all(d.join("state")).unwrap();
        let lock = d.join("state/status.lock");
        let f = std::fs::File::create(&lock).unwrap();
        f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(60))
            .unwrap();
        assert!(take_lock(&d));
        assert!(!take_lock(&d), "the second taker saw the fresh lock");
        assert!(lock.exists());
        let n = std::fs::read_dir(d.join("state")).unwrap().count();
        assert_eq!(n, 1, "no moved-aside file is left");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_refresh_frees_its_lock_after_an_agent_write() {
        let d = tmp("end-refresh");
        let cache = |at| Cache {
            at,
            counts: Counts::default(),
            error: false,
        };
        assert!(take_lock(&d));
        write_cache(&d, &cache(100)).unwrap();
        // The agent writes its own cache before the refresh reads back.
        write_cache(&d, &cache(101)).unwrap();
        end_refresh(&d, true);
        assert!(!lock_path(&d).exists(), "no lock is left for 30 s");
        assert_eq!(read_cache(&d).map(|c| c.at), Some(101));
        let names: Vec<_> = std::fs::read_dir(d.join("state"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().into_string().unwrap())
            .collect();
        assert_eq!(names, ["status.cache"], "no temp file left");
        assert!(take_lock(&d));
        end_refresh(&d, false);
        assert!(lock_path(&d).exists(), "a failed write keeps the lock");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_fresh_lock_is_never_taken() {
        let d = tmp("fresh-lock");
        std::fs::create_dir_all(d.join("state")).unwrap();
        std::fs::File::create(d.join("state/status.lock")).unwrap();
        assert!(!take_lock(&d));
        assert!(d.join("state/status.lock").exists());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn freshness_survives_extreme_times() {
        let c = |at| Cache {
            at,
            counts: Counts::default(),
            error: false,
        };
        assert!(!is_fresh(&c(i64::MIN), 1_000));
        assert!(!is_fresh(&c(i64::MAX), i64::MIN));
        assert!(is_fresh(&c(995), 1_000));
        assert!(!is_fresh(&c(990), 1_000));
        assert!(!is_fresh(&c(1_001), 1_000));
    }

    #[test]
    fn lock_expiry_by_age_and_future_mtime() {
        use std::time::{Duration, SystemTime};
        let now = SystemTime::now();
        assert!(!mtime_expired(now - Duration::from_secs(5), now));
        assert!(mtime_expired(now - Duration::from_secs(31), now));
        assert!(mtime_expired(now + Duration::from_secs(3600), now));
    }
}
