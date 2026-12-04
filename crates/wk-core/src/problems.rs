//! Problems shown above the session list (spec `states-and-data.md` §7).

use crate::copy;
use serde_json::{Map, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warn,
    Info,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Copy,
    Doctor,
    SlackSetup,
}

#[derive(Debug, Clone)]
pub struct Problem {
    pub id: &'static str,
    pub severity: Severity,
    pub title: String,
    pub detail: String,
    pub fix_command: Option<String>,
    pub action: Action,
}

impl Severity {
    pub fn word(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warn => "warn",
            Severity::Info => "info",
        }
    }
}

impl Action {
    pub fn word(self) -> &'static str {
        match self {
            Action::Copy => "copy",
            Action::Doctor => "doctor",
            Action::SlackSetup => "slack_setup",
        }
    }
}

impl Problem {
    /// `{id, severity, title, detail, fix_command?, action}`.
    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("id".into(), self.id.into());
        m.insert("severity".into(), self.severity.word().into());
        m.insert("title".into(), self.title.as_str().into());
        m.insert("detail".into(), self.detail.as_str().into());
        if let Some(f) = &self.fix_command {
            m.insert("fix_command".into(), f.as_str().into());
        }
        m.insert("action".into(), self.action.word().into());
        Value::Object(m)
    }
}

pub fn claude_missing() -> Problem {
    Problem {
        id: "claude_missing",
        severity: Severity::Error,
        title: copy::CLAUDE_MISSING_TITLE.into(),
        detail: copy::CLAUDE_MISSING_DETAIL.into(),
        fix_command: None,
        action: Action::Doctor,
    }
}

pub fn claude_cannot_list() -> Problem {
    Problem {
        id: "claude_cannot_list",
        severity: Severity::Error,
        title: copy::CLAUDE_CANNOT_LIST_TITLE.into(),
        detail: copy::CLAUDE_CANNOT_LIST_DETAIL.into(),
        fix_command: Some(copy::CLAUDE_UPDATE.into()),
        action: Action::Copy,
    }
}

/// `n` sessions that `claude agents` lists but that have no session file.
pub fn before_install(n: usize) -> Problem {
    let title = if n == 1 {
        copy::BEFORE_INSTALL_ONE.to_string()
    } else {
        format!("{n} {}", copy::BEFORE_INSTALL_MANY)
    };
    Problem {
        id: "sessions_before_install",
        severity: Severity::Info,
        title,
        detail: copy::BEFORE_INSTALL_DETAIL.into(),
        fix_command: None,
        action: Action::Doctor,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn problem_json() {
        let p = claude_cannot_list().to_json();
        let keys: Vec<&str> = p.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            ["id", "severity", "title", "detail", "fix_command", "action"]
        );
        assert_eq!(p["id"], "claude_cannot_list");
        assert_eq!(p["severity"], "error");
        assert_eq!(p["title"], "Claude Code can't list sessions");
        assert_eq!(
            p["detail"],
            "Update Claude Code, then open this menu again."
        );
        assert_eq!(p["fix_command"], "claude update");
        assert_eq!(p["action"], "copy");

        let m = claude_missing().to_json();
        assert!(m.get("fix_command").is_none());
        assert_eq!(m["id"], "claude_missing");
        assert_eq!(m["title"], "Claude Code not found");
        assert_eq!(
            m["detail"],
            "Install it, then run the watchkeeper installer again."
        );
        assert_eq!(m["action"], "doctor");

        let one = before_install(1);
        assert_eq!(one.id, "sessions_before_install");
        assert_eq!(one.severity, Severity::Info);
        assert_eq!(one.action, Action::Doctor);
        assert_eq!(one.title, "1 session started before install");
        assert_eq!(
            one.detail,
            "They show up fully after a restart, or resume them with claude -r."
        );
        assert_eq!(before_install(3).title, "3 sessions started before install");
        assert_eq!(before_install(3).to_json()["severity"], "info");
        assert_eq!(Severity::Warn.word(), "warn");
        assert_eq!(Action::SlackSetup.word(), "slack_setup");
    }
}
