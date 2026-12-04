use std::path::PathBuf;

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
