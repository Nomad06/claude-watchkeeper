//! Read-only UI state machine, filtering, grouping, and key handling.

use crate::model::{
    format_hhmmss, format_ymd, shift_ymd, AppData, HistorySegmentItem, LogbookDayItem,
    LogbookEntryItem, SessionItem, StateKind, TranscriptTurnItem,
};
use crate::source::{SourceCmd, SourceEvent};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::collections::BTreeMap;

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
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Quit,
    LoadDetail(String),
    LoadLogbook(String),
    None,
}

impl Action {
    pub fn into_source_cmd(self) -> Option<SourceCmd> {
        match self {
            Self::LoadDetail(sid) => Some(SourceCmd::LoadDetail(sid)),
            Self::LoadLogbook(date) => Some(SourceCmd::LoadLogbook(date)),
            Self::Quit | Self::None => None,
        }
    }
}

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
    pub mode: InputMode,
    pub connected: bool,
    pub now: i64,
    pub tz_offset_secs: Option<i32>,
    pub home_dir: Option<String>,
    pub should_quit: bool,
    /// `stale_minutes` from the config (spec §1), for the Watch summary.
    pub stale_minutes: u64,
    /// The selected session's last reply as its transcript has it (Watch).
    pub preview: Option<Preview>,
    /// What each load was for: the session and its `last_reply_at` then.
    preview_seen: Option<ReplyKey>,
    preview_asked: Option<ReplyKey>,
    detail_asked: Option<ReplyKey>,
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
            logbook_range: Vec::new(),
            logbook_selected: 0,
            logbook_filter: String::new(),
            logbook_path: String::new(),
            logbook_days: 30,
            logbook_after: 60,
            mode: InputMode::Normal,
            connected: false,
            now,
            tz_offset_secs,
            home_dir: std::env::var("HOME").ok(),
            should_quit: false,
            stale_minutes: 15,
            preview: None,
            preview_seen: None,
            preview_asked: None,
            detail_asked: None,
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

    /// The footer of `s`'s last reply, only when the transcript's last reply
    /// is the one the session list shows (same `last_reply_at`).
    pub fn preview_footer(&self, s: &SessionItem) -> Option<String> {
        let p = self.preview.as_ref()?;
        if p.sid != s.sid || p.at.is_none() || p.at != s.last_reply_at {
            return None;
        }
        p.footer.clone()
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
                self.logbook_date = date;
                self.logbook_entries = entries;
                self.logbook_range = range;
                self.logbook_path = path;
                self.logbook_days = days_kept;
                self.logbook_after = after_min;
                self.clamp_selections();
            }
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
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> Vec<Action> {
        if key.modifiers.contains(KeyModifiers::CONTROL) && matches!(key.code, KeyCode::Char('c')) {
            self.should_quit = true;
            return vec![Action::Quit];
        }

        if self.mode == InputMode::Filter {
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
            return vec![];
        }

        match key.code {
            KeyCode::Char('q') => {
                self.should_quit = true;
                return vec![Action::Quit];
            }
            KeyCode::Char('1') => {
                self.tab = Tab::Watch;
                self.open_sid = None;
                return vec![];
            }
            KeyCode::Char('2') => {
                self.tab = Tab::Logbook;
                self.open_sid = None;
                return vec![Action::LoadLogbook(self.logbook_date.clone())];
            }
            KeyCode::Char('3') => {
                self.tab = Tab::Signals;
                self.open_sid = None;
                return vec![];
            }
            KeyCode::Char('4') => {
                self.tab = Tab::Settings;
                self.open_sid = None;
                return vec![];
            }
            _ => {}
        }

        match self.tab {
            Tab::Watch => self.handle_watch_key(key),
            Tab::Logbook => self.handle_logbook_key(key),
            Tab::Signals | Tab::Settings => vec![],
        }
    }

    fn handle_watch_key(&mut self, key: KeyEvent) -> Vec<Action> {
        if self.open_sid.is_some() {
            match key.code {
                KeyCode::Esc => {
                    self.open_sid = None;
                    self.detail_scroll = 0;
                }
                // The transcript scrolls by turn, up to the first one loaded.
                KeyCode::Up | KeyCode::Char('k') => {
                    if self.detail_scroll < self.detail_turns.len() {
                        self.detail_scroll += 1;
                    }
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    self.detail_scroll = self.detail_scroll.saturating_sub(1);
                }
                KeyCode::Char('l') => {
                    self.tab = Tab::Logbook;
                    self.open_sid = None;
                    return vec![Action::LoadLogbook(self.logbook_date.clone())];
                }
                _ => {}
            }
            return vec![];
        }

        let len = self.visible_watch_rows().len();
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                if self.selected_watch > 0 {
                    self.selected_watch -= 1;
                }
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if len > 0 && self.selected_watch + 1 < len {
                    self.selected_watch += 1;
                }
            }
            KeyCode::Char('g') => {
                self.group_by = match self.group_by {
                    GroupBy::State => GroupBy::Folder,
                    GroupBy::Folder => GroupBy::State,
                };
                self.selected_watch = 0;
            }
            KeyCode::Char('/') => {
                self.mode = InputMode::Filter;
            }
            KeyCode::Char('o') | KeyCode::Enter => {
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
                    return vec![Action::LoadDetail(sid)];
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
                return vec![Action::LoadLogbook(self.logbook_date.clone())];
            }
            KeyCode::Right | KeyCode::Char('l') => {
                if self.logbook_date < self.today_date {
                    self.logbook_date = shift_ymd(&self.logbook_date, 1);
                    self.logbook_selected = 0;
                    return vec![Action::LoadLogbook(self.logbook_date.clone())];
                }
            }
            KeyCode::Char('/') => {
                self.mode = InputMode::Filter;
            }
            _ => {}
        }
        vec![]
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

    fn sample_state() -> AppState {
        let mut st = AppState::new(1_764_847_920, Some(0));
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
                    since: Some(1_764_847_920 - 180),
                    stale: false,
                    muted: false,
                    started_at: None,
                    logbook_due_at: None,
                    terminal_label: None,
                    terminal_program: None,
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
                },
            ],
            signals: SignalsItem {
                paused_until: None,
                quiet_until: None,
                sent_today: 7,
                daily_max: 20,
                channels: vec![ChannelItem {
                    id: "desktop".into(),
                    label: "Mac".into(),
                    on: true,
                }],
                slack_connected: false,
                slack_channel: None,
            },
            problems: vec![],
        };
        st
    }

    #[test]
    fn filter_mode_captures_q_and_digits_instead_of_commands() {
        let mut st = sample_state();
        st.handle_key(key(KeyCode::Char('/')));
        assert_eq!(st.mode, InputMode::Filter);

        // 'q' and '2' must type into the filter box, NOT quit or switch tabs!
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
        assert_eq!(acts, vec![Action::LoadDetail("b41a0000".into())]);
        assert_eq!(st.open_sid.as_deref(), Some("b41a0000"));

        st.handle_key(key(KeyCode::Esc));
        assert_eq!(st.open_sid, None);

        st.handle_key(key(KeyCode::Char('g')));
        assert_eq!(st.group_by, GroupBy::Folder);
        assert_eq!(st.visible_watch_rows()[0].folder, "billing");

        let today = st.today_date.clone();
        let acts = st.handle_key(key(KeyCode::Char('2')));
        assert_eq!(st.tab, Tab::Logbook);
        assert_eq!(acts, vec![Action::LoadLogbook(today.clone())]);

        let prev = shift_ymd(&today, -1);
        let acts = st.handle_key(key(KeyCode::Left));
        assert_eq!(st.logbook_date, prev);
        assert_eq!(acts, vec![Action::LoadLogbook(prev)]);

        let acts = st.handle_key(key(KeyCode::Right));
        assert_eq!(st.logbook_date, today);
        assert_eq!(acts, vec![Action::LoadLogbook(today)]);

        let _ = LogbookEntryItem {
            sid: "x".into(),
            folder: "x".into(),
            cwd: ".".into(),
            mission: "m".into(),
            state: StateKind::Done,
            reason: "ended".into(),
            next: None,
            started_at: None,
            ended_at: 0,
            resume_cmd: "cd '.' && claude -r x".into(),
            summary: None,
            summary_model: None,
        };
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
        assert_eq!(acts, vec![Action::LoadDetail(sid.clone())]);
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
