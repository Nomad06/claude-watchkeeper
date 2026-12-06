//! Interactive UI state machine, modes, command palette, and M7 action dispatch.

use crate::model::{
    format_hhmm, format_hhmmss, format_ymd, shift_ymd, AppData, DataStatsItem, DoctorCheckItem,
    HistorySegmentItem, LogbookDayItem, LogbookEntryItem, SessionItem, SettingItem, StateKind,
    TranscriptTurnItem,
};
use crate::source::{SourceCmd, SourceEvent};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::collections::BTreeMap;
use wk_core::fmt::age;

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
    Reply,
    Permission,
    DenyReason,
    ConfirmSend,
    Help,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PendingSend {
    Reply {
        sid: String,
        text: String,
        target: String,
    },
    Answer {
        sid: String,
        choice: String,
        label: String,
        detail: String,
        reason: Option<String>,
        target: String,
    },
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
    ActionOpenSettings,
    ActionRunDoctor,
    CopyResume(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteEntry {
    pub group: &'static str,
    pub label: String,
    pub detail: String,
    pub right: String,
    pub state: Option<StateKind>,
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
    pub logbook_range: Vec<LogbookDayItem>,
    pub logbook_selected: usize,
    pub logbook_filter: String,
    pub logbook_path: String,
    pub logbook_days: u64,
    pub logbook_after: u64,
    pub settings: Vec<SettingItem>,
    pub settings_selected: usize,
    pub config_path: String,
    pub edit_draft: String,
    pub edit_error: Option<String>,
    pub doctor_checked_at: Option<i64>,
    pub doctor_checks: Vec<DoctorCheckItem>,
    pub data_stats: DataStatsItem,
    pub signals_focus: SignalsFocus,
    pub signals_channel_idx: usize,
    pub palette_query: String,
    pub palette_selected: usize,
    pub notify_sound: String,
    pub notify_detail: String,
    pub notify_done: bool,
    pub quiet_hours: String,
    pub notify_steps_display: Vec<u64>,
    pub mode: InputMode,
    pub reply_draft: String,
    pub permission_sid: Option<String>,
    pub permission_selected: usize,
    pub deny_draft: String,
    pub pending_send: Option<PendingSend>,
    pub connected: bool,
    pub now: i64,
    pub tz_offset_secs: Option<i32>,
    pub home_dir: Option<String>,
    pub is_mac: bool,
    pub toast: Option<(String, bool)>,
    pub should_quit: bool,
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
            logbook_range: Vec::new(),
            logbook_selected: 0,
            logbook_filter: String::new(),
            logbook_path: String::new(),
            logbook_days: 30,
            logbook_after: 60,
            settings: Vec::new(),
            settings_selected: 0,
            config_path: "~/.claude/watchkeeper/config".to_string(),
            edit_draft: String::new(),
            edit_error: None,
            doctor_checked_at: None,
            doctor_checks: Vec::new(),
            data_stats: DataStatsItem::default(),
            signals_focus: SignalsFocus::Channels,
            signals_channel_idx: 0,
            palette_query: String::new(),
            palette_selected: 0,
            notify_sound: "Glass".to_string(),
            notify_detail: "mission".to_string(),
            notify_done: false,
            quiet_hours: String::new(),
            notify_steps_display: vec![10, 30, 90],
            mode: InputMode::Normal,
            reply_draft: String::new(),
            permission_sid: None,
            permission_selected: 0,
            deny_draft: String::new(),
            pending_send: None,
            connected: false,
            now,
            tz_offset_secs,
            home_dir: std::env::var("HOME").ok(),
            is_mac: cfg!(target_os = "macos"),
            toast: None,
            should_quit: false,
        }
    }

    pub fn clock_hhmmss(&self) -> String {
        format_hhmmss(self.now, self.tz_offset_secs)
    }

    pub fn apply_source(&mut self, ev: SourceEvent) {
        match ev {
            SourceEvent::Snapshot(data) => {
                self.data = data;
                self.clamp_selections();
            }
            SourceEvent::Sessions(s) => {
                self.data.sessions = s;
                self.clamp_selections();
            }
            SourceEvent::Signals(sig) => {
                self.data.signals = sig;
            }
            SourceEvent::Problems(probs) => {
                self.data.problems = probs;
            }
            SourceEvent::Connected(ok) => {
                self.connected = ok;
            }
            SourceEvent::Detail {
                sid,
                history,
                turns,
            } => {
                self.detail_sid = sid;
                self.detail_history = history;
                self.detail_turns = turns;
                self.detail_scroll = 0;
            }
            SourceEvent::Logbook {
                date,
                entries,
                range,
                path,
                days_kept,
                after_min,
            } => {
                self.logbook_date = date;
                self.logbook_entries = entries;
                self.logbook_range = range;
                self.logbook_path = path;
                self.logbook_days = days_kept;
                self.logbook_after = after_min;
                self.clamp_selections();
            }
            SourceEvent::Settings(list) => {
                self.settings = list;
                self.sync_settings_cache();
                self.clamp_selections();
            }
            SourceEvent::Doctor { checked_at, checks } => {
                self.doctor_checked_at = Some(checked_at);
                self.doctor_checks = checks;
            }
            SourceEvent::DataStats(stats) => {
                self.data_stats = stats;
            }
            SourceEvent::ActionFeedback { message, is_error } => {
                self.toast = Some((message, is_error));
                if !is_error {
                    self.edit_error = None;
                }
            }
            SourceEvent::ConfigError { key, message } => {
                self.edit_error = Some(format!("{key}: {message}"));
                self.toast = Some((message, true));
            }
        }
    }

    fn sync_settings_cache(&mut self) {
        let get = |k: &str| {
            self.settings
                .iter()
                .find(|s| s.key == k)
                .map(|s| s.value.as_str())
        };
        if let Some(v) = get("notify_sound") {
            self.notify_sound = if v.is_empty() { "Glass" } else { v }.to_string();
        }
        if let Some(v) = get("notify_detail") {
            self.notify_detail = if v == "minimal" { "minimal" } else { "mission" }.to_string();
        }
        if let Some(v) = get("notify_done") {
            self.notify_done = v == "1";
        }
        if let Some(v) = get("quiet_hours") {
            self.quiet_hours = v.to_string();
        }
        let mut mins = Vec::new();
        if let Some(raw_steps) = get("notify_steps") {
            for part in raw_steps.split(',') {
                if let Some((m, _)) = part.split_once(':') {
                    if let Ok(n) = m.trim().parse::<u64>() {
                        if n > 0 && !mins.contains(&n) {
                            mins.push(n);
                        }
                    }
                }
            }
        }
        if mins.is_empty() {
            if let Some(after) = get("notify_after").and_then(|v| v.parse::<u64>().ok()) {
                if after > 0 {
                    mins.push(after);
                }
            }
            if let Some(rep) = get("notify_repeat") {
                for p in rep.split(',') {
                    if let Ok(n) = p.trim().parse::<u64>() {
                        if n > 0 && !mins.contains(&n) {
                            mins.push(n);
                        }
                    }
                }
            }
        }
        if !mins.is_empty() {
            mins.sort_unstable();
            self.notify_steps_display = mins;
        }
    }

    pub fn filtered_sessions(&self) -> Vec<SessionItem> {
        let q = self.watch_filter.trim().to_ascii_lowercase();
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
        let items = self.filtered_sessions();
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

    pub fn filtered_logbook(&self) -> Vec<LogbookEntryItem> {
        let q = self.logbook_filter.trim().to_ascii_lowercase();
        self.logbook_entries
            .iter()
            .filter(|e| {
                if q.is_empty() {
                    return true;
                }
                e.folder.to_ascii_lowercase().contains(&q)
                    || e.mission.to_ascii_lowercase().contains(&q)
                    || e.state.lower_word().contains(&q)
            })
            .cloned()
            .collect()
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

    pub fn palette_items(&self) -> Vec<PaletteEntry> {
        let q = self.palette_query.trim().to_ascii_lowercase();
        let matches = |hay: &str| q.is_empty() || hay.to_ascii_lowercase().contains(&q);
        let mut out = Vec::new();

        for s in self.visible_watch_rows() {
            let hay = format!("{} {} {}", s.folder, s.mission, s.state.lower_word());
            if matches(&hay) {
                let raw_age = s.age_text(self.now);
                let age_cell = if s.stale {
                    format!("~{raw_age}")
                } else {
                    raw_age
                };
                out.push(PaletteEntry {
                    group: "sessions · jump",
                    label: s.folder.clone(),
                    detail: if s.reason == "permission" {
                        format!("permission? {}", s.mission)
                    } else {
                        s.mission.clone()
                    },
                    right: age_cell,
                    state: Some(s.state),
                    kind: PaletteKind::SessionJump(s.sid.clone()),
                });
            }
        }

        let longest_label = match self.longest_waiting_session() {
            Some(s) => format!("Jump to the session that has waited longest · {}", s.folder),
            None => "Jump to the session that has waited longest".to_string(),
        };
        let pause_label = if self.data.signals.paused_until.is_some() {
            "Resume pings".to_string()
        } else {
            "Pause pings for 1 hour".to_string()
        };
        let actions = [
            (longest_label, "n", PaletteKind::ActionJumpLongest),
            (pause_label, "p", PaletteKind::ActionTogglePause),
            (
                "Send a test notification".to_string(),
                "t",
                PaletteKind::ActionTestNotify,
            ),
            (
                "Open today's logbook".to_string(),
                "2",
                PaletteKind::ActionOpenLogbook,
            ),
            (
                "Change notification settings…".to_string(),
                "3",
                PaletteKind::ActionOpenSignals,
            ),
            (
                "All settings & doctor".to_string(),
                "4",
                PaletteKind::ActionOpenSettings,
            ),
            (
                "Run doctor checks again".to_string(),
                "r",
                PaletteKind::ActionRunDoctor,
            ),
        ];
        for (label, shortcut, kind) in actions {
            if matches(&label) {
                out.push(PaletteEntry {
                    group: "actions",
                    label,
                    detail: String::new(),
                    right: shortcut.to_string(),
                    state: None,
                    kind,
                });
            }
        }

        for e in &self.logbook_entries {
            let hay = format!("{} {} resume", e.folder, e.mission);
            if matches(&hay) {
                let start = e
                    .started_at
                    .map(|at| format_hhmm(at, self.tz_offset_secs))
                    .unwrap_or_else(|| "??:??".into());
                let end = format_hhmm(e.ended_at, self.tz_offset_secs);
                out.push(PaletteEntry {
                    group: "closed today · copy resume command",
                    label: e.folder.clone(),
                    detail: e.mission.clone(),
                    right: format!("{start} → {end}"),
                    state: None,
                    kind: PaletteKind::CopyResume(e.resume_cmd.clone()),
                });
            }
        }
        out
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

        match self.mode {
            InputMode::Filter => return self.handle_filter_key(key),
            InputMode::Palette => return self.handle_palette_key(key),
            InputMode::ValueEdit => return self.handle_value_edit_key(key),
            InputMode::Reply => return self.handle_reply_key(key),
            InputMode::Permission => return self.handle_permission_key(key),
            InputMode::DenyReason => return self.handle_deny_reason_key(key),
            InputMode::ConfirmSend => return self.handle_confirm_send_key(key),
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
                return vec![];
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
                return vec![
                    Action::Source(SourceCmd::LoadSettings),
                    Action::Source(SourceCmd::RunDoctor),
                ];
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

    fn handle_filter_key(&mut self, key: KeyEvent) -> Vec<Action> {
        let target = match self.tab {
            Tab::Logbook => &mut self.logbook_filter,
            _ => &mut self.watch_filter,
        };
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
            PaletteKind::SessionJump(sid) => vec![Action::Source(SourceCmd::Jump(sid))],
            PaletteKind::ActionJumpLongest => self.jump_longest_action(),
            PaletteKind::ActionTogglePause => vec![self.toggle_pause_action()],
            PaletteKind::ActionTestNotify => vec![Action::Source(SourceCmd::TestNotify {
                channel: "desktop".to_string(),
            })],
            PaletteKind::ActionOpenLogbook => {
                self.tab = Tab::Logbook;
                self.open_sid = None;
                vec![Action::Source(SourceCmd::LoadLogbook(
                    self.logbook_date.clone(),
                ))]
            }
            PaletteKind::ActionOpenSignals => {
                self.tab = Tab::Signals;
                self.open_sid = None;
                vec![Action::Source(SourceCmd::LoadSettings)]
            }
            PaletteKind::ActionOpenSettings => {
                self.tab = Tab::Settings;
                self.open_sid = None;
                vec![
                    Action::Source(SourceCmd::LoadSettings),
                    Action::Source(SourceCmd::RunDoctor),
                ]
            }
            PaletteKind::ActionRunDoctor => {
                self.tab = Tab::Settings;
                self.open_sid = None;
                vec![Action::Source(SourceCmd::RunDoctor)]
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

    pub fn permission_session(&self) -> Option<SessionItem> {
        if let Some(sid) = &self.permission_sid {
            if let Some(s) = self.data.sessions.iter().find(|s| &s.sid == sid) {
                return Some(s.clone());
            }
        }
        self.selected_session()
    }

    fn target_display(s: &SessionItem) -> String {
        s.terminal_label
            .clone()
            .or_else(|| s.terminal_program.clone())
            .unwrap_or_else(|| "terminal".to_string())
    }

    fn queue_permission_confirm(&mut self, idx: usize) -> Vec<Action> {
        let Some(s) = self.permission_session() else {
            self.mode = InputMode::Normal;
            return vec![];
        };
        let target = Self::target_display(&s);
        match idx {
            0 => {
                self.pending_send = Some(PendingSend::Answer {
                    sid: s.sid,
                    choice: "allow_once".into(),
                    label: "Allow once".into(),
                    detail: "Send `1` to accept this prompt once.".into(),
                    reason: None,
                    target,
                });
                self.mode = InputMode::ConfirmSend;
                vec![]
            }
            1 => {
                let rule = s
                    .permission
                    .as_ref()
                    .and_then(|p| p.always_rule.clone())
                    .unwrap_or_else(|| "rule".into());
                let file = s
                    .permission
                    .as_ref()
                    .and_then(|p| p.rule_file.clone())
                    .unwrap_or_else(|| wk_core::reply::RULE_FILE.into());
                self.pending_send = Some(PendingSend::Answer {
                    sid: s.sid,
                    choice: "always_allow".into(),
                    label: format!("Always allow in {}", s.folder),
                    detail: format!("Write `{rule}` to `{file}` and accept."),
                    reason: None,
                    target,
                });
                self.mode = InputMode::ConfirmSend;
                vec![]
            }
            2 => {
                self.deny_draft.clear();
                self.mode = InputMode::DenyReason;
                vec![]
            }
            _ => {
                self.mode = InputMode::Normal;
                self.permission_sid = None;
                vec![Action::Source(SourceCmd::Jump(s.sid))]
            }
        }
    }

    fn handle_reply_key(&mut self, key: KeyEvent) -> Vec<Action> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        match (key.code, ctrl, shift) {
            (KeyCode::Esc, _, _) => {
                self.mode = InputMode::Normal;
                vec![]
            }
            (KeyCode::Enter, _, true) | (KeyCode::Char('j'), true, _) => {
                self.reply_draft.push('\n');
                vec![]
            }
            (KeyCode::Enter, false, false) => {
                let clean = self.reply_draft.trim_end_matches('\n').to_string();
                if clean.trim().is_empty() {
                    return vec![];
                }
                if let Some(s) = self.selected_session() {
                    let target = Self::target_display(&s);
                    self.pending_send = Some(PendingSend::Reply {
                        sid: s.sid,
                        text: clean,
                        target,
                    });
                    self.mode = InputMode::ConfirmSend;
                } else {
                    self.mode = InputMode::Normal;
                }
                vec![]
            }
            (KeyCode::Backspace, _, _) => {
                self.reply_draft.pop();
                vec![]
            }
            (KeyCode::Char(c), false, _) if !alt => {
                self.reply_draft.push(c);
                vec![]
            }
            _ => vec![],
        }
    }

    fn handle_permission_key(&mut self, key: KeyEvent) -> Vec<Action> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match (key.code, ctrl) {
            (KeyCode::Esc, _) => {
                self.mode = InputMode::Normal;
                self.permission_sid = None;
                vec![]
            }
            (KeyCode::Up, _) | (KeyCode::Char('k'), false) => {
                self.permission_selected = self.permission_selected.saturating_sub(1);
                vec![]
            }
            (KeyCode::Down, _) => {
                self.permission_selected = (self.permission_selected + 1).min(3);
                vec![]
            }
            (KeyCode::Char('y'), false) => self.queue_permission_confirm(0),
            (KeyCode::Char('a'), false) => self.queue_permission_confirm(1),
            (KeyCode::Char('n'), false) => self.queue_permission_confirm(2),
            (KeyCode::Char('j'), false) => self.queue_permission_confirm(3),
            (KeyCode::Enter, _) => self.queue_permission_confirm(self.permission_selected),
            _ => vec![],
        }
    }

    fn handle_deny_reason_key(&mut self, key: KeyEvent) -> Vec<Action> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match (key.code, ctrl) {
            (KeyCode::Esc, _) => {
                self.mode = InputMode::Permission;
                vec![]
            }
            (KeyCode::Enter, _) => {
                let Some(s) = self.permission_session() else {
                    self.mode = InputMode::Normal;
                    return vec![];
                };
                let target = Self::target_display(&s);
                let clean = self.deny_draft.trim().to_string();
                let reason = (!clean.is_empty()).then_some(clean);
                let detail = match &reason {
                    Some(why) => format!("Deny with reason: \"{why}\""),
                    None => "Send `3` to deny without a message.".to_string(),
                };
                self.pending_send = Some(PendingSend::Answer {
                    sid: s.sid,
                    choice: "deny".into(),
                    label: "Deny permission".into(),
                    detail,
                    reason,
                    target,
                });
                self.mode = InputMode::ConfirmSend;
                vec![]
            }
            (KeyCode::Backspace, _) => {
                self.deny_draft.pop();
                vec![]
            }
            (KeyCode::Char(c), false) if !alt => {
                self.deny_draft.push(c);
                vec![]
            }
            _ => vec![],
        }
    }

    fn handle_confirm_send_key(&mut self, key: KeyEvent) -> Vec<Action> {
        match key.code {
            KeyCode::Esc => {
                let back = match &self.pending_send {
                    Some(PendingSend::Reply { .. }) => InputMode::Reply,
                    Some(PendingSend::Answer {
                        reason: Some(_), ..
                    }) => InputMode::DenyReason,
                    Some(PendingSend::Answer { .. }) => InputMode::Permission,
                    None => InputMode::Normal,
                };
                self.pending_send = None;
                self.mode = back;
                vec![]
            }
            KeyCode::Enter | KeyCode::Char('y') => {
                let Some(pending) = self.pending_send.take() else {
                    self.mode = InputMode::Normal;
                    return vec![];
                };
                self.mode = InputMode::Normal;
                match pending {
                    PendingSend::Reply { sid, text, .. } => {
                        self.reply_draft.clear();
                        vec![Action::Source(SourceCmd::Reply { sid, text })]
                    }
                    PendingSend::Answer {
                        sid,
                        choice,
                        reason,
                        ..
                    } => {
                        self.deny_draft.clear();
                        self.permission_sid = None;
                        vec![Action::Source(SourceCmd::Answer {
                            sid,
                            choice,
                            reason,
                        })]
                    }
                }
            }
            _ => vec![],
        }
    }

    fn toggle_pause_action(&self) -> Action {
        Action::Source(SourceCmd::TogglePause {
            pause: self.data.signals.paused_until.is_none(),
        })
    }

    fn jump_longest_action(&mut self) -> Vec<Action> {
        if let Some(s) = self.longest_waiting_session() {
            vec![Action::Source(SourceCmd::Jump(s.sid))]
        } else {
            self.toast = Some(("No session is waiting".to_string(), false));
            vec![Action::Toast {
                message: "No session is waiting".to_string(),
                is_error: false,
            }]
        }
    }

    fn copy_selected_attach(&mut self) -> Vec<Action> {
        let Some(s) = self.selected_session() else {
            return vec![];
        };
        if let Some(cmd) = s.attach_cmd {
            vec![Action::Copy {
                label: "attach command".to_string(),
                text: cmd,
            }]
        } else {
            self.toast = Some((
                "No short ID for attach; press y for resume".to_string(),
                false,
            ));
            vec![Action::Toast {
                message: "No short ID for attach; press y for resume".to_string(),
                is_error: false,
            }]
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
                (KeyCode::Up, _) | (KeyCode::Char('k'), false) => {
                    self.detail_scroll = self.detail_scroll.saturating_add(1);
                }
                (KeyCode::Down, _) | (KeyCode::Char('j'), false) => {
                    self.detail_scroll = self.detail_scroll.saturating_sub(1);
                }
                (KeyCode::Char('j'), true) => {
                    if let Some(s) = self.selected_session() {
                        return vec![Action::Source(SourceCmd::Jump(s.sid))];
                    }
                }
                (KeyCode::Char('r'), false) => {
                    if let Some(s) = self.selected_session() {
                        if s.can_answer && s.reason == "permission" {
                            self.permission_sid = Some(s.sid);
                            self.permission_selected = 0;
                            self.mode = InputMode::Permission;
                        } else if s.can_reply {
                            self.reply_draft.clear();
                            self.mode = InputMode::Reply;
                        }
                    }
                }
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
            (KeyCode::Enter, _) => {
                if let Some(s) = self.selected_session() {
                    if s.can_answer && s.reason == "permission" {
                        self.permission_sid = Some(s.sid);
                        self.permission_selected = 0;
                        self.mode = InputMode::Permission;
                    } else {
                        return vec![Action::Source(SourceCmd::Jump(s.sid))];
                    }
                }
            }
            (KeyCode::Char('r'), false) => {
                if let Some(s) = self.selected_session() {
                    if s.can_answer && s.reason == "permission" {
                        self.permission_sid = Some(s.sid);
                        self.permission_selected = 0;
                        self.mode = InputMode::Permission;
                    } else if s.can_reply {
                        let sid = s.sid.clone();
                        self.open_sid = Some(sid.clone());
                        self.detail_sid = sid.clone();
                        self.detail_scroll = 0;
                        self.reply_draft.clear();
                        self.mode = InputMode::Reply;
                        return vec![Action::Source(SourceCmd::LoadDetail(sid))];
                    }
                }
            }
            (KeyCode::Char('o'), false) => {
                if let Some(s) = self.selected_session() {
                    let sid = s.sid.clone();
                    self.open_sid = Some(sid.clone());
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
                self.logbook_selected = 0;
                return vec![Action::Source(SourceCmd::LoadLogbook(
                    self.logbook_date.clone(),
                ))];
            }
            KeyCode::Right | KeyCode::Char('l') => {
                if self.logbook_date < self.today_date {
                    self.logbook_date = shift_ymd(&self.logbook_date, 1);
                    self.logbook_selected = 0;
                    return vec![Action::Source(SourceCmd::LoadLogbook(
                        self.logbook_date.clone(),
                    ))];
                }
            }
            KeyCode::Enter => {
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
                if !self.logbook_path.is_empty() {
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
            KeyCode::Up | KeyCode::Char('k') | KeyCode::Down | KeyCode::Char('j') => {
                if self.signals_focus == SignalsFocus::Channels
                    && self.data.signals.channels.len() > 1
                {
                    self.signals_channel_idx = 1 - self.signals_channel_idx.min(1);
                }
            }
            KeyCode::Char(' ') => match self.signals_focus {
                SignalsFocus::Channels => {
                    let desktop_on = self
                        .data
                        .signals
                        .channels
                        .iter()
                        .find(|c| c.id == "desktop")
                        .is_some_and(|c| c.on);
                    let slack_on = self
                        .data
                        .signals
                        .channels
                        .iter()
                        .find(|c| c.id == "slack")
                        .is_some_and(|c| c.on);
                    let (mut d, mut s) = (desktop_on, slack_on);
                    if self.signals_channel_idx == 0 {
                        d = !d;
                    } else {
                        s = !s;
                    }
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
                    let next = if self.notify_detail == "minimal" {
                        "mission"
                    } else {
                        "minimal"
                    };
                    self.notify_detail = next.to_string();
                    return vec![Action::Source(SourceCmd::ConfigSet {
                        key: "notify_detail".to_string(),
                        value: next.to_string(),
                    })];
                }
            },
            KeyCode::Char('p') => return vec![self.toggle_pause_action()],
            KeyCode::Char('t') => {
                return vec![Action::Source(SourceCmd::TestNotify {
                    channel: "desktop".to_string(),
                })];
            }
            KeyCode::Char('d') => {
                let next = if self.notify_done { "0" } else { "1" };
                self.notify_done = !self.notify_done;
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
            KeyCode::Char('o') => {
                return vec![Action::Source(SourceCmd::OpenFile(
                    self.config_path.clone(),
                ))];
            }
            KeyCode::Char('r') => {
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
                    attach_cmd: Some("claude attach 7c2e".into()),
                    resume_cmd: "cd '/Users/you/code/docs' && claude -r 7c2e91f0".into(),
                    can_reply: false,
                    can_answer: false,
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
                    attach_cmd: Some("claude attach b41a".into()),
                    resume_cmd: "cd '/Users/you/code/billing' && claude -r b41a0000".into(),
                    can_reply: false,
                    can_answer: false,
                    permission: Some(PermissionItem {
                        tool: "Bash".into(),
                        input: "npm run migrate".into(),
                        always_rule: None,
                        rule_file: None,
                    }),
                    last_reply: None,
                    last_reply_at: None,
                    question: None,
                    ping_steps: vec![],
                    ping_next: None,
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
    fn watch_and_detail_action_keys_dispatch_expected_commands() {
        let mut st = sample_state();
        // Enter jumps selected session (docs)
        assert_eq!(
            st.handle_key(key(KeyCode::Enter)),
            vec![Action::Source(SourceCmd::Jump("7c2e91f0".into()))]
        );
        // 'n' jumps longest waiting (billing waits 30m vs docs 12m)
        assert_eq!(
            st.handle_key(key(KeyCode::Char('n'))),
            vec![Action::Source(SourceCmd::Jump("b41a0000".into()))]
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
            vec![Action::Source(SourceCmd::Jump("7c2e91f0".into()))]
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

    #[test]
    fn m9_reply_and_permission_flows_respect_capabilities() {
        let mut st = sample_state();
        // Pre-M9 / reply=0: 'r' does nothing on non-capable sessions.
        assert!(st.handle_key(key(KeyCode::Char('r'))).is_empty());
        assert_eq!(st.mode, InputMode::Normal);

        // Enable capabilities on both sample sessions.
        st.data.sessions[0].can_reply = true;
        st.data.sessions[1].can_reply = true;
        st.data.sessions[1].can_answer = true;
        if let Some(ref mut perm) = st.data.sessions[1].permission {
            perm.always_rule = Some("Bash(npm run migrate:*)".into());
            perm.rule_file = Some(".claude/settings.local.json".into());
        }

        // Session 0 (needs-you question): 'r' opens session detail in Reply mode.
        let load = st.handle_key(key(KeyCode::Char('r')));
        assert_eq!(
            load,
            vec![Action::Source(SourceCmd::LoadDetail("7c2e91f0".into()))]
        );
        assert_eq!(st.mode, InputMode::Reply);
        st.handle_key(key(KeyCode::Char('o')));
        st.handle_key(key(KeyCode::Char('k')));
        st.handle_key(key(KeyCode::Enter));
        assert_eq!(st.mode, InputMode::ConfirmSend);
        let reply_acts = st.handle_key(key(KeyCode::Enter));
        assert_eq!(
            reply_acts,
            vec![Action::Source(SourceCmd::Reply {
                sid: "7c2e91f0".into(),
                text: "ok".into(),
            })]
        );
        assert_eq!(st.mode, InputMode::Normal);

        // Close detail back to watch, move to permission session (idx 1), Enter opens Permission overlay.
        st.open_sid = None;
        st.handle_key(key(KeyCode::Down));
        assert!(st.handle_key(key(KeyCode::Enter)).is_empty());
        assert_eq!(st.mode, InputMode::Permission);

        // 'a' previews AlwaysAllow, Enter sends Answer with always_allow.
        st.handle_key(key(KeyCode::Char('a')));
        assert_eq!(st.mode, InputMode::ConfirmSend);
        assert_eq!(
            st.handle_key(key(KeyCode::Enter)),
            vec![Action::Source(SourceCmd::Answer {
                sid: "b41a0000".into(),
                choice: "always_allow".into(),
                reason: None,
            })]
        );

        // 'n' opens DenyReason, typing reason + Enter -> ConfirmSend -> Answer deny.
        st.handle_key(key(KeyCode::Enter));
        assert_eq!(st.mode, InputMode::Permission);
        st.handle_key(key(KeyCode::Char('n')));
        assert_eq!(st.mode, InputMode::DenyReason);
        for ch in "use vitest".chars() {
            st.handle_key(key(KeyCode::Char(ch)));
        }
        st.handle_key(key(KeyCode::Enter));
        assert_eq!(st.mode, InputMode::ConfirmSend);
        assert_eq!(
            st.handle_key(key(KeyCode::Char('y'))),
            vec![Action::Source(SourceCmd::Answer {
                sid: "b41a0000".into(),
                choice: "deny".into(),
                reason: Some("use vitest".into()),
            })]
        );
    }
}
