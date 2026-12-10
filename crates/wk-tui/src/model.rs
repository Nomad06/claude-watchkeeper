//! Display model, JSON parsers (`agent.sock`), and direct-file fallback loader.

use crate::tokens::{self, ColorToken};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;
use wk_core::{
    agents::Agent,
    config::Config,
    events,
    fmt::{age, clean},
    localtime::{self, Tm},
    logbook, paths,
    problems::Problem,
    sessions::{self, State},
    settings, steps, transcript,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateKind {
    NeedsYou,
    Blocked,
    Done,
    Idle,
    Working,
}

impl StateKind {
    pub fn parse(s: &str) -> Self {
        match s {
            "needs-you" | "needs_you" => Self::NeedsYou,
            "blocked" => Self::Blocked,
            "done" => Self::Done,
            "idle" => Self::Idle,
            _ => Self::Working,
        }
    }

    pub fn from_core(s: State) -> Self {
        match s {
            State::NeedsYou => Self::NeedsYou,
            State::Blocked => Self::Blocked,
            State::Done => Self::Done,
            State::Idle => Self::Idle,
            State::Working => Self::Working,
        }
    }

    pub fn glyph(self) -> &'static str {
        match self {
            Self::NeedsYou => tokens::state::NEEDS_YOU_GLYPH,
            Self::Blocked => tokens::state::BLOCKED_GLYPH,
            Self::Done => tokens::state::DONE_GLYPH,
            Self::Idle => tokens::state::IDLE_GLYPH,
            Self::Working => tokens::state::WORKING_GLYPH,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::NeedsYou => tokens::state::NEEDS_YOU_WORD,
            Self::Blocked => tokens::state::BLOCKED_WORD,
            Self::Done => tokens::state::DONE_WORD,
            Self::Idle => tokens::state::IDLE_WORD,
            Self::Working => tokens::state::WORKING_WORD,
        }
    }

    pub fn lower_word(self) -> &'static str {
        match self {
            Self::NeedsYou => "needs you",
            Self::Blocked => "blocked",
            Self::Done => "done",
            Self::Idle => "idle",
            Self::Working => "working",
        }
    }

    pub fn group(self) -> u8 {
        match self {
            Self::NeedsYou | Self::Blocked => 1,
            Self::Done => 2,
            Self::Idle => 3,
            Self::Working => 4,
        }
    }

    pub fn order(self) -> u8 {
        match self {
            Self::NeedsYou => 0,
            Self::Blocked => 1,
            Self::Done => 2,
            Self::Idle => 3,
            Self::Working => 4,
        }
    }

    pub fn color(self) -> ColorToken {
        match self {
            Self::NeedsYou => tokens::color::NEEDS_YOU,
            Self::Blocked => tokens::color::BLOCKED,
            Self::Done => tokens::color::DONE,
            Self::Idle => tokens::color::IDLE,
            Self::Working => tokens::color::WORKING,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PingStepItem {
    pub level: u32,
    pub minutes: u64,
    pub due: i64,
    pub channels: Vec<String>,
    pub sent_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionItem {
    pub tool: String,
    pub input: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionItem {
    pub sid: String,
    pub short: Option<String>,
    pub folder: String,
    pub cwd: String,
    pub group: u8,
    pub state: StateKind,
    pub reason: String,
    pub mission: String,
    pub next: Option<String>,
    pub since: Option<i64>,
    pub stale: bool,
    pub muted: bool,
    pub started_at: Option<i64>,
    pub logbook_due_at: Option<i64>,
    pub terminal_label: Option<String>,
    pub terminal_program: Option<String>,
    /// `capabilities.jump`: the adapter that can focus this session's
    /// terminal right now, or `None` (rule 3: no jump control then).
    pub jump: Option<String>,
    pub attach_cmd: Option<String>,
    pub resume_cmd: String,
    pub permission: Option<PermissionItem>,
    pub last_reply: Option<String>,
    pub last_reply_at: Option<i64>,
    pub question: Option<String>,
    pub ping_steps: Vec<PingStepItem>,
    pub ping_next: Option<(u32, i64)>,
    /// The session file's status-line `mission`, the one the senders put in a
    /// Slack message (RF-33). `mission` above may be a guess.
    pub status_mission: Option<String>,
}

impl SessionItem {
    pub fn short_id4(&self) -> String {
        if let Some(s) = &self.short {
            if !s.is_empty() {
                return s.chars().take(4).collect();
            }
        }
        self.sid.chars().take(4).collect()
    }

    pub fn short_id8(&self) -> String {
        self.sid.chars().take(8).collect()
    }

    pub fn wait_secs(&self, now: i64) -> i64 {
        self.since.map(|s| (now - s).max(0)).unwrap_or(0)
    }

    pub fn age_text(&self, now: i64) -> String {
        self.since
            .map(|s| age((now - s).max(0)))
            .unwrap_or_else(|| "—".to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelItem {
    pub id: String,
    pub label: String,
    pub on: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduledItem {
    pub at: i64,
    pub sid: String,
    pub folder: String,
    pub kind: String,
    pub level: u32,
    pub minutes: u64,
    pub why: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentItem {
    pub at: i64,
    pub sid: Option<String>,
    pub folder: Option<String>,
    pub state: Option<String>,
    pub wait: Option<i64>,
    pub channels: Vec<String>,
    pub answered_at: Option<i64>,
    pub is_test: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatchupItem {
    pub at: i64,
    pub sid: String,
    pub folder: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SignalsItem {
    pub paused_until: Option<i64>,
    pub quiet_until: Option<i64>,
    pub sent_today: u64,
    pub daily_max: u64,
    pub channels: Vec<ChannelItem>,
    pub slack_mode: String,
    pub slack_connected: bool,
    pub slack_channel: Option<String>,
    /// Where the Slack link is kept: `keychain` or `file` (§3); `None` when
    /// not connected or not said.
    pub slack_stored_in: Option<String>,
    /// Read from the files with no agent, in app mode only: whether a webhook
    /// link is kept, the only way the bash timers (`dispatch.sh`) reach Slack.
    /// `None` when not checked.
    pub slack_fallback: Option<bool>,
    pub last_test_at: Option<i64>,
    pub scheduled: Vec<ScheduledItem>,
    pub sent: Vec<SentItem>,
    pub quiet_catchup: Vec<CatchupItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingItem {
    pub key: String,
    pub value: String,
    pub default: String,
    pub group: String,
    pub description: String,
    pub changed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoctorCheckItem {
    pub id: String,
    pub ok: bool,
    pub level: String,
    pub title: String,
    pub detail: String,
    pub fix_command: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataFolderItem {
    pub name: String,
    pub files: u64,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DataStatsItem {
    pub folders: Vec<DataFolderItem>,
    pub total_bytes: u64,
    /// The days the logbook holds (`logbook::days`), counted here: the
    /// agent's `data_stats` counts files.
    pub days_logged: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProblemItem {
    pub id: String,
    pub severity: String,
    pub title: String,
    pub detail: String,
    pub fix_command: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistorySegmentItem {
    pub state: StateKind,
    pub from: i64,
    pub to: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TranscriptTurnItem {
    pub role: String,
    pub text: String,
    pub at: Option<i64>,
    /// The reply's footer line, as written (`transcript_tail` with `detail`).
    pub footer: Option<String>,
    /// The tools the reply called (`transcript_tail` with `detail`).
    pub tools: Vec<ToolCallItem>,
}

/// One tool call of a turn and what its result says (IMPLEMENTATION §3).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ToolCallItem {
    pub name: String,
    pub input: String,
    pub path: Option<String>,
    pub error: bool,
    pub matches: Option<u64>,
    pub files: Option<u64>,
    pub added: Option<u64>,
    pub removed: Option<u64>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogbookSummaryItem {
    pub goal: String,
    pub done: String,
    pub next: String,
    pub blocked: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogbookEntryItem {
    pub sid: String,
    pub folder: String,
    pub cwd: String,
    pub mission: String,
    pub state: StateKind,
    pub reason: String,
    pub next: Option<String>,
    pub started_at: Option<i64>,
    pub ended_at: i64,
    pub resume_cmd: String,
    pub summary: Option<LogbookSummaryItem>,
    pub summary_model: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogbookDayItem {
    pub date: String,
    pub entries: usize,
    pub done: usize,
    pub open: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AppData {
    pub sessions: Vec<SessionItem>,
    pub signals: SignalsItem,
    pub problems: Vec<ProblemItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SummaryCounts {
    pub total: usize,
    pub needs_you: usize,
    pub blocked: usize,
    pub done: usize,
    pub idle: usize,
    pub working: usize,
    pub stale: usize,
}

impl AppData {
    pub fn counts(&self) -> SummaryCounts {
        let mut c = SummaryCounts {
            total: self.sessions.len(),
            ..Default::default()
        };
        for s in &self.sessions {
            match s.state {
                StateKind::NeedsYou => c.needs_you += 1,
                StateKind::Blocked => c.blocked += 1,
                StateKind::Done => c.done += 1,
                StateKind::Idle => c.idle += 1,
                StateKind::Working => c.working += 1,
            }
            if s.stale {
                c.stale += 1;
            }
        }
        c
    }
}

pub fn tm_for(epoch: i64, tz_offset_secs: Option<i32>) -> Tm {
    match tz_offset_secs {
        Some(off) => localtime::utc(epoch.saturating_add(i64::from(off))),
        None => localtime::local(epoch).unwrap_or_else(|| localtime::utc(epoch)),
    }
}

pub fn format_hhmm(epoch: i64, tz_offset_secs: Option<i32>) -> String {
    let tm = tm_for(epoch, tz_offset_secs);
    format!("{:02}:{:02}", tm.hour, tm.minute)
}

pub fn format_hhmmss(epoch: i64, tz_offset_secs: Option<i32>) -> String {
    let tm = tm_for(epoch, tz_offset_secs);
    format!("{:02}:{:02}:{:02}", tm.hour, tm.minute, tm.second)
}

pub fn format_ymd(epoch: i64, tz_offset_secs: Option<i32>) -> String {
    localtime::ymd(&tm_for(epoch, tz_offset_secs))
}

fn parse_ymd(ymd: &str) -> Option<(i32, u32, u32)> {
    let mut parts = ymd.split('-');
    let y: i32 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some((y, m, d))
}

/// Howard Hinnant civil-from-days / days-from-civil (no libc TZ mutation).
fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = i64::from(y) - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = i64::from(m);
    let d = i64::from(d);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn shift_ymd(ymd: &str, delta_days: i64) -> String {
    let Some((y, m, d)) = parse_ymd(ymd) else {
        return ymd.to_string();
    };
    let days = days_from_civil(y, m, d) + delta_days;
    let tm = localtime::utc(days * 86_400);
    localtime::ymd(&tm)
}

pub fn format_day_title(ymd: &str, today: &str) -> String {
    let Some((y, m, d)) = parse_ymd(ymd) else {
        return ymd.to_string();
    };
    let days = days_from_civil(y, m, d);
    let wd_idx = (days + 4).rem_euclid(7) as usize;
    const WDS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let wd = WDS[wd_idx];
    let mon = MONTHS[(m as usize).saturating_sub(1).min(11)];
    if ymd == today {
        format!("{wd} {d} {mon} · today")
    } else {
        format!("{wd} {d} {mon}")
    }
}

pub fn format_short_day(ymd: &str) -> String {
    let Some((y, m, d)) = parse_ymd(ymd) else {
        return ymd.to_string();
    };
    let days = days_from_civil(y, m, d);
    let wd_idx = (days + 4).rem_euclid(7) as usize;
    const WDS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!(
        "{} {} {}",
        WDS[wd_idx],
        d,
        MONTHS[(m as usize).saturating_sub(1).min(11)]
    )
}

pub fn compact_home_path(cwd: &str, home: Option<&str>) -> String {
    if let Some(h) = home.filter(|h| !h.is_empty()) {
        if let Some(rest) = cwd.strip_prefix(h) {
            if rest.is_empty() {
                return "~".to_string();
            }
            if rest.starts_with('/') {
                return format!("~{rest}");
            }
        }
    }
    cwd.to_string()
}

/// A session folder as the screens show it (rule 10): `~/code/docs` under the
/// home folder, otherwise `…/docs`. Never the full path.
pub fn display_dir(cwd: &str, home: Option<&str>) -> String {
    let short = compact_home_path(cwd, home);
    if short.starts_with('~') {
        return short;
    }
    match sessions::folder_name(cwd) {
        Some(f) => format!("…/{f}"),
        None => short,
    }
}

/// The resume command as the screens show it: `cd ~/code/docs && claude -r 7c2e91f0…`.
/// Copying (M7) uses the real command, with the full path.
pub fn display_resume(cwd: &str, sid: &str, home: Option<&str>) -> String {
    let plain = |s: &str| {
        s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-/~…".contains(c))
    };
    let quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    let dir = display_dir(cwd, home);
    let dir = if plain(&dir) {
        dir
    } else if let Some(rest) = dir.strip_prefix("~/") {
        format!("~/{}", quote(rest))
    } else {
        quote(&dir)
    };
    // The first 8 characters of the id, as the templates show it.
    let short: String = sid.chars().take(8).collect();
    let short = if short.len() < sid.len() {
        format!("{short}…")
    } else {
        short
    };
    let sid = if logbook::safe_id(sid) {
        short
    } else {
        quote(&short)
    };
    format!("cd {dir} && claude -r {sid}")
}

/// A channel id in words; `mac` is the platform (the desktop channel's
/// name depends on it, as in the agent's snapshot).
pub fn channel_word(ch: &str, mac: bool) -> &str {
    match ch {
        "desktop" => wk_core::copy::desktop_label(mac),
        "slack" => "Slack",
        "focus" => "Focus",
        other => other,
    }
}

fn clean_opt(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str)
        .map(clean)
        .filter(|s| !s.is_empty())
}

pub fn parse_session(v: &Value) -> Option<SessionItem> {
    let sid = v.get("sid").and_then(Value::as_str)?.to_string();
    let short = v.get("short").and_then(Value::as_str).map(clean);
    let cwd = clean_opt(v.get("cwd")).unwrap_or_default();
    let folder = clean_opt(v.get("folder")).unwrap_or_else(|| {
        sessions::folder_name(&cwd)
            .map(clean)
            .unwrap_or_else(|| "?".to_string())
    });
    let state = StateKind::parse(v.get("state").and_then(Value::as_str).unwrap_or("working"));
    let group = v
        .get("group")
        .and_then(Value::as_u64)
        .map(|g| g as u8)
        .unwrap_or_else(|| state.group());
    let reason = clean_opt(v.get("reason")).unwrap_or_default();
    let mission = clean_opt(v.get("mission")).unwrap_or_else(|| "—".to_string());
    let next = clean_opt(v.get("next"));
    let since = v.get("since").and_then(Value::as_i64);
    let stale = v.get("stale").and_then(Value::as_bool).unwrap_or(false);
    let muted = v.get("muted").and_then(Value::as_bool).unwrap_or(false);
    let started_at = v.get("started_at").and_then(Value::as_i64);
    let logbook_due_at = v.get("logbook_due_at").and_then(Value::as_i64);
    let term = v.get("terminal");
    let terminal_label = term.and_then(|t| clean_opt(t.get("label")));
    let terminal_program = term.and_then(|t| clean_opt(t.get("program")));
    let jump = clean_opt(v.pointer("/capabilities/jump"));
    let attach_cmd = short.as_ref().map(|s| format!("claude attach {s}"));
    let resume_cmd = logbook::resume_cmd(&cwd, &sid);
    let permission = v.get("permission").and_then(|p| {
        Some(PermissionItem {
            tool: clean_opt(p.get("tool"))?,
            input: clean_opt(p.get("input")).unwrap_or_default(),
        })
    });
    let last_reply = clean_opt(v.get("last_reply"));
    let last_reply_at = v.get("last_reply_at").and_then(Value::as_i64);
    let question = clean_opt(v.get("question"));
    let ping_steps = v
        .pointer("/pings/steps")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|step| {
                    let level = step.get("level").and_then(Value::as_u64)? as u32;
                    let minutes = step.get("minutes").and_then(Value::as_u64)?;
                    let due = step.get("due").and_then(Value::as_i64)?;
                    let channels = step
                        .get("channels")
                        .and_then(Value::as_array)
                        .map(|chs| {
                            chs.iter()
                                .filter_map(Value::as_str)
                                .map(str::to_string)
                                .collect()
                        })
                        .unwrap_or_default();
                    let sent_at = step.get("sent_at").and_then(Value::as_i64);
                    Some(PingStepItem {
                        level,
                        minutes,
                        due,
                        channels,
                        sent_at,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let ping_next = v.pointer("/pings/next").and_then(|n| {
        let level = n.get("level").and_then(Value::as_u64)? as u32;
        let due = n.get("due").and_then(Value::as_i64)?;
        Some((level, due))
    });
    Some(SessionItem {
        sid,
        short,
        folder,
        cwd,
        group,
        state,
        reason,
        mission,
        next,
        since,
        stale,
        muted,
        started_at,
        logbook_due_at,
        terminal_label,
        terminal_program,
        jump,
        attach_cmd,
        resume_cmd,
        permission,
        last_reply,
        last_reply_at,
        question,
        ping_steps,
        ping_next,
        status_mission: None,
    })
}

pub fn parse_sessions(v: &Value) -> Vec<SessionItem> {
    v.as_array()
        .map(|arr| arr.iter().filter_map(parse_session).collect())
        .unwrap_or_default()
}

pub fn parse_signals(v: &Value) -> SignalsItem {
    let channels = v
        .get("channels")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|c| {
                    Some(ChannelItem {
                        id: c.get("id").and_then(Value::as_str)?.to_string(),
                        label: clean_opt(c.get("label"))?,
                        on: c.get("on").and_then(Value::as_bool).unwrap_or(false),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let scheduled = v
        .get("scheduled")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|r| {
                    Some(ScheduledItem {
                        at: r.get("at").and_then(Value::as_i64)?,
                        sid: r.get("sid").and_then(Value::as_str)?.to_string(),
                        folder: clean_opt(r.get("folder")).unwrap_or_default(),
                        kind: r
                            .get("kind")
                            .and_then(Value::as_str)
                            .unwrap_or("ping")
                            .to_string(),
                        level: r.get("level").and_then(Value::as_u64).unwrap_or(1) as u32,
                        minutes: r.get("minutes").and_then(Value::as_u64).unwrap_or(10),
                        why: clean_opt(r.get("why")).unwrap_or_default(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let sent = v
        .get("sent")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|r| {
                    let channels = r
                        .get("channels")
                        .and_then(Value::as_array)
                        .map(|chs| {
                            chs.iter()
                                .filter_map(Value::as_str)
                                .map(str::to_string)
                                .collect()
                        })
                        .unwrap_or_default();
                    Some(SentItem {
                        at: r.get("at").and_then(Value::as_i64)?,
                        sid: clean_opt(r.get("sid")),
                        folder: clean_opt(r.get("folder")),
                        state: clean_opt(r.get("state")),
                        wait: r.get("wait").and_then(Value::as_i64),
                        channels,
                        answered_at: r.get("answered_at").and_then(Value::as_i64),
                        is_test: r.get("is_test").and_then(Value::as_bool).unwrap_or(false),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let quiet_catchup = v
        .get("quiet_catchup")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|r| {
                    Some(CatchupItem {
                        at: r.get("at").and_then(Value::as_i64)?,
                        sid: r.get("sid").and_then(Value::as_str)?.to_string(),
                        folder: clean_opt(r.get("folder")).unwrap_or_default(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    SignalsItem {
        paused_until: v.get("paused_until").and_then(Value::as_i64),
        quiet_until: v.get("quiet_until").and_then(Value::as_i64),
        sent_today: v.get("sent_today").and_then(Value::as_u64).unwrap_or(0),
        daily_max: v.get("daily_max").and_then(Value::as_u64).unwrap_or(20),
        channels,
        slack_mode: clean_opt(v.pointer("/slack/mode")).unwrap_or_else(|| "webhook".into()),
        slack_connected: v
            .pointer("/slack/connected")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        slack_channel: clean_opt(v.pointer("/slack/channel_name")),
        slack_stored_in: clean_opt(v.pointer("/slack/stored_in")),
        slack_fallback: None,
        last_test_at: v.get("last_test_at").and_then(Value::as_i64),
        scheduled,
        sent,
        quiet_catchup,
    }
}

pub fn parse_config_list(v: &Value) -> Vec<SettingItem> {
    v.get("settings")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|s| {
                    Some(SettingItem {
                        key: s.get("key").and_then(Value::as_str)?.to_string(),
                        value: clean(s.get("value").and_then(Value::as_str).unwrap_or("")),
                        default: s
                            .get("default")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        group: s
                            .get("group")
                            .and_then(Value::as_str)
                            .unwrap_or("signals")
                            .to_string(),
                        description: clean_opt(s.get("description")).unwrap_or_default(),
                        changed: s.get("changed").and_then(Value::as_bool).unwrap_or(false),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse_doctor(v: &Value) -> (i64, Vec<DoctorCheckItem>) {
    let checked_at = v.get("checked_at").and_then(Value::as_i64).unwrap_or(0);
    let checks = v
        .get("checks")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|c| {
                    Some(DoctorCheckItem {
                        id: c.get("id").and_then(Value::as_str)?.to_string(),
                        ok: c.get("ok").and_then(Value::as_bool).unwrap_or(false),
                        level: c
                            .get("level")
                            .and_then(Value::as_str)
                            .unwrap_or("info")
                            .to_string(),
                        title: clean_opt(c.get("title"))?,
                        detail: clean_opt(c.get("detail")).unwrap_or_default(),
                        fix_command: clean_opt(c.get("fix_command")),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    (checked_at, checks)
}

pub fn parse_data_stats(v: &Value) -> DataStatsItem {
    let folders = v
        .get("folders")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|f| {
                    Some(DataFolderItem {
                        name: f.get("name").and_then(Value::as_str)?.to_string(),
                        files: f.get("files").and_then(Value::as_u64).unwrap_or(0),
                        bytes: f.get("bytes").and_then(Value::as_u64).unwrap_or(0),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    DataStatsItem {
        folders,
        total_bytes: v.get("total_bytes").and_then(Value::as_u64).unwrap_or(0),
        days_logged: 0,
    }
}

pub fn parse_problems(v: &Value) -> Vec<ProblemItem> {
    v.as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|p| {
                    Some(ProblemItem {
                        id: p.get("id").and_then(Value::as_str)?.to_string(),
                        severity: p
                            .get("severity")
                            .and_then(Value::as_str)
                            .unwrap_or("warn")
                            .to_string(),
                        title: clean_opt(p.get("title"))?,
                        detail: clean_opt(p.get("detail")).unwrap_or_default(),
                        fix_command: clean_opt(p.get("fix_command")),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse_snapshot(v: &Value) -> AppData {
    AppData {
        sessions: parse_sessions(&v["sessions"]),
        signals: parse_signals(&v["signals"]),
        problems: parse_problems(&v["problems"]),
    }
}

pub fn parse_history(v: &Value) -> Vec<HistorySegmentItem> {
    v.get("segments")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|seg| {
                    Some(HistorySegmentItem {
                        state: StateKind::parse(seg.get("state").and_then(Value::as_str)?),
                        from: seg.get("from").and_then(Value::as_i64)?,
                        to: seg.get("to").and_then(Value::as_i64),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse_transcript_tail(v: &Value) -> Vec<TranscriptTurnItem> {
    v.get("turns")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|t| {
                    Some(TranscriptTurnItem {
                        role: t.get("role").and_then(Value::as_str)?.to_string(),
                        text: clean(t.get("text").and_then(Value::as_str)?),
                        at: t.get("at").and_then(Value::as_i64),
                        footer: clean_opt(t.get("footer")),
                        tools: t
                            .get("tools")
                            .and_then(Value::as_array)
                            .map(|a| a.iter().filter_map(parse_tool_call).collect())
                            .unwrap_or_default(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_tool_call(c: &Value) -> Option<ToolCallItem> {
    let num = |k: &str| c.get(k).and_then(Value::as_u64);
    Some(ToolCallItem {
        name: clean_opt(c.get("name"))?,
        input: clean_opt(c.get("input")).unwrap_or_default(),
        path: clean_opt(c.get("path")),
        error: c.get("error").and_then(Value::as_bool) == Some(true),
        matches: num("matches"),
        files: num("files"),
        added: num("added"),
        removed: num("removed"),
        note: clean_opt(c.get("note")),
    })
}

fn tool_call_item(c: transcript::ToolCall) -> ToolCallItem {
    ToolCallItem {
        name: clean(&c.name),
        input: clean(&c.input),
        path: c.path.as_deref().map(clean),
        error: c.error,
        matches: c.matches,
        files: c.files,
        added: c.added,
        removed: c.removed,
        note: c.note.as_deref().map(clean),
    }
}

pub fn parse_logbook_entries(v: &Value) -> Vec<LogbookEntryItem> {
    v.as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|e| {
                    let sid = e.get("sid").and_then(Value::as_str)?.to_string();
                    let cwd = clean_opt(e.get("cwd")).unwrap_or_else(|| ".".to_string());
                    let folder = clean_opt(e.get("folder")).unwrap_or_else(|| {
                        sessions::folder_name(&cwd)
                            .map(clean)
                            .unwrap_or_else(|| "?".to_string())
                    });
                    let summary =
                        e.get("summary")
                            .and_then(Value::as_object)
                            .map(|s| LogbookSummaryItem {
                                goal: clean_opt(s.get("goal")).unwrap_or_default(),
                                done: clean_opt(s.get("done")).unwrap_or_default(),
                                next: clean_opt(s.get("next")).unwrap_or_default(),
                                blocked: clean_opt(s.get("blocked")).unwrap_or_default(),
                            });
                    Some(LogbookEntryItem {
                        sid: sid.clone(),
                        folder,
                        resume_cmd: clean_opt(e.get("resume_cmd"))
                            .unwrap_or_else(|| logbook::resume_cmd(&cwd, &sid)),
                        cwd,
                        mission: clean_opt(e.get("mission")).unwrap_or_else(|| "—".to_string()),
                        state: StateKind::parse(
                            e.get("state").and_then(Value::as_str).unwrap_or("done"),
                        ),
                        reason: clean_opt(e.get("reason")).unwrap_or_else(|| "ended".to_string()),
                        next: clean_opt(e.get("next")),
                        started_at: e.get("started_at").and_then(Value::as_i64),
                        ended_at: e.get("ended_at").and_then(Value::as_i64).unwrap_or(0),
                        summary,
                        summary_model: clean_opt(e.get("summary_model")),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse_logbook_range(v: &Value) -> Vec<LogbookDayItem> {
    v.get("days")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|d| {
                    Some(LogbookDayItem {
                        date: d.get("date").and_then(Value::as_str)?.to_string(),
                        entries: d.get("entries").and_then(Value::as_u64)? as usize,
                        done: d.get("done").and_then(Value::as_u64).unwrap_or(0) as usize,
                        open: d.get("open").and_then(Value::as_u64).unwrap_or(0) as usize,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The channel rows the agent's snapshot would send, read from the config;
/// `mac` is the platform (the desktop row's name depends on it).
fn offline_channels(cfg: &Config, mac: bool) -> Vec<ChannelItem> {
    let chs = steps::channels(cfg);
    vec![
        ChannelItem {
            id: "desktop".into(),
            label: wk_core::copy::desktop_label(mac).into(),
            on: chs.contains(&steps::Channel::Desktop),
        },
        ChannelItem {
            id: "slack".into(),
            label: "Slack".into(),
            on: chs.contains(&steps::Channel::Slack),
        },
    ]
}

/// Direct-file loader used both when no agent runs and in offline fixture tests.
pub fn load_from_files_with(
    root: &Path,
    claude_home: Option<&Path>,
    now: i64,
    agents: Result<Vec<Agent>, Problem>,
) -> AppData {
    let env = |k: &str| std::env::var(k).ok();
    let cfg = Config::load(root);
    let inp = sessions::Inputs {
        root,
        claude_home,
        now,
        stale_minutes: sessions::stale_minutes(&env, &cfg),
        read_tail: true,
    };
    let list = sessions::build(&inp, agents);
    let paused_until = std::fs::read_to_string(root.join("state/pause_until"))
        .ok()
        .and_then(|s| s.trim().parse::<i64>().ok())
        .filter(|&until| until > now);
    let channels = offline_channels(&cfg, cfg!(target_os = "macos"));
    let daily_max = cfg
        .get("notify_daily_max")
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|&v| v > 0)
        .unwrap_or(20);

    let items: Vec<SessionItem> = list
        .sessions
        .iter()
        .map(|s| SessionItem {
            sid: s.sid.clone(),
            short: s.short.clone(),
            folder: clean(&s.folder),
            cwd: clean(&s.cwd),
            group: s.state.group(),
            state: StateKind::from_core(s.state),
            reason: s.reason.to_string(),
            mission: clean(&s.mission),
            next: s.next.as_deref().map(clean).filter(|v| !v.is_empty()),
            since: s.since,
            stale: s.stale,
            muted: s.muted,
            started_at: s.started_at,
            logbook_due_at: None,
            terminal_label: s
                .terminal
                .as_ref()
                .and_then(|t| t.label.as_deref().map(clean)),
            terminal_program: s
                .terminal
                .as_ref()
                .and_then(|t| t.program.as_deref().map(clean)),
            // Jumping goes through the agent, which isn't running here.
            jump: None,
            attach_cmd: s.short.as_ref().map(|sh| format!("claude attach {sh}")),
            resume_cmd: logbook::resume_cmd(&s.cwd, &s.sid),
            permission: if s.reason == "permission" {
                s.tail.pending_tool.as_ref().map(|t| PermissionItem {
                    tool: clean(&t.tool),
                    input: clean(&t.input),
                })
            } else {
                None
            },
            last_reply: s.tail.last_reply.as_deref().map(clean),
            last_reply_at: s.tail.last_reply_at,
            question: s.tail.question.as_deref().map(clean),
            ping_steps: Vec::new(),
            ping_next: None,
            status_mission: status_mission(root, &s.sid),
        })
        .collect();

    let problems = list
        .problems
        .iter()
        .map(|p| ProblemItem {
            id: p.id.to_string(),
            severity: p.severity.word().to_string(),
            title: clean(&p.title),
            detail: clean(&p.detail),
            fix_command: p.fix_command.clone(),
        })
        .collect();

    AppData {
        sessions: items,
        signals: SignalsItem {
            paused_until,
            quiet_until: None,
            sent_today: 0,
            daily_max,
            channels,
            slack_mode: cfg.get("slack_mode").unwrap_or("webhook").into(),
            slack_connected: false,
            slack_channel: None,
            ..Default::default()
        },
        problems,
    }
}

pub fn load_settings_from_files(root: &Path) -> Vec<SettingItem> {
    let cfg = Config::load(root);
    settings::ALL
        .iter()
        .map(|s| {
            let value = cfg.get(s.key).unwrap_or(s.default).to_string();
            let description = settings::describe(s, &value);
            SettingItem {
                key: s.key.to_string(),
                changed: value != s.default,
                value,
                default: s.default.to_string(),
                group: s.group.to_string(),
                description,
            }
        })
        .collect()
}

/// What the agent's `data_stats` answers, read here (the same code).
pub fn load_data_stats_from_files(root: &Path) -> DataStatsItem {
    parse_data_stats(&Value::Object(wk_core::usage::data_stats(root)))
}

pub fn load_from_files(root: &Path, now: i64) -> AppData {
    load_from_files_with_check(root, now, real_link_check)
}

/// Whether a webhook link is kept, for RF-31: `None` when not known.
pub type LinkCheck = fn(&Path) -> Option<bool>;

/// `load_from_files` with the webhook link check passed in, so a test can
/// pass one that starts no process (RF-1).
pub fn load_from_files_with_check(root: &Path, now: i64, check: LinkCheck) -> AppData {
    let claude_home = paths::claude_home();
    let mut data = load_from_files_with(
        root,
        claude_home.as_deref(),
        now,
        Err(wk_core::problems::claude_cannot_list()),
    );
    // Direct-file mode does not spawn `claude agents --json`; drop the synthetic fetch placeholder.
    data.problems.retain(|p| p.id != "claude_list");
    fill_slack_fallback(&mut data.signals, || check(root));
    data
}

/// RF-33: the status-line mission in `<root>/sessions/<sid>.json`, the
/// senders' own input; `None` without one, never a guess.
pub fn status_mission(root: &Path, sid: &str) -> Option<String> {
    if !wk_core::hook::safe_sid(sid) {
        return None;
    }
    let bytes = std::fs::read(root.join("sessions").join(format!("{sid}.json"))).ok()?;
    let file: Value = serde_json::from_slice(&bytes).ok()?;
    let mission = match file.get("mission")? {
        Value::Null | Value::Bool(false) => return None,
        Value::String(m) => clean(m),
        other => clean(&other.to_string()),
    };
    (!mission.is_empty()).then_some(mission)
}

/// RF-33: each session's status-line mission, from the files.
pub fn fill_status_missions(root: &Path, sessions: &mut [SessionItem]) {
    for s in sessions {
        s.status_mission = status_mission(root, &s.sid);
    }
}

/// The real link check: the secret file, or the Keychain without reading
/// the secret, its answer kept a minute. Under `cfg(test)` it panics, so no
/// unit test can run `security` (RF-1); integration tests pass their own
/// check through `load_from_files_with_check` and `LiveSource::start_with_check`.
pub fn real_link_check(root: &Path) -> Option<bool> {
    #[cfg(test)]
    {
        let _ = root;
        panic!("tests must pass a link check");
    }
    #[cfg(not(test))]
    cached_check(&FALLBACK_CHECK, root, Instant::now(), || {
        let mac = cfg!(target_os = "macos");
        let keychain = wk_core::notify::use_keychain(mac, &|k| std::env::var(k).ok());
        let run = wk_core::proc::real_runner();
        wk_core::notify::slack_link_known(&run, root, keychain)
    })
}

/// How long a webhook link check holds with no agent: the files are read
/// every 2s, and asking the Keychain may take up to 2s.
const FALLBACK_CHECK_SECS: u64 = 60;

type CheckCache = Mutex<Option<(Instant, PathBuf, Option<bool>)>>;

#[cfg(not(test))]
static FALLBACK_CHECK: CheckCache = Mutex::new(None);

/// RF-31: with no agent, in app mode only, whether a webhook link is kept
/// (the bash timers reach Slack only through it), `None` when not known.
/// `kept` runs only then.
pub fn fill_slack_fallback(sig: &mut SignalsItem, kept: impl FnOnce() -> Option<bool>) {
    if sig.slack_mode == "app" {
        sig.slack_fallback = kept();
    }
}

/// `check`'s answer for `root`, asked again once it is
/// `FALLBACK_CHECK_SECS` old or `root` changes. "Not known" is kept the same
/// way, never turned into "no link" (M3).
fn cached_check(
    cache: &CheckCache,
    root: &Path,
    now: Instant,
    check: impl FnOnce() -> Option<bool>,
) -> Option<bool> {
    let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, r, kept)) = c.as_ref() {
        if r == root && now.saturating_duration_since(*at).as_secs() < FALLBACK_CHECK_SECS {
            return *kept;
        }
    }
    let kept = check();
    *c = Some((now, root.to_path_buf(), kept));
    kept
}

/// How many transcript turns the session screen loads.
pub const DETAIL_TURNS: usize = 20;

/// The Watch detail box shows only the last reply's footer: one turn.
pub const PREVIEW_TURNS: usize = 1;

pub fn load_session_detail_from_files(
    root: &Path,
    sid: &str,
    now: i64,
    tz_offset_secs: Option<i32>,
) -> (Vec<HistorySegmentItem>, Vec<TranscriptTurnItem>) {
    let from_day = format_ymd(now - 2 * 86_400, tz_offset_secs);
    let to_day = format_ymd(now, tz_offset_secs);
    let raw_hist = events::history(root, sid, &from_day, &to_day);
    let mut runs: Vec<(StateKind, i64)> = Vec::new();
    for (st, at) in raw_hist {
        let kind = StateKind::parse(&st);
        if runs.last().is_none_or(|(prev, _)| *prev != kind) {
            runs.push((kind, at));
        }
    }
    let history: Vec<HistorySegmentItem> = runs
        .iter()
        .enumerate()
        .map(|(i, (st, at))| HistorySegmentItem {
            state: *st,
            from: *at,
            to: runs.get(i + 1).map(|(_, t)| *t),
        })
        .collect();

    (history, load_turns_from_files(root, sid, DETAIL_TURNS))
}

/// The last `n` turns of `sid`'s transcript, with tool calls and footers.
pub fn load_turns_from_files(root: &Path, sid: &str, n: usize) -> Vec<TranscriptTurnItem> {
    let recorded = std::fs::read_to_string(root.join("sessions").join(format!("{sid}.json")))
        .ok()
        .and_then(|txt| serde_json::from_str::<Value>(&txt).ok())
        .and_then(|v| {
            v.get("transcript_path")
                .and_then(Value::as_str)
                .map(str::to_string)
        });
    let tpath = match paths::claude_home() {
        Some(ch) => transcript::locate(&ch, sid, recorded.as_deref()),
        None => recorded
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_file()),
    };
    tpath
        .map(|p| {
            transcript::turns_detailed(&p, n)
                .into_iter()
                .map(|t| TranscriptTurnItem {
                    role: t.role.to_string(),
                    text: clean(&t.text),
                    at: t.at,
                    footer: t.footer.as_deref().map(clean),
                    tools: t.tools.into_iter().map(tool_call_item).collect(),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// `logbook_days` and `logbook_after`, else their registry defaults.
pub fn logbook_numbers(cfg: &Config) -> (u64, u64) {
    let num = |key: &str| {
        let default = settings::find(key)
            .and_then(|s| s.default.parse().ok())
            .unwrap_or(0);
        Some(cfg.num(key, default))
            .filter(|&v| v > 0)
            .unwrap_or(default)
    };
    (num("logbook_days"), num("logbook_after"))
}

pub fn load_logbook_from_files(
    root: &Path,
    date: &str,
    now: i64,
    tz_offset_secs: Option<i32>,
) -> (Vec<LogbookEntryItem>, Vec<LogbookDayItem>, String, u64, u64) {
    let (days_kept, after_min) = logbook_numbers(&Config::load(root));
    let raw_entries = Value::Array(logbook::entries(root, date));
    let entries = parse_logbook_entries(&raw_entries);
    let today = format_ymd(now, tz_offset_secs);
    let mut range = Vec::new();
    for off in -13i64..=0 {
        let d = shift_ymd(&today, off);
        let es = logbook::entries(root, &d);
        let done = es.iter().filter(|x| x["state"] == "done").count();
        let open = es.iter().filter(|x| x["reason"] == "idle").count();
        range.push(LogbookDayItem {
            date: d,
            entries: es.len(),
            done,
            open,
        });
    }
    let md_path = logbook::day_path(root, date).display().to_string();
    (entries, range, md_path, days_kept, after_min)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// RF-31 seam (RF-1): the loader asks the link check it is given, in app
    /// mode only. On the file backend a `secrets/slack-webhook` file is a kept
    /// link and none is no link, and no process starts.
    #[test]
    fn the_loader_asks_the_link_check_it_is_given() {
        fn file_backend(root: &Path) -> Option<bool> {
            let no_process = |_: &wk_core::proc::Spec, _| panic!("a process started");
            wk_core::notify::slack_link_known(&no_process, root, false)
        }
        let t = crate::testutil::TempRoot::new();
        t.put("config", "notify=desktop,slack\nslack_mode=app\n");
        let fallback = |check: LinkCheck| {
            load_from_files_with_check(t.path(), 0, check)
                .signals
                .slack_fallback
        };
        assert_eq!(fallback(file_backend), Some(false));
        t.put(
            "secrets/slack-webhook",
            "https://hooks.slack.com/services/T/B/x\n",
        );
        assert_eq!(fallback(file_backend), Some(true));
        t.put("config", "notify=desktop,slack\n");
        assert_eq!(fallback(|_| panic!("asked in webhook mode")), None);
    }

    /// RF-1: under test the real link check panics instead of running
    /// `security`.
    #[test]
    #[should_panic(expected = "tests must pass a link check")]
    fn the_real_link_check_refuses_to_run_under_test() {
        let t = crate::testutil::TempRoot::new();
        t.put("config", "slack_mode=app\n");
        let _ = load_from_files(t.path(), 0);
    }

    /// RF-31: the webhook link is checked in app mode only.
    #[test]
    fn the_webhook_link_is_checked_in_app_mode_only() {
        let mut sig = SignalsItem {
            slack_mode: "webhook".into(),
            ..Default::default()
        };
        fill_slack_fallback(&mut sig, || panic!("checked in webhook mode"));
        assert_eq!(sig.slack_fallback, None);
        sig.slack_mode = "app".into();
        for known in [Some(true), Some(false), None] {
            fill_slack_fallback(&mut sig, || known);
            assert_eq!(sig.slack_fallback, known);
        }
    }

    /// RF-31: a check holds for a minute, for one data folder; "not known"
    /// stays not known (M3).
    #[test]
    fn the_webhook_link_check_is_kept_a_minute() {
        use std::time::Duration;
        let cache = Mutex::new(None);
        let t0 = Instant::now();
        let at = |s| t0 + Duration::from_secs(s);
        let (a, b) = (Path::new("/nonexistent/a"), Path::new("/nonexistent/b"));
        assert_eq!(cached_check(&cache, a, t0, || Some(true)), Some(true));
        let again = || panic!("asked again");
        assert_eq!(cached_check(&cache, a, at(59), again), Some(true));
        assert_eq!(cached_check(&cache, a, at(60), || None), None);
        assert_eq!(cached_check(&cache, a, at(119), again), None);
        assert_eq!(
            cached_check(&cache, a, at(120), || Some(false)),
            Some(false)
        );
        assert_eq!(cached_check(&cache, b, at(121), || Some(true)), Some(true));
    }

    /// Round 3: a sent ping's desktop channel is named for the platform
    /// too: "Mac" on macOS, "Desktop" elsewhere.
    #[test]
    fn channel_words_follow_the_platform() {
        assert_eq!(channel_word("desktop", true), "Mac");
        assert_eq!(channel_word("desktop", false), "Desktop");
        for mac in [true, false] {
            assert_eq!(channel_word("slack", mac), "Slack");
            assert_eq!(channel_word("focus", mac), "Focus");
            assert_eq!(channel_word("other", mac), "other");
        }
    }

    /// m-2: with the agent stopped, the desktop row is named like the
    /// agent names it: "Mac" on macOS, "Desktop" elsewhere.
    #[test]
    fn offline_desktop_row_is_named_for_the_platform() {
        let t = crate::testutil::TempRoot::new();
        let cfg = Config::load(t.path());
        let label = |mac| offline_channels(&cfg, mac)[0].label.clone();
        assert_eq!(label(true), "Mac");
        assert_eq!(label(false), "Desktop");
        assert_eq!(offline_channels(&cfg, false)[1].label, "Slack");
    }

    #[test]
    fn jump_comes_from_the_agents_capabilities() {
        // The shape `Session::to_json` writes (spec §4).
        let row = |jump: Value| {
            serde_json::json!({
                "sid": "7c2e91f0", "short": "7c2e", "cwd": "/home/you/code/docs",
                "state": "needs_you",
                "capabilities": {"jump": jump, "reply": false, "answer": false}
            })
        };
        let word = wk_core::jump::Method::Iterm2.word();
        let s = parse_session(&row(word.into())).unwrap();
        assert_eq!(s.jump.as_deref(), Some(word));
        assert_eq!(parse_session(&row(Value::Null)).unwrap().jump, None);
        let mut bare = row(Value::Null);
        bare.as_object_mut().unwrap().remove("capabilities");
        assert_eq!(parse_session(&bare).unwrap().jump, None);
    }

    #[test]
    fn folders_and_resume_lines_show_no_full_path() {
        let home = Some("/home/you");
        assert_eq!(display_dir("/home/you/code/docs", home), "~/code/docs");
        assert_eq!(display_dir("/srv/build/docs", home), "…/docs");
        assert_eq!(
            display_resume("/home/you/code/docs", "7c2e91f0", home),
            "cd ~/code/docs && claude -r 7c2e91f0"
        );
        assert_eq!(
            display_resume("/home/you/my docs", "7c2e91f0", home),
            "cd ~/'my docs' && claude -r 7c2e91f0"
        );
        // As the templates show it: the first 8 characters of the id.
        assert_eq!(
            display_resume("/home/you/code/api", "6f1c2a9e-3d4b-4c5e", home),
            "cd ~/code/api && claude -r 6f1c2a9e…"
        );
    }

    #[test]
    fn loads_design_fixture_directly_without_agent() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let fx = repo.join("tests/fixtures/design");
        let agents_bytes = std::fs::read(fx.join("agents.json")).unwrap();
        let agents = wk_core::agents::parse(&agents_bytes);
        let data = load_from_files_with(
            &fx.join("wk"),
            Some(&fx.join("home/.claude")),
            1_764_847_920,
            agents,
        );
        assert_eq!(data.sessions.len(), 8);
        assert_eq!(data.sessions[0].folder, "docs");
        assert_eq!(data.sessions[0].state, StateKind::NeedsYou);
        assert!(data.sessions[0].question.is_some());
    }

    /// I12: `slack.stored_in` (§3) is read, not guessed from the OS.
    #[test]
    fn signals_keep_where_the_slack_link_is() {
        let v = serde_json::json!({"slack": {"mode": "webhook", "connected": true,
            "stored_in": "file", "channel_name": null}});
        assert_eq!(parse_signals(&v).slack_stored_in.as_deref(), Some("file"));
        let v = serde_json::json!({"slack": {"connected": false, "stored_in": null}});
        assert_eq!(parse_signals(&v).slack_stored_in, None);
    }

    /// I11: with the agent stopped, the Settings data box reads the same
    /// numbers, in the same order, as the agent's `data_stats` answer.
    #[test]
    fn offline_data_stats_are_the_agents_answer() {
        let t = crate::testutil::TempRoot::new();
        t.put("sessions/a.json", "{}");
        t.put("events/2026-12-04.jsonl", "{}\n");
        t.put("logbook/data/2026-12-04/a.json", "{}");
        t.put("logbook/2026-12-04.md", "# x\n");
        let agent = Value::Object(wk_core::usage::data_stats(t.path()));
        assert_eq!(
            load_data_stats_from_files(t.path()),
            parse_data_stats(&agent)
        );
    }

    #[test]
    fn date_helpers_step_across_months() {
        assert_eq!(shift_ymd("2026-03-01", -1), "2026-02-28");
        assert_eq!(shift_ymd("2024-03-01", -1), "2024-02-29");
        assert_eq!(
            format_day_title("2026-12-04", "2026-12-04"),
            "Fri 4 Dec · today"
        );
        assert_eq!(format_day_title("2026-12-03", "2026-12-04"), "Thu 3 Dec");
        let _ = PathBuf::from(".");
    }
}
