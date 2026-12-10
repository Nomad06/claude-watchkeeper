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

// `watchkeeper doctor` checks (spec §7, "The checks").
pub const DOCTOR_CLAUDE_OK_TITLE: &str = "Claude Code lists sessions";
pub const DOCTOR_CLAUDE_OK_DETAIL: &str = "claude agents";
pub const DOCTOR_CLAUDE_CANNOT_LIST_DETAIL: &str = "Update Claude Code, then run the checks again.";
pub const DOCTOR_RUN_INSTALLER: &str = "Run the watchkeeper installer again.";
pub const DOCTOR_JQ_MISSING: &str = "jq is missing";
pub const DOCTOR_PLUGIN_MISSING: &str = "watchkeeper plugin not found";
pub const DOCTOR_PLUGIN_OFF_TITLE: &str = "plugin watchkeeper is off";
pub const DOCTOR_PLUGIN_OFF_DETAIL: &str = "Switch it on again.";
/// The id `install.sh` installs: `<plugin>@<marketplace>`.
pub const PLUGIN_ID: &str = "watchkeeper@claude-watchkeeper";

pub fn doctor_plugin_enable_fix() -> String {
    format!("claude plugin enable {PLUGIN_ID}")
}
pub const DOCTOR_BINARY_HOOKS: &str = "hooks run in the binary";
pub const DOCTOR_BASH_HOOKS: &str = "hooks run in bash";
pub const DOCTOR_MENU_BAR: &str = "menu bar";
pub const DOCTOR_WATCHKEEPER_APP_RUNNING: &str = "Watchkeeper.app is running";
pub const DOCTOR_WATCHKEEPER_APP_NOT_RUNNING: &str =
    "Watchkeeper.app is not running. Open it from Applications.";
pub const DOCTOR_MAC_NOTIFICATIONS: &str = "Mac notifications";
pub const DOCTOR_DESKTOP_NOTIFICATIONS: &str = "Desktop notifications";
pub const DOCTOR_ON: &str = "on";
pub const DOCTOR_OFF: &str = "off";
pub const DOCTOR_NOTIFY_SEND_MISSING: &str = "notify-send is missing";
pub const DOCTOR_SLACK_OK_TITLE: &str = "Slack link";
pub const DOCTOR_SLACK_IN_KEYCHAIN: &str = "in Keychain";
pub const DOCTOR_SLACK_IN_FILE: &str = "in a secret file";
pub const DOCTOR_SLACK_MISSING_TITLE: &str = "Slack link is missing";
pub const DOCTOR_SLACK_MISSING_DETAIL: &str =
    "Run the installer with --notifications to connect it again.";
pub const DOCTOR_SLACK_FILE_OPEN: &str = "the secret file can be read by others";
pub const DOCTOR_JQ_TITLE: &str = "jq";

pub fn doctor_plugin_title(version: &str) -> String {
    format!("plugin watchkeeper {version}")
}

pub fn doctor_plugin_hooks(n: usize) -> String {
    format!("{n} hooks")
}

pub fn doctor_binary_title(version: &str) -> String {
    format!("watchkeeper {version}")
}

pub fn doctor_binary_mismatch(version: &str, plugin_version: &str) -> String {
    format!("watchkeeper {version} doesn't match the plugin {plugin_version}")
}

pub fn doctor_chmod_fix(path: &str) -> String {
    format!("chmod 600 {path}")
}

// The `agent` doctor check (M2).
pub const DOCTOR_AGENT_RUNNING: &str = "running";
pub const DOCTOR_AGENT_DOWN_TITLE: &str = "agent is not running";
pub const DOCTOR_AGENT_DOWN_DETAIL: &str = "Pings use the bash timers until it starts again.";
pub const DOCTOR_AGENT_MISSING_TITLE: &str = "agent not installed";
pub const DOCTOR_AGENT_MISSING_DETAIL: &str =
    "Pings use the bash timers. Run the watchkeeper installer again to add it.";
/// The LaunchAgent label (`IMPLEMENTATION.md` §4 M2).
pub const SERVICE_LABEL: &str = "io.github.nomad06.watchkeeper";
/// The systemd user unit.
pub const SYSTEMD_UNIT: &str = "watchkeeper-agent.service";

pub fn doctor_agent_title(version: &str) -> String {
    format!("agent {version}")
}

/// Text to copy; nothing runs it. `$(id -u)` stays as written.
pub fn doctor_agent_fix(mac: bool) -> String {
    if mac {
        format!("launchctl kickstart gui/$(id -u)/{SERVICE_LABEL}")
    } else {
        format!("systemctl --user start {SYSTEMD_UNIT}")
    }
}

// `config set` refusals and `config list` descriptions for the M2 keys (spec settings.md §2, §3).
pub const QUIET_HOURS_REFUSED: &str = "Use whole hours, like 22-8 or 22:00-08:00";
pub const NOTIFY_ON_REFUSED: &str = "Use question, permission or blocked, separated by commas";
pub const NOTIFY_STEPS_REFUSED: &str = "Use steps like 10:desktop,30:desktop+slack";
pub const QUIET_ALL_DAY_REFUSED: &str = "Use days like sat,sun";
pub const RULE_REFUSED: &str =
    "Use a folder name or pattern, then now or never, then optional channels like desktop,slack";
pub const NOTIFY_ON_DESCRIPTION: &str = "what pings: question, permission, blocked";
pub const NOTIFY_STEPS_UNSET: &str = "built from notify_after and notify_repeat";
pub const NOTIFY_STEPS_SET: &str = "minutes:channels for each ping";
pub const QUIET_ALL_DAY_UNSET: &str = "no quiet days (e.g. sat,sun)";
pub const NOTIFY_SOUND_REFUSED: &str =
    "Use a system sound name (letters, digits, . _ - only) or none";
pub const NOTIFY_SOUND_DESCRIPTION: &str = "Mac banner sound (or none)";
pub const NATIVE_NOTIFICATIONS_DESCRIPTION: &str = "Mac app banners (auto or off)";

pub const SLACK_MODE_DESCRIPTION: &str = "webhook link, or app for threads and Mute";
pub const DIGEST_DESCRIPTION_OFF: &str = "no daily Slack summary (e.g. 18:00)";
pub const DIGEST_REFUSED: &str = "Use HH:MM (24-hour, e.g. 18:00) or off";

pub fn digest_set(hhmm: &str) -> String {
    format!("daily Slack summary at {hhmm}")
}

pub const DOCTOR_SLACK_APP_TITLE: &str = "Slack app";
pub const DOCTOR_SLACK_APP_MISSING_TITLE: &str = "Slack app tokens are missing";
/// App mode: the webhook link the bash timers send through while the agent is down.
pub const DOCTOR_SLACK_FALLBACK_TITLE: &str = "Slack link for the bash timers";
pub const DOCTOR_SLACK_FALLBACK_MISSING_TITLE: &str = "No Slack link for the bash timers";
pub const DOCTOR_SLACK_FALLBACK_MISSING_DETAIL: &str = "While the agent is down, Slack gets no pings. To add one, run the installer with --notifications, choose 2 or 3, then 5 or 6.";
pub const DOCTOR_SLACK_FALLBACK_DOWN_DETAIL: &str = "The agent is not running, so Slack gets no pings. Start it, or add a link: run the installer with --notifications, choose 2 or 3, then 5 or 6.";
pub const SLACK_APP_MUTE_BUTTON: &str = "Mute this session";
pub const SLACK_APP_PERMISSION_CONTEXT: &str =
    "Permission prompts are answered on your computer, never from Slack.";
pub const SLACK_APP_FINISHED_CONTEXT: &str = "Sent because \"finishes\" is turned on";
pub const SLACK_APP_MUTED_CONTEXT: &str = "🔕 Muted — no more pings for this session.";

// Slack app messages (spec `notifications.md` §4, design `menubar/n3`).
pub fn slack_finished(duration: &str) -> String {
    format!("finished after {duration}")
}
pub fn slack_permission(wait: &str) -> String {
    format!("wants to run a command, waiting {wait}")
}
pub fn slack_blocked(wait: &str) -> String {
    format!("blocked, waiting {wait}")
}
pub fn slack_needs_you(wait: &str) -> String {
    format!("needs you, waiting {wait}")
}
pub const SLACK_NEXT: &str = "Next: ";
pub fn slack_terminal(label: &str) -> String {
    format!("In {label}")
}
pub fn slack_reminder(wait: &str, last: Option<&str>) -> String {
    match last {
        Some(t) => format!("Still waiting · {wait}. Last reminder at {t}."),
        None => format!("Still waiting · {wait}."),
    }
}
pub fn slack_answered_chip(at: &str, wait: &str) -> String {
    format!("✓ Answered at {at}, after {wait}")
}
pub fn slack_answered_reply(wait: &str) -> String {
    format!("✅ Answered after {wait}. No more pings for this one.")
}
pub fn slack_muted_fallback(folder: &str) -> String {
    format!("✋ *{folder}* — muted")
}
pub fn slack_digest_header(day: &str, n: usize, done: usize, open: usize) -> String {
    let noun = if n == 1 { "session" } else { "sessions" };
    format!("📓 *Logbook · {day}* — {n} {noun}, {done} done, {open} still open")
}
pub const SLACK_DIGEST_STILL_OPEN: &str = " · still open";
pub fn slack_digest_footer(at: &str) -> String {
    format!("Daily summary at {at} · turn it off in Settings › Logbook")
}

pub fn quiet_all_day_set(days: &str) -> String {
    format!("no pings all day on {days}")
}

/// An agent op that couldn't write its file (`mute`, `pause`, `resume`).
pub const OP_CANT_SAVE: &str =
    "Can't save the change. Check that the watchkeeper folder can be written.";

// The test ping (`dispatch.sh test-notify`).
pub const TEST_TITLE: &str = "⚓ Watchkeeper";
pub const TEST_BODY: &str = "Test notification: this is how a waiting session will look.";
/// The test banner through the Mac app.
pub const TEST_BANNER_TITLE: &str = "Watchkeeper";
pub const TEST_BANNER_SUBTITLE: &str = "Notifications are working";

// `watchkeeper agent --demo`: neutral example words (the design's sample
// data stays in the tests, CLAUDE.md rule 2).
pub const DEMO_FOLDERS: [&str; 3] = ["demo", "demo-2", "demo-3"];
pub const DEMO_MISSION: &str = "example mission";
pub const DEMO_NEXT: &str = "example next step";
pub const DEMO_BLOCKER: &str = "Needs something only you can give";
pub const DEMO_QUESTION: &str = "Example question from the last reply?";
pub const DEMO_COMMAND: &str = "echo example";
pub const TEST_SLACK: &str = "⚓ *Watchkeeper* is connected. You will get a message here when a Claude Code session waits for you.";

pub const JUMP_ITS_TERMINAL: &str = "its terminal";
pub const JUMP_USAGE: &str = "usage: watchkeeper jump <sid|folder>";

pub fn jump_switching(label: &str) -> String {
    format!("switching to {label} …")
}

pub fn jump_cant(label: &str) -> String {
    format!("can't switch to {label}")
}

pub fn jump_brought(app: &str) -> String {
    format!("brought {app} to the front")
}

pub fn jump_copied(cmd: &str) -> String {
    format!("copied: {cmd}")
}

pub fn jump_attach_with(cmd: &str) -> String {
    format!("attach with: {cmd}")
}

pub fn jump_gone(label: &str) -> String {
    format!("can't find {label} anymore")
}

pub fn jump_denied(app: &str) -> String {
    format!("macOS didn't let watchkeeper control {app}. Allow it in System Settings › Privacy & Security › Automation.")
}

pub fn jump_detached(cmd: &str) -> String {
    format!("no tmux client is attached · attach with: {cmd}")
}

pub fn jump_failed(label: &str) -> String {
    format!("couldn't switch to {label}")
}

pub fn jump_no_match(arg: &str) -> String {
    format!("No session matches {}.", crate::fmt::clean(arg))
}

/// The Slack preview's words when no session waits (the Mac app's
/// `SettingsWords.preview*`): no sample data.
pub const PREVIEW_FOLDER: &str = "project";
pub const PREVIEW_MISSION: &str = "what the session is for";
pub const PREVIEW_NEXT: &str = "what comes next";
/// The Slack preview in app mode with the agent down and no webhook link for
/// the bash timers: nothing goes to Slack until the agent runs (RF-31).
pub const PREVIEW_SLACK_WAITS: &str = "Slack messages wait for the agent";

/// The desktop channel's name, as the agent's snapshot sends it: "Mac" on a
/// Mac, "Desktop" elsewhere.
pub fn desktop_label(mac: bool) -> &'static str {
    if mac {
        "Mac"
    } else {
        "Desktop"
    }
}

// What holds pings back, in the Mac app's words (m5, Copy.swift).
pub const AGENT_DOWN_TITLE: &str = "The watchkeeper agent is not running";
pub const DAILY_LIMIT_TITLE: &str = "Daily limit reached";
pub const DAILY_LIMIT_DETAIL: &str = "Pings start again tomorrow. Raise the limit in Settings.";

pub fn paused_until(clock: &str) -> String {
    format!("Paused until {clock}")
}

pub fn no_pings_for(duration: &str) -> String {
    format!("No pings for the next {duration}")
}

pub fn quiet_until(clock: &str) -> String {
    format!("Quiet until {clock}")
}

/// Who gets one message when quiet hours end; `None` for nobody.
pub fn quiet_catchup(folders: &[String], clock: &str) -> Option<String> {
    match folders {
        [] => None,
        [one] => Some(format!(
            "{one} will get one message at {clock} if it is still waiting."
        )),
        [rest @ .., last] => Some(format!(
            "{} and {last} will each get one message at {clock} if they are still waiting.",
            rest.join(", ")
        )),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn quiet_catchup_names_who_gets_a_message() {
        let f = |v: &[&str]| {
            let v: Vec<String> = v.iter().map(|s| s.to_string()).collect();
            super::quiet_catchup(&v, "08:00")
        };
        assert_eq!(f(&[]), None);
        assert_eq!(
            f(&["docs"]).unwrap(),
            "docs will get one message at 08:00 if it is still waiting."
        );
        assert_eq!(
            f(&["api", "docs", "infra"]).unwrap(),
            "api, docs and infra will each get one message at 08:00 if they are still waiting."
        );
    }
}
