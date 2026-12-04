//! User-facing words from spec `states-and-data.md` §7, in one place.

pub const CLAUDE_MISSING_TITLE: &str = "Claude Code not found";
pub const CLAUDE_MISSING_DETAIL: &str = "Install it, then run the watchkeeper installer again.";

pub const CLAUDE_CANNOT_LIST_TITLE: &str = "Claude Code can't list sessions";
pub const CLAUDE_CANNOT_LIST_DETAIL: &str = "Update Claude Code, then open this menu again.";
pub const CLAUDE_UPDATE: &str = "claude update";

/// Title for one session; for more it is `{n} ` + `BEFORE_INSTALL_MANY`.
pub const BEFORE_INSTALL_ONE: &str = "1 session started before install";
pub const BEFORE_INSTALL_MANY: &str = "sessions started before install";
pub const BEFORE_INSTALL_DETAIL: &str =
    "They show up fully after a restart, or resume them with claude -r.";

pub const NO_SESSIONS: &str = "No Claude Code sessions running";
pub const NOTHING_NEEDS_YOU: &str = "Nothing needs you right now.";
pub const STATUS_ALL_COMMAND: &str = "watchkeeper status --all";
