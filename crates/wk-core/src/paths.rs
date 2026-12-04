use std::ffi::OsString;
use std::path::{Path, PathBuf};

type Env<'a> = &'a dyn Fn(&str) -> Option<OsString>;

fn process_env(k: &str) -> Option<OsString> {
    std::env::var_os(k)
}

/// Data directory: `$WATCHKEEPER_DIR`, else `$HOME/.claude/watchkeeper`.
pub fn root() -> PathBuf {
    root_from(&process_env)
}

pub fn root_from(env: Env) -> PathBuf {
    let env = |k: &str| env(k).filter(|v| !v.is_empty());
    if let Some(d) = env("WATCHKEEPER_DIR") {
        return PathBuf::from(d);
    }
    match env("HOME") {
        Some(h) => PathBuf::from(h).join(".claude/watchkeeper"),
        None => PathBuf::from(".claude/watchkeeper"),
    }
}

/// `$HOME/.claude`, or `None` when `HOME` is unset or empty.
pub fn claude_home() -> Option<PathBuf> {
    claude_home_from(&process_env)
}

pub fn claude_home_from(env: Env) -> Option<PathBuf> {
    env("HOME")
        .filter(|v| !v.is_empty())
        .map(|h| PathBuf::from(h).join(".claude"))
}

/// Per-session mute marker: `state/muted/<sid>`.
pub fn mute_path(root: &Path, sid: &str) -> PathBuf {
    root.join("state/muted").join(sid)
}

#[cfg(test)]
mod mute_tests {
    use super::*;

    fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<OsString> {
        move |k| {
            pairs
                .iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| OsString::from(v))
        }
    }

    #[test]
    fn root_prefers_dir_then_home() {
        assert_eq!(
            root_from(&env(&[("WATCHKEEPER_DIR", "/x")])),
            PathBuf::from("/x")
        );
        assert_eq!(
            root_from(&env(&[("WATCHKEEPER_DIR", ""), ("HOME", "/h")])),
            PathBuf::from("/h/.claude/watchkeeper")
        );
        assert_eq!(root_from(&env(&[])), PathBuf::from(".claude/watchkeeper"));
    }

    #[test]
    fn claude_home_needs_home() {
        assert_eq!(
            claude_home_from(&env(&[("HOME", "/h")])),
            Some(PathBuf::from("/h/.claude"))
        );
        assert_eq!(claude_home_from(&env(&[])), None);
        assert_eq!(claude_home_from(&env(&[("HOME", "")])), None);
    }

    #[test]
    fn mute_path_layout() {
        assert_eq!(
            mute_path(Path::new("/r"), "s-1"),
            PathBuf::from("/r/state/muted/s-1")
        );
    }
}
