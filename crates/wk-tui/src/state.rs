//! Interactive UI state machine, modes, command palette, and M7 action dispatch.

use crate::model::{
    format_hhmm, format_hhmmss, format_ymd, shift_ymd, AppData, DataStatsItem, DoctorCheckItem,
    HistorySegmentItem, LogbookDayItem, LogbookEntryItem, SessionItem, SettingItem, StateKind,
    TranscriptTurnItem,
};
use crate::source::{SourceCmd, SourceEvent};
use crate::tokens;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::collections::BTreeMap;
use wk_core::config::Config;
use wk_core::fmt::age;
use wk_core::{settings, steps};

/// Jump to `s`, with its attach command for when no agent answers.
fn jump_cmd(s: &SessionItem) -> SourceCmd {
    SourceCmd::Jump {
        sid: s.sid.clone(),
        attach: s.attach_cmd.clone(),
    }
}

/// How long a toast stays on the key bar (the Mac app's is 2.5 s).
pub const TOAST_SECS: i64 = 3;

/// A setting's default, from the registry.
fn default_str(key: &str) -> &'static str {
    settings::find(key).map_or("", |s| s.default)
}

/// A number setting's default, from the registry.
fn default_num(key: &str) -> u64 {
    default_str(key).parse().unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Watch,
    Logbook,
    Signals,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupBy {
    State,
    Folder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputMode {
    Normal,
    Filter,
    Palette,
    ValueEdit,
    Help,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalsFocus {
    Channels,
    Limits,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteKind {
    SessionJump(String),
    ActionJumpLongest,
    ActionTogglePause,
    ActionTestNotify,
    ActionOpenLogbook,
    ActionOpenSignals,
    CopyResume(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteEntry {
    pub group: &'static str,
    pub label: String,
    pub detail: String,
    pub right: String,
    pub state: Option<StateKind>,
    /// A session waiting on a permission prompt: the mission gets "permission?".
    pub permission: bool,
    /// The age is stale (drawn in the stale colour).
    pub stale: bool,
    pub kind: PaletteKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Quit,
    Copy { label: String, text: String },
    Toast { message: String, is_error: bool },
    Source(SourceCmd),
}

const SLACK_SETUP_CMD: &str =
    "curl -fsSL https://raw.githubusercontent.com/Nomad06/claude-watchkeeper/main/install.sh | bash -s -- --notifications";

#[derive(Debug, Clone)]
pub struct AppState {
    pub data: AppData,
    pub tab: Tab,
    pub open_sid: Option<String>,
    pub selected_watch: usize,
    pub watch_filter: String,
    pub group_by: GroupBy,
    pub detail_scroll: usize,
    pub detail_sid: String,
    pub detail_history: Vec<HistorySegmentItem>,
    pub detail_turns: Vec<TranscriptTurnItem>,
    pub logbook_date: String,
    pub today_date: String,
    pub logbook_entries: Vec<LogbookEntryItem>,
    /// Today's entries, for the palette's "closed today".
    pub today_entries: Vec<LogbookEntryItem>,
    pub logbook_range: Vec<LogbookDayItem>,
    pub logbook_selected: usize,
    pub logbook_filter: String,
    /// What `/` found in the last `logbook_days` days; listed instead of the
    /// shown day's entries while set.
    pub logbook_found: Option<Vec<LogbookEntryItem>>,
    pub logbook_path: String,
    pub logbook_days: u64,
    pub logbook_after: u64,
    pub settings: Vec<SettingItem>,
    pub settings_selected: usize,
    pub config_path: String,
    /// The config file exists, so `o` can open it.
    pub config_exists: bool,
    pub edit_draft: String,
    pub edit_error: Option<String>,
    pub doctor_checked_at: Option<i64>,
    pub doctor_checks: Vec<DoctorCheckItem>,
    pub data_stats: DataStatsItem,
    pub signals_focus: SignalsFocus,
    pub signals_channel_idx: usize,
    pub palette_query: String,
    pub palette_selected: usize,
    pub mode: InputMode,
    pub connected: bool,
    pub now: i64,
    pub tz_offset_secs: Option<i32>,
    pub home_dir: Option<String>,
    pub is_mac: bool,
    pub toast: Option<(String, bool)>,
    /// The screen's width as last drawn (`u16::MAX` until then).
    pub width: u16,
    /// When the toast was set (`now`).
    toast_at: i64,
    pub should_quit: bool,
    /// `stale_minutes` from the config (spec §1), for the Watch summary.
    pub stale_minutes: u64,
    /// The selected session's last reply as its transcript has it (Watch).
    pub preview: Option<Preview>,
    /// What each load was for: the session and its `last_reply_at` then.
    preview_seen: Option<ReplyKey>,
    preview_asked: Option<ReplyKey>,
    detail_asked: Option<ReplyKey>,
    /// The agent's last `open_in_new_tab` check per logbook entry.
    new_tab_ok: BTreeMap<String, bool>,
    /// Which entry was asked, and in which generation of the sessions.
    new_tab_asked: Option<(String, u64)>,
    /// Goes up when the sessions or the shown day change, so the check of
    /// the selected entry is asked again (a session may start or end).
    new_tab_gen: u64,
}

/// A session and the `last_reply_at` its loaded data belongs to.
type ReplyKey = (String, Option<i64>);

/// The last reply of `sid`: when it was written and its footer line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    pub sid: String,
    pub at: Option<i64>,
    pub footer: Option<String>,
}

impl AppState {
    pub fn new(now: i64, tz_offset_secs: Option<i32>) -> Self {
        let today = format_ymd(now, tz_offset_secs);
        Self {
            data: AppData::default(),
            tab: Tab::Watch,
            open_sid: None,
            selected_watch: 0,
            watch_filter: String::new(),
            group_by: GroupBy::State,
            detail_scroll: 0,
            detail_sid: String::new(),
            detail_history: Vec::new(),
            detail_turns: Vec::new(),
            logbook_date: today.clone(),
            today_date: today,
            logbook_entries: Vec::new(),
            today_entries: Vec::new(),
            logbook_range: Vec::new(),
            logbook_selected: 0,
            logbook_filter: String::new(),
            logbook_found: None,
            logbook_path: String::new(),
            logbook_days: default_num("logbook_days"),
            logbook_after: default_num("logbook_after"),
            settings: Vec::new(),
            settings_selected: 0,
            config_path: String::new(),
            config_exists: false,
            edit_draft: String::new(),
            edit_error: None,
            doctor_checked_at: None,
            doctor_checks: Vec::new(),
            data_stats: DataStatsItem::default(),
            signals_focus: SignalsFocus::Channels,
            signals_channel_idx: 0,
            palette_query: String::new(),
            palette_selected: 0,
            mode: InputMode::Normal,
            connected: false,
            now,
            tz_offset_secs,
            home_dir: std::env::var("HOME").ok(),
            is_mac: cfg!(target_os = "macos"),
            toast: None,
            width: u16::MAX,
            toast_at: 0,
            should_quit: false,
            stale_minutes: default_num("stale_minutes"),
            preview: None,
            preview_seen: None,
            preview_asked: None,
            detail_asked: None,
            new_tab_ok: BTreeMap::new(),
            new_tab_asked: None,
            new_tab_gen: 0,
        }
    }

    /// What to load now, called once per tick with the screen width.
    ///
    /// - An open session reloads when its `last_reply_at` changes, so the
    ///   transcript and its footer row follow the snapshot.
    /// - On Watch (full width only: compact layouts show no footer), the
    ///   selected session's last reply is read once the selection has stayed
    ///   the same for one tick, and again when its `last_reply_at` changes.
    pub fn loads(&mut self, width: u16) -> Vec<SourceCmd> {
        if let Some(open) = &self.open_sid {
            let Some(s) = self.data.sessions.iter().find(|s| &s.sid == open) else {
                return Vec::new();
            };
            let want = (s.sid.clone(), s.last_reply_at);
            if self.detail_asked.as_ref() == Some(&want) {
                return Vec::new();
            }
            self.detail_asked = Some(want);
            return vec![SourceCmd::LoadDetail(s.sid.clone())];
        }
        if self.tab == Tab::Logbook {
            return self.new_tab_load();
        }
        if self.tab != Tab::Watch || width < crate::tokens::layout::FULL_TABLE_MIN_COLS {
            return Vec::new();
        }
        let Some(s) = self
            .selected_session()
            .filter(|s| s.last_reply_at.is_some())
        else {
            return Vec::new();
        };
        let want = (s.sid.clone(), s.last_reply_at);
        if self.preview_asked.as_ref() == Some(&want) {
            return Vec::new();
        }
        if self.preview_seen.as_ref() != Some(&want) {
            self.preview_seen = Some(want);
            return Vec::new();
        }
        self.preview_asked = Some(want);
        vec![SourceCmd::LoadPreview(s.sid)]
    }

    /// The selected entry's new-tab check, once per generation, while the
    /// agent is there to answer it.
    fn new_tab_load(&mut self) -> Vec<SourceCmd> {
        if !self.connected {
            return Vec::new();
        }
        let Some(e) = self.selected_logbook_entry() else {
            return Vec::new();
        };
        let want = (e.sid, self.new_tab_gen);
        if self.new_tab_asked.as_ref() == Some(&want) {
            return Vec::new();
        }
        let sid = want.0.clone();
        self.new_tab_asked = Some(want);
        vec![SourceCmd::CheckNewTab(sid)]
    }

    /// The footer of `s`'s last reply, only when the transcript's last reply
    /// is the one the session list shows (same `last_reply_at`).
    pub fn preview_footer(&self, s: &SessionItem) -> Option<String> {
        let p = self.preview.as_ref()?;
        if p.sid != s.sid || p.at.is_none() || p.at != s.last_reply_at {
            return None;
        }
        p.footer.clone()
    }

    /// Shows `message` on the key bar for `TOAST_SECS`.
    pub fn set_toast(&mut self, message: String, is_error: bool) {
        self.toast = Some((message, is_error));
        self.toast_at = self.now;
    }

    /// Clears the toast once it has shown for `TOAST_SECS`.
    pub fn expire_toast(&mut self) {
        if self.toast.is_some() && self.now - self.toast_at >= TOAST_SECS {
            self.toast = None;
        }
    }

    pub fn clock_hhmmss(&self) -> String {
        format_hhmmss(self.now, self.tz_offset_secs)
    }

    pub fn apply_source(&mut self, ev: SourceEvent) {
        match ev {
            SourceEvent::Snapshot(data) => {
                self.data = data;
                self.new_tab_gen += 1;
                self.clamp_selections();
            }
            SourceEvent::Sessions(s) => {
                self.data.sessions = s;
                self.new_tab_gen += 1;
                self.clamp_selections();
            }
            SourceEvent::Signals(sig) => {
                self.data.signals = sig;
            }
            SourceEvent::Problems(probs) => {
                self.data.problems = probs;
            }
            SourceEvent::Connected(ok) => {
                if ok != self.connected {
                    self.new_tab_ok.clear();
                    self.new_tab_gen += 1;
                }
                self.connected = ok;
            }
            SourceEvent::Detail {
                sid,
                history,
                turns,
            } => {
                // While a session is open, a late answer for another one is dropped.
                if self.open_sid.as_ref().is_none_or(|open| *open == sid) {
                    self.detail_sid = sid;
                    self.detail_history = history;
                    self.detail_turns = turns;
                    self.detail_scroll = 0;
                }
            }
            SourceEvent::Preview { sid, at, footer } => {
                if self
                    .preview_asked
                    .as_ref()
                    .is_some_and(|(asked, _)| *asked == sid)
                {
                    self.preview = Some(Preview { sid, at, footer });
                }
            }
            SourceEvent::Logbook {
                date,
                entries,
                range,
                path,
                days_kept,
                after_min,
            } => {
                if date == self.today_date {
                    self.today_entries = entries.clone();
                }
                self.logbook_date = date;
                self.logbook_entries = entries;
                self.logbook_range = range;
                self.logbook_path = path;
                self.logbook_days = days_kept;
                self.logbook_after = after_min;
                self.new_tab_gen += 1;
                self.clamp_selections();
            }
            SourceEvent::Settings(list) => {
                self.settings = list;
                self.clamp_selections();
            }
            SourceEvent::ConfigFile(exists) => self.config_exists = exists,
            SourceEvent::Doctor { checked_at, checks } => {
                self.doctor_checked_at = Some(checked_at);
                self.doctor_checks = checks;
            }
            SourceEvent::DataStats(stats) => {
                self.data_stats = stats;
            }
            SourceEvent::ActionFeedback { message, is_error } => {
                self.set_toast(message, is_error);
                if !is_error {
                    self.edit_error = None;
                }
            }
            // The event loop copies (it owns the clipboard).
            SourceEvent::Copy { .. } => {}
            SourceEvent::TodayEntries { date, entries } => {
                if date == self.today_date {
                    self.today_entries = entries;
                }
            }
            SourceEvent::LogbookFound { q, entries } => {
                // Only the answer to the search that is set.
                if q == self.logbook_filter.trim() && !q.is_empty() {
                    self.logbook_found = Some(entries);
                    self.logbook_selected = 0;
                    self.new_tab_gen += 1;
                }
            }
            SourceEvent::NewTabCheck { sid, ok } => {
                self.new_tab_ok.insert(sid, ok);
            }
            SourceEvent::ConfigError { key, message } => {
                self.edit_error = Some(format!("{key}: {message}"));
                self.set_toast(message, true);
            }
        }
    }

    #[cfg(test)]
    fn apply_settings_for_test(&mut self, key: &str, value: &str) {
        if let Some(it) = self.settings.iter_mut().find(|s| s.key == key) {
            it.value = value.to_string();
        } else {
            self.settings.push(SettingItem {
                key: key.to_string(),
                value: value.to_string(),
                default: String::new(),
                group: "signals".into(),
                description: String::new(),
                changed: false,
            });
        }
    }

    /// The settings as the config file has them, read by wk_core's parsers.
    /// Until the list loads, every value is its default.
    fn config(&self) -> Config {
        let text: String = self
            .settings
            .iter()
            .map(|s| format!("{}={}\n", s.key, s.value))
            .collect();
        Config::parse(&text)
    }

    /// `notify_sound`, else its default.
    pub fn notify_sound(&self) -> String {
        self.config()
            .get("notify_sound")
            .unwrap_or(default_str("notify_sound"))
            .to_string()
    }

    /// `notify_detail=minimal`, as the agent reads it for the Slack body.
    pub fn notify_minimal(&self) -> bool {
        self.config().get("notify_detail") == Some("minimal")
    }

    /// `notify_done=1`, as the scheduler reads it.
    pub fn notify_done(&self) -> bool {
        self.config().get("notify_done") == Some("1")
    }

    /// The quiet hours `(from, to)`, or `None` when there are none.
    pub fn quiet_hours(&self) -> Option<(u32, u32)> {
        self.config()
            .get("quiet_hours")
            .and_then(settings::parse_quiet)
    }

    /// The minutes of the pings a waiting session gets, as the scheduler
    /// plans them (`steps::for_folder` without a folder rule).
    pub fn ping_minutes(&self) -> Vec<u64> {
        steps::for_folder(&self.config(), None)
            .iter()
            .map(|s| s.minutes)
            .collect()
    }

    pub fn filtered_sessions(&self) -> Vec<SessionItem> {
        self.sessions_matching(&self.watch_filter)
    }

    /// The sessions matching `query`, in the Watch order.
    fn sessions_matching(&self, query: &str) -> Vec<SessionItem> {
        let q = query.trim().to_ascii_lowercase();
        let mut items: Vec<SessionItem> = self
            .data
            .sessions
            .iter()
            .filter(|s| {
                if q.is_empty() {
                    return true;
                }
                s.folder.to_ascii_lowercase().contains(&q)
                    || s.mission.to_ascii_lowercase().contains(&q)
                    || s.next
                        .as_deref()
                        .unwrap_or_default()
                        .to_ascii_lowercase()
                        .contains(&q)
                    || s.state.lower_word().contains(&q)
            })
            .cloned()
            .collect();

        match self.group_by {
            GroupBy::State => items.sort_by(|a, b| {
                a.state
                    .group()
                    .cmp(&b.state.group())
                    .then_with(|| a.state.order().cmp(&b.state.order()))
                    .then_with(|| b.wait_secs(self.now).cmp(&a.wait_secs(self.now)))
                    .then_with(|| a.folder.cmp(&b.folder))
                    .then_with(|| a.sid.cmp(&b.sid))
            }),
            GroupBy::Folder => items.sort_by(|a, b| {
                a.folder
                    .cmp(&b.folder)
                    .then_with(|| a.state.group().cmp(&b.state.group()))
                    .then_with(|| b.wait_secs(self.now).cmp(&a.wait_secs(self.now)))
                    .then_with(|| a.sid.cmp(&b.sid))
            }),
        }
        items
    }

    pub fn grouped_watch(&self) -> Vec<(String, Vec<SessionItem>)> {
        self.grouped(self.filtered_sessions())
    }

    fn grouped(&self, items: Vec<SessionItem>) -> Vec<(String, Vec<SessionItem>)> {
        match self.group_by {
            GroupBy::State => {
                let mut g1 = Vec::new();
                let mut g2 = Vec::new();
                let mut g3 = Vec::new();
                let mut g4 = Vec::new();
                for s in items {
                    match s.state {
                        StateKind::NeedsYou | StateKind::Blocked => g1.push(s),
                        StateKind::Done => g2.push(s),
                        StateKind::Idle => g3.push(s),
                        StateKind::Working => g4.push(s),
                    }
                }
                let mut out = Vec::new();
                if !g1.is_empty() {
                    out.push(("needs you".to_string(), g1));
                }
                if !g2.is_empty() {
                    out.push(("done".to_string(), g2));
                }
                if !g3.is_empty() {
                    out.push(("idle".to_string(), g3));
                }
                if !g4.is_empty() {
                    out.push(("working".to_string(), g4));
                }
                out
            }
            GroupBy::Folder => {
                let mut map: BTreeMap<String, Vec<SessionItem>> = BTreeMap::new();
                for s in items {
                    map.entry(s.folder.clone()).or_default().push(s);
                }
                map.into_iter().collect()
            }
        }
    }

    /// Flat list in the exact top-to-bottom visual order so `↑`/`↓` moves continuously.
    pub fn visible_watch_rows(&self) -> Vec<SessionItem> {
        self.grouped_watch()
            .into_iter()
            .flat_map(|(_, rows)| rows)
            .collect()
    }

    pub fn selected_session(&self) -> Option<SessionItem> {
        if let Some(sid) = &self.open_sid {
            if let Some(s) = self.data.sessions.iter().find(|s| &s.sid == sid) {
                return Some(s.clone());
            }
        }
        let rows = self.visible_watch_rows();
        rows.get(self.selected_watch)
            .cloned()
            .or_else(|| rows.into_iter().next())
    }

    pub fn longest_waiting_session(&self) -> Option<SessionItem> {
        self.data
            .sessions
            .iter()
            .filter(|s| matches!(s.state, StateKind::NeedsYou | StateKind::Blocked))
            .max_by_key(|s| (s.wait_secs(self.now), s.state == StateKind::NeedsYou))
            .cloned()
    }

    /// The listed entries: what the search found, else the shown day's.
    pub fn filtered_logbook(&self) -> Vec<LogbookEntryItem> {
        self.logbook_found
            .clone()
            .unwrap_or_else(|| self.logbook_entries.clone())
    }

    /// Back to the shown day's entries.
    fn clear_logbook_search(&mut self) {
        self.logbook_filter.clear();
        self.logbook_found = None;
        self.logbook_selected = 0;
    }

    pub fn selected_logbook_entry(&self) -> Option<LogbookEntryItem> {
        let rows = self.filtered_logbook();
        rows.get(self.logbook_selected)
            .cloned()
            .or_else(|| rows.into_iter().next())
    }

    pub fn selected_setting(&self) -> Option<&SettingItem> {
        self.settings.get(self.settings_selected)
    }

    /// First notification channel that is switched on, when the agent can
    /// send a test through it right now. `None` hides every "test" control.
    pub fn test_notify_channel(&self) -> Option<String> {
        if !self.connected {
            return None;
        }
        self.data
            .signals
            .channels
            .iter()
            .find(|c| c.on)
            .map(|c| c.id.clone())
    }

    /// The selected session has a short id, so "copy attach command" works.
    pub fn can_copy_attach(&self) -> bool {
        self.selected_session()
            .is_some_and(|s| s.attach_cmd.is_some())
    }

    /// Whether `key`, as the current screen's key bar names it, works right
    /// now (rule 3). A key that doesn't is hidden and does nothing.
    pub fn key_works(&self, key: &str) -> bool {
        // While a text field takes the keys, every key a bar or chip names
        // types instead; the bar shows the field's own `↵` and `esc`.
        if self.typing() {
            return false;
        }
        match (self.tab, key) {
            (Tab::Watch, "↵" | "^j" | "ctrl-j") => self.can_jump_selected(),
            (Tab::Watch, "n") => self.can_jump_longest(),
            (Tab::Watch, "a") => self.can_copy_attach(),
            (Tab::Watch, "o" | "y" | "m") => self.selected_session().is_some(),
            // A new tab needs the agent, and its check for this entry
            // (`unsupported` terminal, `running` session); `y` copies.
            (Tab::Logbook, "↵") => {
                self.connected
                    && self
                        .selected_logbook_entry()
                        .is_some_and(|e| self.new_tab_ok.get(&e.sid) == Some(&true))
            }
            (Tab::Logbook, "y") => self.selected_logbook_entry().is_some(),
            // The day's file exists once it has an entry.
            // ... and only while that day is what is listed.
            (Tab::Logbook, "o") => {
                self.logbook_found.is_none()
                    && !self.logbook_entries.is_empty()
                    && !self.logbook_path.is_empty()
            }
            (Tab::Signals, "t") => self.test_notify_channel().is_some(),
            // The checks run in the agent; without it they run in a shell.
            (Tab::Settings, "r") => self.connected,
            (Tab::Settings, "o") => self.config_exists && !self.config_path.is_empty(),
            _ => true,
        }
    }

    /// A text field takes the keys: the filter, the logbook search or a
    /// setting's value.
    pub fn typing(&self) -> bool {
        matches!(self.mode, InputMode::Filter | InputMode::ValueEdit)
    }

    /// The selected (or open) session's terminal can be focused right now.
    pub fn can_jump_selected(&self) -> bool {
        self.selected_session().is_some_and(|s| s.jump.is_some())
    }

    /// A session waits, and the one that has waited longest can be focused.
    pub fn can_jump_longest(&self) -> bool {
        self.longest_waiting_session()
            .is_some_and(|s| s.jump.is_some())
    }

    /// Sessions the palette lists before the "more sessions" row.
    pub const PALETTE_SESSIONS_SHOWN: usize = 4;

    /// Sessions matching the palette query that do not fit in the list.
    pub fn palette_more_sessions(&self) -> usize {
        self.palette_items_full().1
    }

    /// Number shown as "N results": sessions and actions, not closed rows.
    pub fn palette_result_count(&self) -> usize {
        let (items, more) = self.palette_items_full();
        more + items
            .iter()
            .filter(|e| !matches!(e.kind, PaletteKind::CopyResume(_)))
            .count()
    }

    pub fn palette_items(&self) -> Vec<PaletteEntry> {
        self.palette_items_full().0
    }

    fn palette_items_full(&self) -> (Vec<PaletteEntry>, usize) {
        let q = self.palette_query.trim().to_ascii_lowercase();
        let matches = |hay: &str| q.is_empty() || hay.to_ascii_lowercase().contains(&q);
        let mut out = Vec::new();
        let mut more = 0usize;

        // Every session in the Watch order (not the Watch filter's), that
        // the palette can act on: jump, else copy its attach command.
        let sessions = self
            .grouped(self.sessions_matching(""))
            .into_iter()
            .flat_map(|(_, rows)| rows)
            .filter(|s| s.jump.is_some() || s.attach_cmd.is_some());
        for s in sessions {
            let hay = format!("{} {} {}", s.folder, s.mission, s.state.lower_word());
            if matches(&hay) {
                if out.len() >= Self::PALETTE_SESSIONS_SHOWN {
                    more += 1;
                    continue;
                }
                let raw_age = s.age_text(self.now);
                let age_cell = if s.stale {
                    format!("~{raw_age}")
                } else {
                    raw_age
                };
                out.push(PaletteEntry {
                    group: "sessions · jump",
                    label: s.folder.clone(),
                    detail: s.mission.clone(),
                    right: age_cell,
                    state: Some(s.state),
                    permission: s.reason == "permission",
                    stale: s.stale,
                    kind: PaletteKind::SessionJump(s.sid.clone()),
                });
            }
        }

        // The folder goes in the dim detail: "· infra".
        let longest_folder = self
            .longest_waiting_session()
            .map(|s| format!("· {}", s.folder))
            .unwrap_or_default();
        let pause_label = if self.data.signals.paused_until.is_some() {
            "Resume pings".to_string()
        } else {
            "Pause pings for 1 hour".to_string()
        };
        let mut actions = Vec::new();
        if self.can_jump_longest() {
            actions.push((
                "Jump to the session that has waited longest".to_string(),
                longest_folder,
                "n",
                PaletteKind::ActionJumpLongest,
            ));
        }
        actions.push((
            pause_label,
            String::new(),
            "p",
            PaletteKind::ActionTogglePause,
        ));
        if self.test_notify_channel().is_some() {
            actions.push((
                "Send a test notification".to_string(),
                String::new(),
                "t",
                PaletteKind::ActionTestNotify,
            ));
        }
        actions.push((
            "Open today's logbook".to_string(),
            String::new(),
            "2",
            PaletteKind::ActionOpenLogbook,
        ));
        actions.push((
            "Change notification settings…".to_string(),
            String::new(),
            "3",
            PaletteKind::ActionOpenSignals,
        ));
        for (label, detail, shortcut, kind) in actions {
            if matches(&format!("{label} {detail}")) {
                out.push(PaletteEntry {
                    group: "actions",
                    label,
                    detail,
                    right: shortcut.to_string(),
                    state: None,
                    permission: false,
                    stale: false,
                    kind,
                });
            }
        }

        // Today's sessions that ended and don't run again, newest first.
        let mut closed: Vec<&LogbookEntryItem> = self
            .today_entries
            .iter()
            .filter(|e| e.reason != "idle")
            .filter(|e| !self.data.sessions.iter().any(|s| s.sid == e.sid))
            .collect();
        closed.sort_by_key(|e| std::cmp::Reverse(e.ended_at));
        for e in closed {
            let hay = format!("{} {} resume", e.folder, e.mission);
            if matches(&hay) {
                // No start time: only the end, nothing invented.
                let start = e
                    .started_at
                    .map(|at| format!("{} ", format_hhmm(at, self.tz_offset_secs)))
                    .unwrap_or_default();
                let end = format_hhmm(e.ended_at, self.tz_offset_secs);
                out.push(PaletteEntry {
                    group: "closed today · copy resume command",
                    label: e.folder.clone(),
                    detail: e.mission.clone(),
                    right: format!("{start}{} {end}", tokens::glyph::ARROW),
                    state: None,
                    permission: false,
                    stale: false,
                    kind: PaletteKind::CopyResume(e.resume_cmd.clone()),
                });
            }
        }
        (out, more)
    }

    fn clamp_selections(&mut self) {
        let w_len = self.visible_watch_rows().len();
        if w_len == 0 {
            self.selected_watch = 0;
        } else if self.selected_watch >= w_len {
            self.selected_watch = w_len - 1;
        }
        let l_len = self.filtered_logbook().len();
        if l_len == 0 {
            self.logbook_selected = 0;
        } else if self.logbook_selected >= l_len {
            self.logbook_selected = l_len - 1;
        }
        let s_len = self.settings.len();
        if s_len == 0 {
            self.settings_selected = 0;
        } else if self.settings_selected >= s_len {
            self.settings_selected = s_len - 1;
        }
        let p_len = self.palette_items().len();
        if p_len == 0 {
            self.palette_selected = 0;
        } else if self.palette_selected >= p_len {
            self.palette_selected = p_len - 1;
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> Vec<Action> {
        if key.modifiers.contains(KeyModifiers::CONTROL) && matches!(key.code, KeyCode::Char('c')) {
            self.should_quit = true;
            return vec![Action::Quit];
        }
        if self.is_narrow() {
            return self.handle_narrow_key(key);
        }

        match self.mode {
            InputMode::Filter => return self.handle_filter_key(key),
            InputMode::Palette => return self.handle_palette_key(key),
            InputMode::ValueEdit => return self.handle_value_edit_key(key),
            InputMode::Help => return self.handle_help_key(key),
            InputMode::Normal => {}
        }

        match key.code {
            KeyCode::Char('q') => {
                self.should_quit = true;
                return vec![Action::Quit];
            }
            KeyCode::Char(':') => {
                self.palette_query.clear();
                self.palette_selected = 0;
                self.mode = InputMode::Palette;
                // "closed today" is today's, whatever day the Logbook shows.
                return vec![Action::Source(SourceCmd::LoadToday(
                    self.today_date.clone(),
                ))];
            }
            KeyCode::Char('?') => {
                self.mode = InputMode::Help;
                return vec![];
            }
            KeyCode::Char('1') => {
                self.tab = Tab::Watch;
                self.open_sid = None;
                return vec![];
            }
            KeyCode::Char('2') => {
                self.tab = Tab::Logbook;
                self.open_sid = None;
                return vec![Action::Source(SourceCmd::LoadLogbook(
                    self.logbook_date.clone(),
                ))];
            }
            KeyCode::Char('3') => {
                self.tab = Tab::Signals;
                self.open_sid = None;
                return vec![Action::Source(SourceCmd::LoadSettings)];
            }
            KeyCode::Char('4') => {
                self.tab = Tab::Settings;
                self.open_sid = None;
                let mut out = vec![Action::Source(SourceCmd::LoadSettings)];
                if self.key_works("r") {
                    out.push(Action::Source(SourceCmd::RunDoctor));
                }
                return out;
            }
            _ => {}
        }

        match self.tab {
            Tab::Watch => self.handle_watch_key(key),
            Tab::Logbook => self.handle_logbook_key(key),
            Tab::Signals => self.handle_signals_key(key),
            Tab::Settings => self.handle_settings_key(key),
        }
    }

    /// Below 80 columns only the Watch list is drawn (`tui/08`).
    pub fn is_narrow(&self) -> bool {
        self.width < crate::tokens::layout::COMPACT_MIN_COLS
    }

    /// The narrow screen's `↵ jump`: on Watch, no session open, and the
    /// selected session can jump.
    pub fn narrow_can_jump(&self) -> bool {
        self.tab == Tab::Watch && self.open_sid.is_none() && self.can_jump_selected()
    }

    /// The narrow screen's own keys, whatever tab or mode was open before
    /// the resize: ↑↓ move the list, ↵ jumps, q quits; nothing else, so
    /// no key changes a screen that isn't drawn.
    fn handle_narrow_key(&mut self, key: KeyEvent) -> Vec<Action> {
        let len = self.visible_watch_rows().len();
        match key.code {
            KeyCode::Char('q') => {
                self.should_quit = true;
                return vec![Action::Quit];
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.selected_watch = self.selected_watch.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if self.selected_watch + 1 < len {
                    self.selected_watch += 1;
                }
            }
            KeyCode::Enter if self.narrow_can_jump() => return self.jump_selected_action(),
            _ => {}
        }
        vec![]
    }

    fn handle_filter_key(&mut self, key: KeyEvent) -> Vec<Action> {
        if self.tab == Tab::Logbook {
            return self.handle_search_key(key);
        }
        let target = &mut self.watch_filter;
        match key.code {
            KeyCode::Esc => {
                target.clear();
                self.mode = InputMode::Normal;
                self.clamp_selections();
            }
            KeyCode::Enter => {
                self.mode = InputMode::Normal;
                self.clamp_selections();
            }
            KeyCode::Backspace => {
                target.pop();
                self.clamp_selections();
            }
            KeyCode::Char(c)
                if !key.modifiers.contains(KeyModifiers::CONTROL)
                    && !key.modifiers.contains(KeyModifiers::ALT) =>
            {
                target.push(c);
                self.clamp_selections();
            }
            _ => {}
        }
        vec![]
    }

    /// Logbook `/`: type the words, `↵` searches the last `logbook_days`
    /// days, `esc` goes back to the day.
    fn handle_search_key(&mut self, key: KeyEvent) -> Vec<Action> {
        match key.code {
            KeyCode::Esc => {
                self.clear_logbook_search();
                self.mode = InputMode::Normal;
            }
            KeyCode::Enter => {
                self.mode = InputMode::Normal;
                let q = self.logbook_filter.trim().to_string();
                if q.is_empty() {
                    self.clear_logbook_search();
                } else {
                    return vec![Action::Source(SourceCmd::SearchLogbook {
                        q,
                        days: self.logbook_days,
                    })];
                }
            }
            KeyCode::Backspace => {
                self.logbook_filter.pop();
            }
            KeyCode::Char(c)
                if !key.modifiers.contains(KeyModifiers::CONTROL)
                    && !key.modifiers.contains(KeyModifiers::ALT) =>
            {
                self.logbook_filter.push(c);
            }
            _ => {}
        }
        vec![]
    }

    fn handle_help_key(&mut self, key: KeyEvent) -> Vec<Action> {
        if matches!(key.code, KeyCode::Esc | KeyCode::Char('?')) {
            self.mode = InputMode::Normal;
        }
        vec![]
    }

    fn handle_palette_key(&mut self, key: KeyEvent) -> Vec<Action> {
        let items = self.palette_items();
        match key.code {
            KeyCode::Esc => {
                self.mode = InputMode::Normal;
                vec![]
            }
            KeyCode::Up => {
                if self.palette_selected > 0 {
                    self.palette_selected -= 1;
                }
                vec![]
            }
            KeyCode::Down => {
                if !items.is_empty() && self.palette_selected + 1 < items.len() {
                    self.palette_selected += 1;
                }
                vec![]
            }
            KeyCode::Backspace => {
                self.palette_query.pop();
                self.palette_selected = 0;
                vec![]
            }
            KeyCode::Enter => {
                self.mode = InputMode::Normal;
                let Some(entry) = items.get(self.palette_selected).cloned() else {
                    return vec![];
                };
                self.run_palette_entry(entry)
            }
            KeyCode::Char(c)
                if !key.modifiers.contains(KeyModifiers::CONTROL)
                    && !key.modifiers.contains(KeyModifiers::ALT) =>
            {
                self.palette_query.push(c);
                self.palette_selected = 0;
                vec![]
            }
            _ => vec![],
        }
    }

    fn run_palette_entry(&mut self, entry: PaletteEntry) -> Vec<Action> {
        match entry.kind {
            PaletteKind::SessionJump(sid) => {
                let Some(s) = self.data.sessions.iter().find(|s| s.sid == sid) else {
                    return vec![];
                };
                match (&s.jump, &s.attach_cmd) {
                    (Some(_), _) => vec![Action::Source(jump_cmd(s))],
                    // Rule 3: no jump for this terminal, so its attach command.
                    (None, Some(cmd)) => vec![Action::Copy {
                        label: "attach command".to_string(),
                        text: cmd.clone(),
                    }],
                    (None, None) => vec![],
                }
            }
            PaletteKind::ActionJumpLongest => self.jump_longest_action(),
            PaletteKind::ActionTogglePause => vec![self.toggle_pause_action()],
            PaletteKind::ActionTestNotify => match self.test_notify_channel() {
                Some(channel) => vec![Action::Source(SourceCmd::TestNotify { channel })],
                None => vec![],
            },
            PaletteKind::ActionOpenLogbook => {
                self.tab = Tab::Logbook;
                self.open_sid = None;
                self.logbook_date = self.today_date.clone();
                self.clear_logbook_search();
                vec![Action::Source(SourceCmd::LoadLogbook(
                    self.today_date.clone(),
                ))]
            }
            PaletteKind::ActionOpenSignals => {
                self.tab = Tab::Signals;
                self.open_sid = None;
                vec![Action::Source(SourceCmd::LoadSettings)]
            }
            PaletteKind::CopyResume(cmd) => vec![Action::Copy {
                label: "resume command".to_string(),
                text: cmd,
            }],
        }
    }

    fn handle_value_edit_key(&mut self, key: KeyEvent) -> Vec<Action> {
        match key.code {
            KeyCode::Esc => {
                self.mode = InputMode::Normal;
                self.edit_error = None;
                vec![]
            }
            KeyCode::Enter => {
                self.mode = InputMode::Normal;
                let Some(setting) = self.settings.get(self.settings_selected) else {
                    return vec![];
                };
                // Unchanged: writing it would pin the default into the file.
                if self.edit_draft == setting.value {
                    return vec![];
                }
                let key_name = setting.key.clone();
                let value = self.edit_draft.clone();
                vec![Action::Source(SourceCmd::ConfigSet {
                    key: key_name,
                    value,
                })]
            }
            KeyCode::Backspace => {
                self.edit_draft.pop();
                vec![]
            }
            KeyCode::Char(c)
                if !key.modifiers.contains(KeyModifiers::CONTROL)
                    && !key.modifiers.contains(KeyModifiers::ALT) =>
            {
                self.edit_draft.push(c);
                vec![]
            }
            _ => vec![],
        }
    }

    fn toggle_pause_action(&self) -> Action {
        Action::Source(SourceCmd::TogglePause {
            pause: self.data.signals.paused_until.is_none(),
        })
    }

    /// `n`: hidden, and doing nothing, unless the session that has waited
    /// longest can be jumped to (rule 3).
    fn jump_longest_action(&mut self) -> Vec<Action> {
        match self.longest_waiting_session() {
            Some(s) if s.jump.is_some() => vec![Action::Source(jump_cmd(&s))],
            _ => vec![],
        }
    }

    /// `↵` / `^j`: jump to the selected session's terminal, when it can.
    fn jump_selected_action(&self) -> Vec<Action> {
        match self.selected_session() {
            Some(s) if s.jump.is_some() => vec![Action::Source(jump_cmd(&s))],
            _ => vec![],
        }
    }

    fn copy_selected_attach(&mut self) -> Vec<Action> {
        let Some(s) = self.selected_session() else {
            return vec![];
        };
        match s.attach_cmd {
            Some(cmd) => vec![Action::Copy {
                label: "attach command".to_string(),
                text: cmd,
            }],
            // No short id: the control is hidden, so the key does nothing.
            None => vec![],
        }
    }

    fn copy_selected_resume(&self) -> Vec<Action> {
        let Some(s) = self.selected_session() else {
            return vec![];
        };
        vec![Action::Copy {
            label: "resume command".to_string(),
            text: s.resume_cmd,
        }]
    }

    fn handle_watch_key(&mut self, key: KeyEvent) -> Vec<Action> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if self.open_sid.is_some() {
            match (key.code, ctrl) {
                (KeyCode::Esc, _) => {
                    self.open_sid = None;
                    self.detail_scroll = 0;
                }
                // The transcript scrolls by turn, up to the first one loaded.
                (KeyCode::Up, _) | (KeyCode::Char('k'), false) => {
                    if self.detail_scroll < self.detail_turns.len() {
                        self.detail_scroll += 1;
                    }
                }
                (KeyCode::Down, _) | (KeyCode::Char('j'), false) => {
                    self.detail_scroll = self.detail_scroll.saturating_sub(1);
                }
                (KeyCode::Char('j'), true) => return self.jump_selected_action(),
                (KeyCode::Char('a'), false) => return self.copy_selected_attach(),
                (KeyCode::Char('y'), false) => return self.copy_selected_resume(),
                (KeyCode::Char('m'), false) => {
                    if let Some(s) = self.selected_session() {
                        return vec![Action::Source(SourceCmd::ToggleMute {
                            sid: s.sid,
                            on: !s.muted,
                        })];
                    }
                }
                (KeyCode::Char('l'), false) => {
                    self.tab = Tab::Logbook;
                    self.open_sid = None;
                    return vec![Action::Source(SourceCmd::LoadLogbook(
                        self.logbook_date.clone(),
                    ))];
                }
                _ => {}
            }
            return vec![];
        }

        let len = self.visible_watch_rows().len();
        match (key.code, ctrl) {
            (KeyCode::Up, _) | (KeyCode::Char('k'), false) => {
                if self.selected_watch > 0 {
                    self.selected_watch -= 1;
                }
            }
            (KeyCode::Down, _) | (KeyCode::Char('j'), false) => {
                if len > 0 && self.selected_watch + 1 < len {
                    self.selected_watch += 1;
                }
            }
            (KeyCode::Enter, _) => return self.jump_selected_action(),
            (KeyCode::Char('o'), false) => {
                if let Some(s) = self.selected_session() {
                    let sid = s.sid.clone();
                    self.open_sid = Some(sid.clone());
                    self.detail_asked = Some((sid.clone(), s.last_reply_at));
                    if self.detail_sid != sid {
                        self.detail_history.clear();
                        self.detail_turns.clear();
                    }
                    self.detail_sid = sid.clone();
                    self.detail_scroll = 0;
                    return vec![Action::Source(SourceCmd::LoadDetail(sid))];
                }
            }
            (KeyCode::Char('n'), false) => return self.jump_longest_action(),
            (KeyCode::Char('g'), false) => {
                self.group_by = match self.group_by {
                    GroupBy::State => GroupBy::Folder,
                    GroupBy::Folder => GroupBy::State,
                };
                self.selected_watch = 0;
            }
            (KeyCode::Char('/'), false) => {
                self.mode = InputMode::Filter;
            }
            (KeyCode::Char('p'), false) => return vec![self.toggle_pause_action()],
            (KeyCode::Char('a'), false) => return self.copy_selected_attach(),
            (KeyCode::Char('y'), false) => return self.copy_selected_resume(),
            (KeyCode::Char('m'), false) => {
                if let Some(s) = self.selected_session() {
                    return vec![Action::Source(SourceCmd::ToggleMute {
                        sid: s.sid,
                        on: !s.muted,
                    })];
                }
            }
            _ => {}
        }
        vec![]
    }

    fn handle_logbook_key(&mut self, key: KeyEvent) -> Vec<Action> {
        let len = self.filtered_logbook().len();
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                if self.logbook_selected > 0 {
                    self.logbook_selected -= 1;
                }
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if len > 0 && self.logbook_selected + 1 < len {
                    self.logbook_selected += 1;
                }
            }
            KeyCode::Left | KeyCode::Char('h') => {
                self.logbook_date = shift_ymd(&self.logbook_date, -1);
                self.clear_logbook_search();
                return vec![Action::Source(SourceCmd::LoadLogbook(
                    self.logbook_date.clone(),
                ))];
            }
            KeyCode::Right | KeyCode::Char('l') => {
                if self.logbook_date < self.today_date {
                    self.logbook_date = shift_ymd(&self.logbook_date, 1);
                    self.clear_logbook_search();
                    return vec![Action::Source(SourceCmd::LoadLogbook(
                        self.logbook_date.clone(),
                    ))];
                }
            }
            // Results listed: `esc` goes back to the day's entries.
            KeyCode::Esc if self.logbook_found.is_some() || !self.logbook_filter.is_empty() => {
                self.clear_logbook_search();
            }
            KeyCode::Enter if self.key_works("↵") => {
                if let Some(e) = self.selected_logbook_entry() {
                    return vec![Action::Source(SourceCmd::ResumeInNewTab {
                        sid: e.sid,
                        resume_cmd: e.resume_cmd,
                    })];
                }
            }
            KeyCode::Char('y') => {
                if let Some(e) = self.selected_logbook_entry() {
                    return vec![Action::Copy {
                        label: "resume command".to_string(),
                        text: e.resume_cmd,
                    }];
                }
            }
            KeyCode::Char('o') => {
                if self.key_works("o") {
                    return vec![Action::Source(SourceCmd::OpenFile(
                        self.logbook_path.clone(),
                    ))];
                }
            }
            KeyCode::Char('/') => {
                self.mode = InputMode::Filter;
            }
            _ => {}
        }
        vec![]
    }

    fn handle_signals_key(&mut self, key: KeyEvent) -> Vec<Action> {
        match key.code {
            KeyCode::Tab => {
                self.signals_focus = match self.signals_focus {
                    SignalsFocus::Channels => SignalsFocus::Limits,
                    SignalsFocus::Limits => SignalsFocus::Channels,
                };
            }
            // The channels in the order the agent sends them.
            KeyCode::Up | KeyCode::Char('k') if self.signals_focus == SignalsFocus::Channels => {
                self.signals_channel_idx = self.signals_channel_idx.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') if self.signals_focus == SignalsFocus::Channels => {
                let last = self.data.signals.channels.len().saturating_sub(1);
                self.signals_channel_idx = (self.signals_channel_idx + 1).min(last);
            }
            KeyCode::Char(' ') => match self.signals_focus {
                SignalsFocus::Channels => {
                    let chans = &self.data.signals.channels;
                    let Some(picked) = chans.get(self.signals_channel_idx) else {
                        return vec![];
                    };
                    let on = |id: &str| {
                        chans
                            .iter()
                            .find(|c| c.id == id)
                            .is_some_and(|c| c.on != (c.id == picked.id))
                    };
                    let (d, s) = (on("desktop"), on("slack"));
                    let val = match (d, s) {
                        (true, true) => "desktop,slack",
                        (true, false) => "desktop",
                        (false, true) => "slack",
                        (false, false) => "none",
                    };
                    return vec![Action::Source(SourceCmd::ConfigSet {
                        key: "notify".to_string(),
                        value: val.to_string(),
                    })];
                }
                SignalsFocus::Limits => {
                    let next = if self.notify_minimal() {
                        "mission"
                    } else {
                        "minimal"
                    };
                    return vec![Action::Source(SourceCmd::ConfigSet {
                        key: "notify_detail".to_string(),
                        value: next.to_string(),
                    })];
                }
            },
            KeyCode::Char('p') => return vec![self.toggle_pause_action()],
            KeyCode::Char('t') => {
                if let Some(channel) = self.test_notify_channel() {
                    return vec![Action::Source(SourceCmd::TestNotify { channel })];
                }
            }
            KeyCode::Char('d') => {
                let next = if self.notify_done() { "0" } else { "1" };
                return vec![Action::Source(SourceCmd::ConfigSet {
                    key: "notify_done".to_string(),
                    value: next.to_string(),
                })];
            }
            KeyCode::Char('s') => {
                return vec![Action::Copy {
                    label: "Slack setup command".to_string(),
                    text: SLACK_SETUP_CMD.to_string(),
                }];
            }
            _ => {}
        }
        vec![]
    }

    fn handle_settings_key(&mut self, key: KeyEvent) -> Vec<Action> {
        let len = self.settings.len();
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                if self.settings_selected > 0 {
                    self.settings_selected -= 1;
                }
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if len > 0 && self.settings_selected + 1 < len {
                    self.settings_selected += 1;
                }
            }
            KeyCode::Enter => {
                if let Some(st) = self.settings.get(self.settings_selected) {
                    self.edit_draft = st.value.clone();
                    self.edit_error = None;
                    self.mode = InputMode::ValueEdit;
                }
            }
            KeyCode::Char('d') => {
                if let Some(st) = self.settings.get(self.settings_selected) {
                    return vec![Action::Source(SourceCmd::ConfigReset {
                        key: st.key.clone(),
                    })];
                }
            }
            KeyCode::Char('o') if self.key_works("o") => {
                return vec![Action::Source(SourceCmd::OpenFile(
                    self.config_path.clone(),
                ))];
            }
            KeyCode::Char('r') if self.key_works("r") => {
                return vec![Action::Source(SourceCmd::RunDoctor)];
            }
            _ => {}
        }
        vec![]
    }

    pub fn format_duration(&self, secs: i64) -> String {
        age(secs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        load_from_files_with, ChannelItem, LogbookEntryItem, PermissionItem, PingStepItem,
        SignalsItem,
    };
    use std::path::Path;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn ctrl(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::CONTROL)
    }

    fn sample_state() -> AppState {
        let mut st = AppState::new(1_764_847_920, Some(0));
        st.connected = true;
        st.config_path = "~/.claude/watchkeeper/config".into();
        st.logbook_path = "/tmp/logbook/2025-12-04.md".into();
        st.settings = vec![
            SettingItem {
                key: "notify_after".into(),
                value: "10".into(),
                default: "10".into(),
                group: "signals".into(),
                description: "minutes".into(),
                changed: false,
            },
            SettingItem {
                key: "notify_done".into(),
                value: "0".into(),
                default: "0".into(),
                group: "signals".into(),
                description: "when done".into(),
                changed: false,
            },
        ];
        st.data = AppData {
            sessions: vec![
                SessionItem {
                    sid: "7c2e91f0".into(),
                    short: Some("7c2e".into()),
                    folder: "docs".into(),
                    cwd: "/Users/you/code/docs".into(),
                    group: 1,
                    state: StateKind::NeedsYou,
                    reason: "question".into(),
                    mission: "update API reference".into(),
                    next: Some("approve the new endpoint table".into()),
                    since: Some(1_764_847_920 - 720),
                    stale: false,
                    muted: false,
                    started_at: Some(1_764_847_920 - 2040),
                    logbook_due_at: None,
                    terminal_label: Some("iTerm2 tab 3".into()),
                    terminal_program: Some("iTerm2".into()),
                    jump: Some("iterm2".into()),
                    attach_cmd: Some("claude attach 7c2e".into()),
                    resume_cmd: "cd '/Users/you/code/docs' && claude -r 7c2e91f0".into(),
                    permission: None,
                    last_reply: Some("Should I deprecate?".into()),
                    last_reply_at: Some(1_764_847_200),
                    question: Some("Should I deprecate?".into()),
                    ping_steps: vec![PingStepItem {
                        level: 1,
                        minutes: 10,
                        due: 1_764_847_800,
                        channels: vec!["desktop".into(), "slack".into()],
                        sent_at: Some(1_764_847_800),
                    }],
                    ping_next: None,
                    status_mission: None,
                },
                SessionItem {
                    sid: "b41a0000".into(),
                    short: Some("b41a".into()),
                    folder: "billing".into(),
                    cwd: "/Users/you/code/billing".into(),
                    group: 1,
                    state: StateKind::Blocked,
                    reason: "permission".into(),
                    mission: "upgrade Stripe SDK".into(),
                    next: Some("Bash(npm run migrate)".into()),
                    since: Some(1_764_847_920 - 1800),
                    stale: true,
                    muted: false,
                    started_at: None,
                    logbook_due_at: None,
                    terminal_label: None,
                    terminal_program: None,
                    jump: Some("tmux".into()),
                    attach_cmd: Some("claude attach b41a".into()),
                    resume_cmd: "cd '/Users/you/code/billing' && claude -r b41a0000".into(),
                    permission: Some(PermissionItem {
                        tool: "Bash".into(),
                        input: "npm run migrate".into(),
                    }),
                    last_reply: None,
                    last_reply_at: None,
                    question: None,
                    ping_steps: vec![],
                    ping_next: None,
                    status_mission: None,
                },
            ],
            signals: SignalsItem {
                paused_until: None,
                quiet_until: None,
                sent_today: 7,
                daily_max: 20,
                channels: vec![
                    ChannelItem {
                        id: "desktop".into(),
                        label: "Mac".into(),
                        on: true,
                    },
                    ChannelItem {
                        id: "slack".into(),
                        label: "Slack".into(),
                        on: true,
                    },
                ],
                slack_connected: true,
                slack_channel: Some("#claude-pings".into()),
                slack_stored_in: Some("keychain".into()),
                ..Default::default()
            },
            problems: vec![],
        };
        st.logbook_entries = vec![LogbookEntryItem {
            sid: "6f1c".into(),
            folder: "api".into(),
            cwd: "/Users/you/code/api".into(),
            mission: "fix test".into(),
            state: StateKind::Done,
            reason: "ended".into(),
            next: None,
            started_at: None,
            ended_at: 1_764_840_000,
            resume_cmd: "cd '/Users/you/code/api' && claude -r 6f1c".into(),
            summary: None,
            summary_model: None,
        }];
        st
    }

    #[test]
    fn toggles_flip_only_after_the_save_comes_back() {
        let mut st = sample_state();
        st.handle_key(key(KeyCode::Char('3')));
        let before = (st.notify_done(), st.notify_minimal());
        st.handle_key(key(KeyCode::Char('d')));
        st.handle_key(key(KeyCode::Tab));
        st.handle_key(key(KeyCode::Char(' ')));
        assert_eq!((st.notify_done(), st.notify_minimal()), before);
        st.apply_settings_for_test("notify_done", "1");
        assert!(st.notify_done());
    }

    fn closed_entry(sid: &str, folder: &str, reason: &str, ended_at: i64) -> LogbookEntryItem {
        LogbookEntryItem {
            sid: sid.into(),
            folder: folder.into(),
            cwd: format!("/Users/you/code/{folder}"),
            mission: format!("{folder} work"),
            state: StateKind::Done,
            reason: reason.into(),
            next: None,
            started_at: Some(ended_at - 3600),
            ended_at,
            resume_cmd: format!("claude -r {sid}"),
            summary: None,
            summary_model: None,
        }
    }

    /// I4: `/` searches the last `logbook_days` days through the source (the
    /// agent's `logbook_search`, else the same wk_core code on the files).
    #[test]
    fn slash_searches_the_last_logbook_days() {
        let mut st = sample_state();
        st.tab = Tab::Logbook;
        st.logbook_path = "/Users/you/.claude/watchkeeper/logbook/day.md".into();
        st.logbook_days = 14;
        st.handle_key(key(KeyCode::Char('/')));
        for c in "bill".chars() {
            assert!(st.handle_key(key(KeyCode::Char(c))).is_empty());
        }
        assert_eq!(
            st.handle_key(key(KeyCode::Enter)),
            vec![Action::Source(SourceCmd::SearchLogbook {
                q: "bill".into(),
                days: 14,
            })]
        );
        let found = vec![closed_entry("b1", "billing", "ended", st.now - 5 * 86_400)];
        st.apply_source(SourceEvent::LogbookFound {
            q: "other".into(),
            entries: vec![],
        });
        assert_eq!(st.filtered_logbook(), st.logbook_entries, "an old answer");
        st.apply_source(SourceEvent::LogbookFound {
            q: "bill".into(),
            entries: found.clone(),
        });
        assert_eq!(st.filtered_logbook(), found);
        assert_eq!(st.selected_logbook_entry().unwrap().sid, "b1");
        assert!(!st.key_works("o"), "the day's file isn't what is listed");

        // esc in the search box goes back to the day.
        st.handle_key(key(KeyCode::Char('/')));
        st.handle_key(key(KeyCode::Esc));
        assert_eq!(st.filtered_logbook(), st.logbook_entries);
        assert!(st.key_works("o"));
        // An empty search asks nothing.
        st.handle_key(key(KeyCode::Char('/')));
        assert!(st.handle_key(key(KeyCode::Enter)).is_empty());
    }

    /// m-3: with results listed (the box closed), `esc` goes back to the
    /// day, on the same day, as the CHANGELOG says.
    #[test]
    fn esc_on_listed_results_goes_back_to_the_day() {
        let mut st = sample_state();
        st.tab = Tab::Logbook;
        st.logbook_path = "/Users/you/.claude/watchkeeper/logbook/day.md".into();
        let day = st.logbook_date.clone();
        st.handle_key(key(KeyCode::Char('/')));
        for c in "bill".chars() {
            st.handle_key(key(KeyCode::Char(c)));
        }
        st.handle_key(key(KeyCode::Enter));
        let found = vec![closed_entry("b1", "billing", "ended", st.now - 5 * 86_400)];
        st.apply_source(SourceEvent::LogbookFound {
            q: "bill".into(),
            entries: found.clone(),
        });
        assert_eq!((st.mode, st.filtered_logbook()), (InputMode::Normal, found));
        assert!(st.handle_key(key(KeyCode::Esc)).is_empty());
        assert_eq!(st.filtered_logbook(), st.logbook_entries);
        assert_eq!((st.logbook_filter.as_str(), &st.logbook_date), ("", &day));
        assert!(st.key_works("o"));
    }

    fn closed_rows(st: &AppState) -> Vec<String> {
        st.palette_items()
            .into_iter()
            .filter(|e| matches!(e.kind, PaletteKind::CopyResume(_)))
            .map(|e| e.label)
            .collect()
    }

    /// I7 (a): "closed today" lists today's sessions that ended and aren't
    /// running again, newest first, whatever day the Logbook shows.
    #[test]
    fn closed_today_lists_todays_ended_sessions_newest_first() {
        let mut st = sample_state();
        let t = st.now;
        st.apply_source(SourceEvent::TodayEntries {
            date: st.today_date.clone(),
            entries: vec![
                closed_entry("a1", "api", "ended", t - 4000),
                closed_entry("w1", "web", "idle", t - 3000),
                // Resumed since: the same session runs again (docs, live).
                closed_entry("7c2e91f0", "docs", "ended", t - 2500),
                closed_entry("d1", "docs-site", "ended", t - 2000),
                closed_entry("b1", "billing", "ended", t - 1000),
            ],
        });
        // The Logbook shows another day.
        st.logbook_date = shift_ymd(&st.today_date, -1);
        st.logbook_entries = vec![closed_entry("y1", "yesterday", "ended", t - 90_000)];
        assert_eq!(closed_rows(&st), ["billing", "docs-site", "api"]);
        // A day other than today doesn't replace them.
        st.apply_source(SourceEvent::TodayEntries {
            date: shift_ymd(&st.today_date, -1),
            entries: Vec::new(),
        });
        assert_eq!(closed_rows(&st).len(), 3);
    }

    /// I7 (a): opening the palette refreshes today's entries; (b) "Open
    /// today's logbook" opens today, not the day the Logbook shows.
    #[test]
    fn the_palette_works_on_today() {
        let mut st = sample_state();
        let today = st.today_date.clone();
        assert_eq!(
            st.handle_key(key(KeyCode::Char(':'))),
            vec![Action::Source(SourceCmd::LoadToday(today.clone()))]
        );
        st.mode = InputMode::Normal;
        st.logbook_date = shift_ymd(&today, -3);
        st.handle_key(key(KeyCode::Char(':')));
        for c in "today's logbook".chars() {
            st.handle_key(key(KeyCode::Char(c)));
        }
        assert_eq!(
            st.handle_key(key(KeyCode::Enter)),
            vec![Action::Source(SourceCmd::LoadLogbook(today.clone()))]
        );
        assert_eq!(
            (st.tab, st.logbook_date.as_str()),
            (Tab::Logbook, today.as_str())
        );
    }

    /// M6: palette sessions are all sessions (not the Watch filter's), and a
    /// session the palette can't act on (no jump, no short id) isn't listed.
    #[test]
    fn palette_sessions_are_the_ones_it_can_act_on() {
        let mut st = sample_state();
        st.watch_filter = "docs".into();
        let sessions = |st: &AppState| -> Vec<String> {
            st.palette_items()
                .into_iter()
                .filter(|e| matches!(e.kind, PaletteKind::SessionJump(_)))
                .map(|e| e.label)
                .collect()
        };
        assert_eq!(sessions(&st), ["docs", "billing"]);
        st.data.sessions[1].jump = None;
        st.data.sessions[1].attach_cmd = None;
        assert_eq!(sessions(&st), ["docs"]);
    }

    /// M9: no invented start time; an entry without one shows its end.
    #[test]
    fn closed_rows_invent_no_start() {
        let mut st = sample_state();
        let mut e = closed_entry("a1", "api", "ended", st.now - 600);
        e.started_at = None;
        st.apply_source(SourceEvent::TodayEntries {
            date: st.today_date.clone(),
            entries: vec![e],
        });
        let row = st
            .palette_items()
            .into_iter()
            .find(|e| matches!(e.kind, PaletteKind::CopyResume(_)))
            .unwrap();
        assert!(!row.right.contains('?'), "{}", row.right);
        assert!(
            row.right.ends_with(&format_hhmm(st.now - 600, Some(0))),
            "{}",
            row.right
        );
    }

    /// I6: below 80 columns only the Watch list is drawn, so only its keys
    /// work (↑↓, ↵ when it jumps, q); nothing changes a screen that isn't
    /// drawn, and `q` always quits, as the bar says.
    #[test]
    fn narrow_screens_take_only_their_own_keys() {
        let mut st = sample_state();
        st.width = 60;
        // Resized below 80 on Signals: space and d would write the config.
        st.tab = Tab::Signals;
        for c in [
            ' ', 'd', 'p', 't', 's', '2', '3', '4', 'o', 'l', ':', '?', '/',
        ] {
            assert!(st.handle_key(key(KeyCode::Char(c))).is_empty(), "{c:?}");
            assert_eq!(
                (st.tab, st.mode),
                (Tab::Signals, InputMode::Normal),
                "{c:?}"
            );
        }
        assert!(st.handle_key(key(KeyCode::Enter)).is_empty());
        // A palette opened before the resize isn't drawn: q quits.
        st.mode = InputMode::Palette;
        assert_eq!(st.handle_key(key(KeyCode::Char('q'))), vec![Action::Quit]);
        // On Watch, ↑↓ move the list and ↵ jumps, as the bar says.
        let mut st = sample_state();
        st.width = 60;
        st.handle_key(key(KeyCode::Down));
        assert_eq!(st.selected_watch, 1);
        assert!(matches!(
            st.handle_key(key(KeyCode::Enter))[..],
            [Action::Source(SourceCmd::Jump { .. })]
        ));
        assert!(st.handle_key(key(KeyCode::Char('o'))).is_empty());
        assert_eq!(st.open_sid, None);
        // From 80 columns up, the keys are back.
        st.width = 80;
        assert!(!st.handle_key(key(KeyCode::Char('3'))).is_empty());
        assert_eq!(st.tab, Tab::Signals);
    }

    /// M1: a toast goes away after a few seconds (as the Mac app's does).
    #[test]
    fn a_toast_expires() {
        let mut st = sample_state();
        st.now = 1_000;
        st.set_toast("Saved notify".into(), false);
        st.now = 1_000 + TOAST_SECS - 1;
        st.expire_toast();
        assert!(st.toast.is_some());
        st.now = 1_000 + TOAST_SECS;
        st.expire_toast();
        assert_eq!(st.toast, None);
        // A newer toast starts its own time.
        st.set_toast("Copied".into(), false);
        st.now += 1;
        st.expire_toast();
        assert!(st.toast.is_some());
    }

    /// I3 (rule 3): `↵ resume in a new tab` shows only when the agent's
    /// `open_in_new_tab` check says it would work for that entry; the
    /// answer is kept per entry and asked again when the sessions change.
    #[test]
    fn new_tab_follows_the_agents_check() {
        let mut st = sample_state();
        st.handle_key(key(KeyCode::Char('2')));
        let sid = st.selected_logbook_entry().unwrap().sid;
        assert!(!st.key_works("↵"));
        assert!(st.handle_key(key(KeyCode::Enter)).is_empty());
        assert_eq!(st.loads(164), vec![SourceCmd::CheckNewTab(sid.clone())]);
        assert!(st.loads(164).is_empty(), "asked once");
        st.apply_source(SourceEvent::NewTabCheck {
            sid: sid.clone(),
            ok: false,
        });
        assert!(!st.key_works("↵"));
        st.apply_source(SourceEvent::NewTabCheck {
            sid: sid.clone(),
            ok: true,
        });
        assert!(st.key_works("↵"));
        assert!(matches!(
            st.handle_key(key(KeyCode::Enter))[..],
            [Action::Source(SourceCmd::ResumeInNewTab { .. })]
        ));
        // The sessions changed: ask again, keeping the last answer meanwhile.
        let sessions = st.data.sessions.clone();
        st.apply_source(SourceEvent::Sessions(sessions));
        assert!(st.key_works("↵"));
        assert_eq!(st.loads(164), vec![SourceCmd::CheckNewTab(sid)]);
        // No agent: nothing to ask, nothing shown.
        st.apply_source(SourceEvent::Connected(false));
        assert!(!st.key_works("↵"));
        assert!(st.loads(164).is_empty());
    }

    /// M14: `↵` on a value that didn't change writes nothing (it would pin
    /// a default into the config file).
    #[test]
    fn saving_an_unchanged_value_writes_nothing() {
        let mut st = sample_state();
        st.tab = Tab::Settings;
        st.handle_key(key(KeyCode::Enter));
        assert_eq!(st.mode, InputMode::ValueEdit);
        assert!(st.handle_key(key(KeyCode::Enter)).is_empty());
        assert_eq!(st.mode, InputMode::Normal);
        st.handle_key(key(KeyCode::Enter));
        st.handle_key(key(KeyCode::Char('5')));
        assert_eq!(
            st.handle_key(key(KeyCode::Enter)),
            vec![Action::Source(SourceCmd::ConfigSet {
                key: "notify_after".into(),
                value: "105".into(),
            })]
        );
    }

    /// M14: ↑↓ and space follow the channels in the order the agent sends.
    #[test]
    fn channel_keys_follow_the_agents_order() {
        let mut st = sample_state();
        st.data.signals.channels.reverse();
        assert_eq!(st.data.signals.channels[0].id, "slack");
        st.handle_key(key(KeyCode::Char('3')));
        // First row: Slack. Space turns it off.
        assert_eq!(
            st.handle_key(key(KeyCode::Char(' '))),
            vec![Action::Source(SourceCmd::ConfigSet {
                key: "notify".into(),
                value: "desktop".into(),
            })]
        );
        st.handle_key(key(KeyCode::Down));
        assert_eq!(
            st.handle_key(key(KeyCode::Char(' '))),
            vec![Action::Source(SourceCmd::ConfigSet {
                key: "notify".into(),
                value: "slack".into(),
            })]
        );
        // ↓ at the last row stays there.
        st.handle_key(key(KeyCode::Down));
        assert_eq!(st.signals_channel_idx, 1);
    }

    /// M7 (rule 3): `o` opens the config file only once it exists.
    #[test]
    fn settings_o_needs_the_config_file() {
        let mut st = sample_state();
        st.tab = Tab::Settings;
        assert!(!st.key_works("o"));
        assert!(st.handle_key(key(KeyCode::Char('o'))).is_empty());
        st.apply_source(SourceEvent::ConfigFile(true));
        assert!(st.key_works("o"));
        assert_eq!(
            st.handle_key(key(KeyCode::Char('o'))),
            vec![Action::Source(SourceCmd::OpenFile(
                "~/.claude/watchkeeper/config".into()
            ))]
        );
    }

    /// I2 (rule 3): with the agent down the doctor can't run here, so `r`
    /// does nothing and `4` only opens the screen.
    #[test]
    fn doctor_keys_need_the_agent() {
        let mut st = sample_state();
        st.connected = false;
        assert_eq!(
            st.handle_key(key(KeyCode::Char('4'))),
            vec![Action::Source(SourceCmd::LoadSettings)]
        );
        assert!(!st.key_works("r"));
        assert!(st.handle_key(key(KeyCode::Char('r'))).is_empty());
        st.connected = true;
        assert!(st.key_works("r"));
        assert_eq!(
            st.handle_key(key(KeyCode::Char('r'))),
            vec![Action::Source(SourceCmd::RunDoctor)]
        );
    }

    /// M11: before the settings load, every value is the registry's default.
    #[test]
    fn defaults_come_from_the_settings_registry() {
        let st = AppState::new(1_764_847_920, Some(0));
        let num = |k: &str| settings::find(k).unwrap().default.parse::<u64>().unwrap();
        assert_eq!(st.stale_minutes, num("stale_minutes"));
        assert_eq!(st.logbook_days, num("logbook_days"));
        assert_eq!(st.logbook_after, num("logbook_after"));
        assert_eq!(
            st.notify_sound(),
            settings::find("notify_sound").unwrap().default
        );
        assert_eq!(
            st.ping_minutes(),
            steps::ladder(&Config::default()),
            "the notify_after / notify_repeat defaults"
        );
        assert!(!st.notify_done() && !st.notify_minimal() && st.quiet_hours().is_none());
        assert_eq!(st.config_path, "", "the real path is set by `run`");
    }

    /// I11: the ping steps come from wk_core's parser, so the screen shows
    /// what the agent will do. A partly invalid `notify_steps` is ignored as
    /// a whole, and the `notify_after` / `notify_repeat` ladder applies.
    #[test]
    fn ping_steps_come_from_the_core_parser() {
        let mut st = sample_state();
        st.apply_settings_for_test("notify_steps", "10:desktop,x:slack");
        st.apply_settings_for_test("notify_after", "5");
        st.apply_settings_for_test("notify_repeat", "20");
        assert_eq!(st.ping_minutes(), [5, 20]);
        st.apply_settings_for_test("notify_steps", "15:desktop,45:desktop");
        assert_eq!(st.ping_minutes(), [15, 45]);
    }

    #[test]
    fn test_notify_uses_an_enabled_channel_and_hides_when_agent_is_down() {
        let mut st = sample_state();
        st.data.signals.channels[0].on = false;
        assert_eq!(st.test_notify_channel().as_deref(), Some("slack"));
        st.handle_key(key(KeyCode::Char('3')));
        assert_eq!(
            st.handle_key(key(KeyCode::Char('t'))),
            vec![Action::Source(SourceCmd::TestNotify {
                channel: "slack".into()
            })]
        );
        st.data.signals.channels[1].on = false;
        assert!(st.test_notify_channel().is_none());
        assert!(st.handle_key(key(KeyCode::Char('t'))).is_empty());
        st.data.signals.channels[1].on = true;
        st.connected = false;
        assert!(st.handle_key(key(KeyCode::Char('t'))).is_empty());
        assert!(!st
            .palette_items()
            .iter()
            .any(|e| e.kind == PaletteKind::ActionTestNotify));
    }

    #[test]
    fn attach_without_short_id_does_nothing_and_is_hidden() {
        let mut st = sample_state();
        st.data.sessions[0].attach_cmd = None;
        st.data.sessions[0].short = None;
        let sel = st.selected_session().unwrap();
        assert!(sel.attach_cmd.is_none());
        assert!(!st.can_copy_attach());
        assert!(st.handle_key(key(KeyCode::Char('a'))).is_empty());
        assert!(st.toast.is_none());
    }

    #[test]
    fn jump_keys_work_only_where_the_session_can_jump() {
        let mut st = sample_state();
        // docs (selected) can jump; billing, which has waited longest, can't.
        st.data.sessions[1].jump = None;
        assert!(st.key_works("↵"));
        assert!(!st.key_works("n"));
        assert!(st.handle_key(key(KeyCode::Char('n'))).is_empty());
        assert!(!st
            .palette_items()
            .iter()
            .any(|e| e.kind == PaletteKind::ActionJumpLongest));

        st.data.sessions[0].jump = None;
        assert!(!st.key_works("↵"));
        assert!(st.handle_key(key(KeyCode::Enter)).is_empty());
        // The palette offers the attach command instead of a jump.
        st.handle_key(key(KeyCode::Char(':')));
        assert_eq!(
            st.handle_key(key(KeyCode::Enter)),
            vec![Action::Copy {
                label: "attach command".into(),
                text: "claude attach 7c2e".into(),
            }]
        );
        st.handle_key(key(KeyCode::Char('o')));
        assert!(st.open_sid.is_some());
        assert!(!st.key_works("^j"));
        assert!(st.handle_key(ctrl(KeyCode::Char('j'))).is_empty());
    }

    #[test]
    fn logbook_keys_work_only_when_they_can() {
        let mut st = sample_state();
        st.handle_key(key(KeyCode::Char('2')));
        let sid = st.selected_logbook_entry().unwrap().sid;
        st.apply_source(SourceEvent::NewTabCheck { sid, ok: true });
        assert!(st.key_works("↵") && st.key_works("y") && st.key_works("o"));
        // Without the agent there is no new tab to open.
        st.connected = false;
        assert!(!st.key_works("↵"));
        assert!(st.handle_key(key(KeyCode::Enter)).is_empty());
        assert!(st.key_works("y"));
        // A day without entries has nothing to copy and no file to open.
        st.logbook_entries.clear();
        assert!(!st.key_works("y") && !st.key_works("o"));
        assert!(st.handle_key(key(KeyCode::Char('y'))).is_empty());
        assert!(st.handle_key(key(KeyCode::Char('o'))).is_empty());
    }

    #[test]
    fn text_entry_modes_isolate_global_shortcuts() {
        let mut st = sample_state();
        for trigger in [KeyCode::Char('/'), KeyCode::Char(':')] {
            st.mode = InputMode::Normal;
            st.handle_key(key(trigger));
            for ch in ['q', '1', 'd', 'p'] {
                let acts = st.handle_key(key(KeyCode::Char(ch)));
                assert!(acts.is_empty());
                assert!(!st.should_quit);
                assert_eq!(st.tab, Tab::Watch);
            }
            st.handle_key(key(KeyCode::Esc));
            assert_eq!(st.mode, InputMode::Normal);
        }

        // ValueEdit on Settings tab also captures 'q', 'd', 'r', digits
        st.handle_key(key(KeyCode::Char('4')));
        st.handle_key(key(KeyCode::Enter));
        assert_eq!(st.mode, InputMode::ValueEdit);
        st.handle_key(key(KeyCode::Backspace));
        st.handle_key(key(KeyCode::Backspace));
        st.handle_key(key(KeyCode::Char('5')));
        st.handle_key(key(KeyCode::Char('q')));
        assert!(!st.should_quit);
        assert_eq!(st.edit_draft, "5q");
        st.handle_key(key(KeyCode::Esc));
        assert_eq!(st.mode, InputMode::Normal);
    }

    #[test]
    fn filter_mode_captures_q_and_digits_instead_of_commands() {
        let mut st = sample_state();
        st.handle_key(key(KeyCode::Char('/')));
        assert_eq!(st.mode, InputMode::Filter);

        // 'q' and '2' type into the filter box; they don't quit or switch tabs.
        let acts = st.handle_key(key(KeyCode::Char('q')));
        assert!(acts.is_empty());
        assert!(!st.should_quit);
        st.handle_key(key(KeyCode::Char('2')));
        assert_eq!(st.tab, Tab::Watch);
        assert_eq!(st.watch_filter, "q2");

        st.handle_key(key(KeyCode::Esc));
        assert_eq!(st.mode, InputMode::Normal);
        assert_eq!(st.watch_filter, "");
    }

    #[test]
    fn navigation_tabs_detail_and_logbook_days() {
        let mut st = sample_state();
        st.handle_key(key(KeyCode::Down));
        assert_eq!(st.selected_watch, 1);

        let acts = st.handle_key(key(KeyCode::Char('o')));
        assert_eq!(
            acts,
            vec![Action::Source(SourceCmd::LoadDetail("b41a0000".into()))]
        );
        assert_eq!(st.open_sid.as_deref(), Some("b41a0000"));

        st.handle_key(key(KeyCode::Esc));
        assert_eq!(st.open_sid, None);

        st.handle_key(key(KeyCode::Char('g')));
        assert_eq!(st.group_by, GroupBy::Folder);
        assert_eq!(st.visible_watch_rows()[0].folder, "billing");

        let today = st.today_date.clone();
        let acts = st.handle_key(key(KeyCode::Char('2')));
        assert_eq!(st.tab, Tab::Logbook);
        assert_eq!(
            acts,
            vec![Action::Source(SourceCmd::LoadLogbook(today.clone()))]
        );

        let prev = crate::model::shift_ymd(&today, -1);
        let acts = st.handle_key(key(KeyCode::Left));
        assert_eq!(st.logbook_date, prev);
        assert_eq!(acts, vec![Action::Source(SourceCmd::LoadLogbook(prev))]);

        let acts = st.handle_key(key(KeyCode::Right));
        assert_eq!(st.logbook_date, today);
        assert_eq!(acts, vec![Action::Source(SourceCmd::LoadLogbook(today))]);
    }

    #[test]
    fn watch_and_detail_action_keys_dispatch_expected_commands() {
        let mut st = sample_state();
        // Enter jumps selected session (docs)
        assert_eq!(
            st.handle_key(key(KeyCode::Enter)),
            vec![Action::Source(SourceCmd::Jump {
                sid: "7c2e91f0".into(),
                attach: Some("claude attach 7c2e".into()),
            })]
        );
        // 'n' jumps longest waiting (billing waits 30m vs docs 12m)
        assert_eq!(
            st.handle_key(key(KeyCode::Char('n'))),
            vec![Action::Source(SourceCmd::Jump {
                sid: "b41a0000".into(),
                attach: Some("claude attach b41a".into()),
            })]
        );
        // 'm', 'p', 'a', 'y'
        assert_eq!(
            st.handle_key(key(KeyCode::Char('m'))),
            vec![Action::Source(SourceCmd::ToggleMute {
                sid: "7c2e91f0".into(),
                on: true,
            })]
        );
        assert_eq!(
            st.handle_key(key(KeyCode::Char('p'))),
            vec![Action::Source(SourceCmd::TogglePause { pause: true })]
        );
        assert_eq!(
            st.handle_key(key(KeyCode::Char('a'))),
            vec![Action::Copy {
                label: "attach command".into(),
                text: "claude attach 7c2e".into(),
            }]
        );
        assert_eq!(
            st.handle_key(key(KeyCode::Char('y'))),
            vec![Action::Copy {
                label: "resume command".into(),
                text: "cd '/Users/you/code/docs' && claude -r 7c2e91f0".into(),
            }]
        );

        // 'o' opens session detail; Ctrl-J jumps from detail; 'Esc' closes
        assert_eq!(
            st.handle_key(key(KeyCode::Char('o'))),
            vec![Action::Source(SourceCmd::LoadDetail("7c2e91f0".into()))]
        );
        assert_eq!(
            st.handle_key(ctrl(KeyCode::Char('j'))),
            vec![Action::Source(SourceCmd::Jump {
                sid: "7c2e91f0".into(),
                attach: Some("claude attach 7c2e".into()),
            })]
        );
        assert_eq!(
            st.handle_key(key(KeyCode::Char('m'))),
            vec![Action::Source(SourceCmd::ToggleMute {
                sid: "7c2e91f0".into(),
                on: true,
            })]
        );
        st.handle_key(key(KeyCode::Esc));
        assert_eq!(st.open_sid, None);
    }

    #[test]
    fn signals_settings_palette_and_logbook_actions_work() {
        let mut st = sample_state();
        // Signals tab
        st.handle_key(key(KeyCode::Char('3')));
        assert_eq!(st.tab, Tab::Signals);
        assert_eq!(
            st.handle_key(key(KeyCode::Char(' '))),
            vec![Action::Source(SourceCmd::ConfigSet {
                key: "notify".into(),
                value: "slack".into(),
            })]
        );
        st.handle_key(key(KeyCode::Tab));
        assert_eq!(st.signals_focus, SignalsFocus::Limits);
        assert_eq!(
            st.handle_key(key(KeyCode::Char(' '))),
            vec![Action::Source(SourceCmd::ConfigSet {
                key: "notify_detail".into(),
                value: "minimal".into(),
            })]
        );
        assert_eq!(
            st.handle_key(key(KeyCode::Char('t'))),
            vec![Action::Source(SourceCmd::TestNotify {
                channel: "desktop".into(),
            })]
        );
        assert_eq!(
            st.handle_key(key(KeyCode::Char('d'))),
            vec![Action::Source(SourceCmd::ConfigSet {
                key: "notify_done".into(),
                value: "1".into(),
            })]
        );
        assert_eq!(
            st.handle_key(key(KeyCode::Char('s'))),
            vec![Action::Copy {
                label: "Slack setup command".into(),
                text: SLACK_SETUP_CMD.into(),
            }]
        );

        // Settings tab
        st.handle_key(key(KeyCode::Char('4')));
        assert_eq!(st.tab, Tab::Settings);
        st.apply_source(SourceEvent::ConfigFile(true));
        assert_eq!(
            st.handle_key(key(KeyCode::Char('d'))),
            vec![Action::Source(SourceCmd::ConfigReset {
                key: "notify_after".into(),
            })]
        );
        assert_eq!(
            st.handle_key(key(KeyCode::Char('o'))),
            vec![Action::Source(SourceCmd::OpenFile(
                "~/.claude/watchkeeper/config".into()
            ))]
        );
        assert_eq!(
            st.handle_key(key(KeyCode::Char('r'))),
            vec![Action::Source(SourceCmd::RunDoctor)]
        );
        st.handle_key(key(KeyCode::Enter));
        assert_eq!(st.mode, InputMode::ValueEdit);
        st.edit_draft = "15".into();
        assert_eq!(
            st.handle_key(key(KeyCode::Enter)),
            vec![Action::Source(SourceCmd::ConfigSet {
                key: "notify_after".into(),
                value: "15".into(),
            })]
        );

        // Palette + Help
        st.handle_key(key(KeyCode::Char('?')));
        assert_eq!(st.mode, InputMode::Help);
        st.handle_key(key(KeyCode::Esc));
        assert_eq!(st.mode, InputMode::Normal);

        st.handle_key(key(KeyCode::Char(':')));
        assert_eq!(st.mode, InputMode::Palette);
        for c in "pause".chars() {
            st.handle_key(key(KeyCode::Char(c)));
        }
        let acts = st.handle_key(key(KeyCode::Enter));
        assert_eq!(
            acts,
            vec![Action::Source(SourceCmd::TogglePause { pause: true })]
        );

        // Logbook tab
        st.handle_key(key(KeyCode::Char('2')));
        st.apply_source(SourceEvent::NewTabCheck {
            sid: "6f1c".into(),
            ok: true,
        });
        assert_eq!(
            st.handle_key(key(KeyCode::Enter)),
            vec![Action::Source(SourceCmd::ResumeInNewTab {
                sid: "6f1c".into(),
                resume_cmd: "cd '/Users/you/code/api' && claude -r 6f1c".into(),
            })]
        );
        assert_eq!(
            st.handle_key(key(KeyCode::Char('o'))),
            vec![Action::Source(SourceCmd::OpenFile(
                "/tmp/logbook/2025-12-04.md".into()
            ))]
        );
    }

    #[test]
    fn transcript_scrolls_by_turn_and_stops_at_the_first() {
        let mut st = sample_state();
        st.handle_key(key(KeyCode::Char('o')));
        st.detail_turns = vec![TranscriptTurnItem::default(); 3];
        for _ in 0..5 {
            st.handle_key(key(KeyCode::Char('k')));
        }
        assert_eq!(st.detail_scroll, 3);
        st.handle_key(key(KeyCode::Char('j')));
        assert_eq!(st.detail_scroll, 2);
    }

    #[test]
    fn an_open_session_keeps_only_its_own_transcript() {
        let mut st = sample_state();
        st.detail_sid = "other".into();
        st.detail_turns = vec![TranscriptTurnItem::default()];
        st.handle_key(key(KeyCode::Char('o')));
        let open = st.open_sid.clone().unwrap();
        assert!(st.detail_turns.is_empty());
        // A late answer for another session doesn't replace it.
        st.apply_source(SourceEvent::Detail {
            sid: "other".into(),
            history: vec![],
            turns: vec![TranscriptTurnItem::default()],
        });
        assert_eq!(st.detail_sid, open);
        assert!(st.detail_turns.is_empty());
    }

    fn snapshot_with_reply_at(st: &mut AppState, at: i64) {
        let mut data = st.data.clone();
        for s in &mut data.sessions {
            s.last_reply_at = Some(at);
        }
        st.apply_source(SourceEvent::Snapshot(data));
    }

    #[test]
    fn preview_waits_one_tick_and_loads_only_the_last_reply() {
        let mut st = sample_state();
        snapshot_with_reply_at(&mut st, 1_000);
        let sid = st.selected_session().unwrap().sid;
        // Moving every tick loads nothing; a selection held for one tick loads.
        assert!(st.loads(164).is_empty());
        st.handle_key(key(KeyCode::Down));
        assert!(st.loads(164).is_empty());
        st.handle_key(key(KeyCode::Up));
        assert!(st.loads(164).is_empty());
        assert_eq!(st.loads(164), vec![SourceCmd::LoadPreview(sid.clone())]);
        assert!(st.loads(164).is_empty(), "asked once");
        // Compact widths show no footer, so nothing is read.
        let mut narrow = sample_state();
        snapshot_with_reply_at(&mut narrow, 1_000);
        for _ in 0..3 {
            assert!(narrow.loads(100).is_empty());
        }
    }

    #[test]
    fn a_newer_reply_hides_the_old_footer_and_reloads_it() {
        let mut st = sample_state();
        snapshot_with_reply_at(&mut st, 1_000);
        let sid = st.selected_session().unwrap().sid;
        st.loads(164);
        st.loads(164);
        st.apply_source(SourceEvent::Preview {
            sid: sid.clone(),
            at: Some(1_000),
            footer: Some("⟦state: needs-you⟧".into()),
        });
        let s = st.selected_session().unwrap();
        assert_eq!(st.preview_footer(&s).as_deref(), Some("⟦state: needs-you⟧"));

        snapshot_with_reply_at(&mut st, 2_000);
        let s = st.selected_session().unwrap();
        assert_eq!(st.preview_footer(&s), None, "old footer under a new reply");
        st.loads(164);
        assert_eq!(st.loads(164), vec![SourceCmd::LoadPreview(sid)]);
    }

    #[test]
    fn an_open_session_reloads_when_its_reply_changes() {
        let mut st = sample_state();
        snapshot_with_reply_at(&mut st, 1_000);
        let acts = st.handle_key(key(KeyCode::Char('o')));
        let sid = st.open_sid.clone().unwrap();
        assert_eq!(
            acts,
            vec![Action::Source(SourceCmd::LoadDetail(sid.clone()))]
        );
        assert!(st.loads(164).is_empty(), "already asked");
        st.apply_source(SourceEvent::Detail {
            sid: sid.clone(),
            history: vec![],
            turns: vec![],
        });
        assert!(st.loads(164).is_empty());
        snapshot_with_reply_at(&mut st, 2_000);
        assert_eq!(st.loads(164), vec![SourceCmd::LoadDetail(sid)]);
    }

    #[test]
    fn direct_fixture_load_populates_app_state() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let fx = repo.join("tests/fixtures/design");
        let agents = wk_core::agents::parse(&std::fs::read(fx.join("agents.json")).unwrap());
        let data = load_from_files_with(
            &fx.join("wk"),
            Some(&fx.join("home/.claude")),
            1_764_847_920,
            agents,
        );
        let mut st = AppState::new(1_764_847_920, Some(0));
        st.apply_source(SourceEvent::Snapshot(data));
        assert_eq!(st.visible_watch_rows().len(), 8);
    }
}
