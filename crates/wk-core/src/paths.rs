use std::path::{Path, PathBuf};

/// Data directory: `$WATCHKEEPER_DIR`, else `$HOME/.claude/watchkeeper`.
pub fn root() -> PathBuf {
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty());
    if let Some(d) = env("WATCHKEEPER_DIR") {
        return PathBuf::from(d);
    }
    match env("HOME") {
        Some(h) => PathBuf::from(h).join(".claude/watchkeeper"),
        None => PathBuf::from(".claude/watchkeeper"),
    }
}

/// Per-session mute marker: `state/muted/<sid>`.
pub fn mute_path(root: &Path, sid: &str) -> PathBuf {
    root.join("state/muted").join(sid)
}

#[cfg(test)]
mod mute_tests {
    use super::*;

    #[test]
    fn mute_path_layout() {
        assert_eq!(
            mute_path(Path::new("/r"), "s-1"),
            PathBuf::from("/r/state/muted/s-1")
        );
    }
}
