//! `watchkeeper sessions`, and `load_list`, the one loader the other
//! session commands share.

use crate::render::{self, Paint};
use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};
use wk_core::agents::{self, Agent};
use wk_core::config::Config;
use wk_core::paths;
use wk_core::problems::Problem;
use wk_core::sessions::{self, Inputs, List};

/// What the session commands share. `root`, `cfg` and `agents` are read by
/// `doctor` (a later task); `status` and `next` use `now` and `list`.
pub struct Loaded {
    pub now: i64,
    #[allow(dead_code)] // doctor
    pub root: PathBuf,
    #[allow(dead_code)] // doctor
    pub cfg: Config,
    #[allow(dead_code)] // doctor
    pub agents: Result<Vec<Agent>, Problem>,
    pub list: List,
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
    let claude = resolve_claude(
        &agents::claude_program(&env),
        env("HOME").as_deref(),
        env("PATH").as_deref(),
        &SYSTEM_DIRS,
    );
    let agents = agents::fetch(&claude, agents::TIMEOUT);
    let inputs = Inputs {
        root: &root,
        claude_home: claude_home.as_deref(),
        now,
        stale_minutes,
        read_tail,
    };
    let list = sessions::build(&inputs, agents.clone());
    Loaded {
        now,
        root,
        cfg,
        agents,
        list,
    }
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

fn paint_now() -> Paint {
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

/// `watchkeeper status [--all | --json]`.
pub fn status(args: &[String]) -> i32 {
    let (all, json) = match args {
        [] => (false, false),
        [a] if a == "--all" => (true, false),
        [a] if a == "--json" => (false, true),
        _ => {
            eprintln!("usage: watchkeeper status [--all | --json]");
            return 1;
        }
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

/// `watchkeeper next`: the session that has waited longest. It never jumps.
pub fn next(args: &[String]) -> i32 {
    if !args.is_empty() {
        eprintln!("usage: watchkeeper next");
        return 1;
    }
    let loaded = load_list(false);
    let line = render::next_line(loaded.list.longest_wait(), loaded.now, paint_now());
    say(&[line]);
    0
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
}
