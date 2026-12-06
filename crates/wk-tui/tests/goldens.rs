use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::Color;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use wk_tui::model::{
    load_settings_from_files, AppData, ChannelItem, DataFolderItem, DataStatsItem, DoctorCheckItem,
    HistorySegmentItem, LogbookDayItem, LogbookEntryItem, LogbookSummaryItem, PermissionItem,
    PingStepItem, ScheduledItem, SentItem, SessionItem, SettingItem, SignalsItem, StateKind,
    TranscriptTurnItem,
};
use wk_tui::source::{LiveSource, SourceCmd, SourceEvent};
use wk_tui::state::{AppState, InputMode, Tab};
use wk_tui::tokens::{self, ColorMode};
use wk_tui::{buffer_to_string, render_to_buffer};

const NOW: i64 = 1_764_858_728; // 2025-12-04 14:32:08 UTC

#[allow(clippy::too_many_arguments)]
fn session(
    sid: &str,
    short: &str,
    folder: &str,
    state: StateKind,
    reason: &str,
    mission: &str,
    next: Option<&str>,
    wait_min: i64,
    stale: bool,
) -> SessionItem {
    SessionItem {
        sid: sid.into(),
        short: Some(short.into()),
        folder: folder.into(),
        cwd: format!("/Users/you/code/{folder}"),
        group: state.group(),
        state,
        reason: reason.into(),
        mission: mission.into(),
        next: next.map(str::to_string),
        since: Some(NOW - wait_min * 60),
        stale,
        muted: false,
        started_at: Some(NOW - 34 * 60),
        logbook_due_at: if state == StateKind::Idle {
            Some(NOW + 12 * 60)
        } else {
            None
        },
        terminal_label: if folder == "docs" {
            Some("iTerm2 tab 3".into())
        } else {
            None
        },
        terminal_program: Some("iTerm2".into()),
        attach_cmd: Some(format!("claude attach {short}")),
        resume_cmd: format!("cd '/Users/you/code/{folder}' && claude -r {sid}"),
        can_reply: false,
        can_answer: false,
        permission: if reason == "permission" {
            Some(PermissionItem {
                tool: "Bash".into(),
                input: "npm run migrate".into(),
                always_rule: None,
                rule_file: None,
            })
        } else {
            None
        },
        last_reply: None,
        last_reply_at: None,
        question: None,
        ping_steps: Vec::new(),
        ping_next: None,
    }
}

fn design_state() -> AppState {
    let mut s1 = session(
        "7c2e91f0-4b1d-4e8a-9c3f-2d61b0a7e5c4",
        "7c2e",
        "docs",
        StateKind::NeedsYou,
        "question",
        "update API reference",
        Some("approve the new endpoint table"),
        12,
        false,
    );
    s1.question =
        Some("Should I mark the old ones deprecated, or remove them from the reference?".into());
    s1.last_reply = Some(
        "I've regenerated the endpoint table from openapi.yaml. Two endpoints changed shape, /v2/invoices and /v2/refunds.\nShould I mark the old ones deprecated, or remove them from the reference?".into(),
    );
    s1.last_reply_at = Some(NOW - 12 * 60);
    s1.ping_steps = vec![
        PingStepItem {
            level: 1,
            minutes: 10,
            due: NOW - 2 * 60,
            channels: vec!["desktop".into(), "slack".into()],
            sent_at: Some(NOW - 2 * 60),
        },
        PingStepItem {
            level: 2,
            minutes: 30,
            due: NOW + 18 * 60,
            channels: vec!["desktop".into(), "slack".into()],
            sent_at: None,
        },
        PingStepItem {
            level: 3,
            minutes: 90,
            due: NOW + 78 * 60,
            channels: vec!["desktop".into(), "slack".into(), "focus".into()],
            sent_at: None,
        },
    ];

    let mut s2 = session(
        "b41a0000-0000-4000-8000-000000000001",
        "b41a",
        "billing",
        StateKind::NeedsYou,
        "permission",
        "upgrade Stripe SDK",
        Some("Bash(npm run migrate)"),
        3,
        false,
    );
    s2.ping_steps = vec![PingStepItem {
        level: 1,
        minutes: 10,
        due: NOW + 7 * 60,
        channels: vec!["desktop".into()],
        sent_at: None,
    }];

    let mut s3 = session(
        "0d9f0000-0000-4000-8000-000000000002",
        "0d9f",
        "infra",
        StateKind::Blocked,
        "blocked",
        "nightly backup job",
        Some("needs S3 write access"),
        41,
        true,
    );
    s3.ping_steps = vec![
        PingStepItem {
            level: 1,
            minutes: 10,
            due: NOW - 31 * 60,
            channels: vec!["desktop".into()],
            sent_at: Some(NOW - 31 * 60),
        },
        PingStepItem {
            level: 2,
            minutes: 30,
            due: NOW - 11 * 60,
            channels: vec!["desktop".into()],
            sent_at: Some(NOW - 11 * 60),
        },
        PingStepItem {
            level: 3,
            minutes: 90,
            due: NOW + 49 * 60,
            channels: vec!["desktop".into()],
            sent_at: None,
        },
    ];

    let s4 = session(
        "a5e30000-0000-4000-8000-000000000003",
        "a5e3",
        "web-app",
        StateKind::Done,
        "done",
        "fix login redirect",
        Some("open the PR"),
        20,
        true,
    );
    let s5 = session(
        "3b770000-0000-4000-8000-000000000004",
        "3b77",
        "site",
        StateKind::Done,
        "done",
        "pricing page copy",
        Some("review wording on mobile"),
        65,
        true,
    );
    let s6 = session(
        "e8120000-0000-4000-8000-000000000005",
        "e812",
        "data-pipeline",
        StateKind::Idle,
        "idle",
        "null date parsing",
        Some("rerun backfill tomorrow"),
        48,
        true,
    );
    let s7 = session(
        "6f1c0000-0000-4000-8000-000000000006",
        "6f1c",
        "api",
        StateKind::Working,
        "working",
        "flaky reconnect test",
        Some("watch 20 test runs"),
        6,
        false,
    );
    let s8 = session(
        "91c00000-0000-4000-8000-000000000007",
        "91c0",
        "mobile",
        StateKind::Working,
        "working",
        "offline sync queue",
        None,
        2,
        false,
    );

    let mut st = AppState::new(NOW, Some(0));
    st.home_dir = Some("/Users/you".into());
    st.is_mac = true;
    st.data = AppData {
        sessions: vec![s1, s2, s3, s4, s5, s6, s7, s8],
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
            slack_mode: "webhook".into(),
            slack_connected: true,
            slack_channel: Some("#claude-pings".into()),
            last_test_at: Some(NOW - 330 * 60),
            scheduled: vec![
                ScheduledItem {
                    at: NOW + 7 * 60,
                    sid: "b41a".into(),
                    folder: "billing".into(),
                    kind: "ping".into(),
                    level: 1,
                    minutes: 10,
                    why: "permission prompt".into(),
                },
                ScheduledItem {
                    at: NOW + 12 * 60,
                    sid: "e812".into(),
                    folder: "data-pipeline".into(),
                    kind: "logbook".into(),
                    level: 0,
                    minutes: 60,
                    why: "idle 60m".into(),
                },
            ],
            sent: vec![
                SentItem {
                    at: NOW - 2 * 60,
                    sid: Some("7c2e".into()),
                    folder: Some("docs".into()),
                    state: Some("needs-you".into()),
                    wait: Some(600),
                    channels: vec!["desktop".into(), "slack".into()],
                    answered_at: None,
                    is_test: false,
                },
                SentItem {
                    at: NOW - 330 * 60,
                    sid: None,
                    folder: None,
                    state: None,
                    wait: None,
                    channels: vec!["desktop".into(), "slack".into()],
                    answered_at: None,
                    is_test: true,
                },
            ],
            quiet_catchup: Vec::new(),
        },
        problems: Vec::new(),
    };
    st.settings = vec![
        SettingItem {
            key: "stale_minutes".into(),
            value: "15".into(),
            default: "15".into(),
            group: "watch".into(),
            description: "mark a session stale after this many minutes".into(),
            changed: false,
        },
        SettingItem {
            key: "enforce_footer".into(),
            value: "0".into(),
            default: "0".into(),
            group: "watch".into(),
            description: "1 = if Claude forgets the status line, ask once".into(),
            changed: false,
        },
        SettingItem {
            key: "notify".into(),
            value: "desktop,slack".into(),
            default: "desktop".into(),
            group: "signals".into(),
            description: "desktop, slack, desktop,slack, or none".into(),
            changed: true,
        },
        SettingItem {
            key: "notify_after".into(),
            value: "10".into(),
            default: "10".into(),
            group: "signals".into(),
            description: "minutes a session waits before the first ping".into(),
            changed: false,
        },
        SettingItem {
            key: "quiet_hours".into(),
            value: "22-8".into(),
            default: "".into(),
            group: "signals".into(),
            description: "no pings from 22:00 to 08:00".into(),
            changed: true,
        },
        SettingItem {
            key: "logbook_summary".into(),
            value: "ai".into(),
            default: "basic".into(),
            group: "logbook".into(),
            description: "Haiku writes a 4-line summary (uses your plan)".into(),
            changed: true,
        },
    ];
    st.settings_selected = 3; // notify_after
    st.quiet_hours = "22-8".into();
    st.doctor_checked_at = Some(NOW - 60);
    st.doctor_checks = vec![
        DoctorCheckItem {
            id: "claude".into(),
            ok: true,
            level: "ok".into(),
            title: "Claude Code lists sessions".into(),
            detail: "claude agents".into(),
            fix_command: None,
        },
        DoctorCheckItem {
            id: "plugin".into(),
            ok: true,
            level: "ok".into(),
            title: "plugin watchkeeper".into(),
            detail: "6 hooks".into(),
            fix_command: None,
        },
        DoctorCheckItem {
            id: "app".into(),
            ok: true,
            level: "ok".into(),
            title: "Watchkeeper.app is installed".into(),
            detail: "~/Applications/Watchkeeper.app".into(),
            fix_command: None,
        },
    ];
    st.data_stats = DataStatsItem {
        folders: vec![
            DataFolderItem {
                name: "sessions".into(),
                files: 8,
                bytes: 4096,
            },
            DataFolderItem {
                name: "logbook".into(),
                files: 23,
                bytes: 24576,
            },
        ],
        total_bytes: 28672,
    };
    st.detail_history = vec![
        HistorySegmentItem {
            state: StateKind::Working,
            from: NOW - 34 * 60,
            to: Some(NOW - 12 * 60),
        },
        HistorySegmentItem {
            state: StateKind::NeedsYou,
            from: NOW - 12 * 60,
            to: None,
        },
    ];
    st.detail_turns = vec![
        TranscriptTurnItem {
            role: "user".into(),
            text: "update the API reference for the v2 billing endpoints".into(),
            at: Some(NOW - 34 * 60),
        },
        TranscriptTurnItem {
            role: "assistant".into(),
            text: "I've regenerated the endpoint table from openapi.yaml. Two endpoints changed shape, /v2/invoices and /v2/refunds. Should I mark the old ones deprecated, or remove them from the reference?".into(),
            at: Some(NOW - 12 * 60),
        },
    ];
    st.logbook_path = "~/.claude/watchkeeper/logbook/2025-12-04.md".into();
    st.logbook_entries = vec![
        LogbookEntryItem {
            sid: "6f1c2a9e".into(),
            folder: "api".into(),
            cwd: "/Users/you/code/api".into(),
            mission: "fix flaky test".into(),
            state: StateKind::Done,
            reason: "ended".into(),
            next: Some("open the PR".into()),
            started_at: Some(NOW - 327 * 60),
            ended_at: NOW - 232 * 60,
            resume_cmd: "cd '/Users/you/code/api' && claude -r 6f1c2a9e".into(),
            summary: Some(LogbookSummaryItem {
                goal: "make the reconnect test stop failing on CI".into(),
                done: "found a race in the retry timer, added a fake clock".into(),
                next: "open the PR".into(),
                blocked: "nothing".into(),
            }),
            summary_model: Some("Haiku".into()),
        },
        LogbookEntryItem {
            sid: "1f9d03ac".into(),
            folder: "infra".into(),
            cwd: "/Users/you/code/infra".into(),
            mission: "terraform plan for staging".into(),
            state: StateKind::Done,
            reason: "ended".into(),
            next: Some("apply in prod window".into()),
            started_at: Some(NOW - 312 * 60),
            ended_at: NOW - 202 * 60,
            resume_cmd: "cd '/Users/you/code/infra' && claude -r 1f9d03ac".into(),
            summary: None,
            summary_model: None,
        },
    ];
    st.logbook_range = vec![
        LogbookDayItem {
            date: "2025-11-21".into(),
            entries: 0,
            done: 0,
            open: 0,
        },
        LogbookDayItem {
            date: "2025-11-22".into(),
            entries: 0,
            done: 0,
            open: 0,
        },
        LogbookDayItem {
            date: "2025-11-23".into(),
            entries: 2,
            done: 2,
            open: 0,
        },
        LogbookDayItem {
            date: "2025-11-24".into(),
            entries: 3,
            done: 2,
            open: 1,
        },
        LogbookDayItem {
            date: "2025-11-25".into(),
            entries: 1,
            done: 1,
            open: 0,
        },
        LogbookDayItem {
            date: "2025-11-26".into(),
            entries: 4,
            done: 3,
            open: 1,
        },
        LogbookDayItem {
            date: "2025-11-27".into(),
            entries: 2,
            done: 2,
            open: 0,
        },
        LogbookDayItem {
            date: "2025-11-28".into(),
            entries: 0,
            done: 0,
            open: 0,
        },
        LogbookDayItem {
            date: "2025-11-29".into(),
            entries: 1,
            done: 1,
            open: 0,
        },
        LogbookDayItem {
            date: "2025-11-30".into(),
            entries: 3,
            done: 3,
            open: 0,
        },
        LogbookDayItem {
            date: "2025-12-01".into(),
            entries: 5,
            done: 4,
            open: 1,
        },
        LogbookDayItem {
            date: "2025-12-02".into(),
            entries: 2,
            done: 2,
            open: 0,
        },
        LogbookDayItem {
            date: "2025-12-03".into(),
            entries: 3,
            done: 2,
            open: 1,
        },
        LogbookDayItem {
            date: "2025-12-04".into(),
            entries: 6,
            done: 4,
            open: 2,
        },
    ];
    st
}

fn check_golden(name: &str, state: &AppState, width: u16, height: u16) {
    let buf = render_to_buffer(state, width, height, ColorMode::TrueColor);
    let actual = buffer_to_string(&buf);

    let lower = actual.to_ascii_lowercase();
    for forbidden in [
        "r  reply",
        "reply >",
        "allow once",
        "always allow",
        "deny and say",
    ] {
        assert!(
            !lower.contains(forbidden),
            "{name} must not expose pre-M9 string '{forbidden}':\n{actual}"
        );
    }

    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/goldens")
        .join(format!("{name}.txt"));
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &actual).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path).unwrap_or_else(|_| {
        panic!(
            "missing golden {} (run with UPDATE_GOLDENS=1)",
            path.display()
        )
    });
    assert_eq!(actual, expected, "golden mismatch for {name}");
}

#[test]
fn goldens_match_all_screens_and_widths() {
    let watch = design_state();
    check_golden("01-watch-164x34", &watch, 164, 34);
    check_golden("08-compact-80x24", &watch, 80, 24);
    check_golden("08-narrow-60x18", &watch, 60, 18);

    let mut detail = design_state();
    detail.open_sid = Some(detail.data.sessions[0].sid.clone());
    detail.detail_sid = detail.data.sessions[0].sid.clone();
    check_golden("02-session-164x34", &detail, 164, 34);

    let mut logbook = design_state();
    logbook.tab = Tab::Logbook;
    check_golden("05-logbook-164x34", &logbook, 164, 34);

    let mut palette = design_state();
    palette.mode = InputMode::Palette;
    check_golden("04-palette-164x34", &palette, 164, 34);

    let mut help = design_state();
    help.mode = InputMode::Help;
    check_golden("help-164x34", &help, 164, 34);

    let mut signals = design_state();
    signals.tab = Tab::Signals;
    check_golden("06-signals-164x34", &signals, 164, 34);

    let mut settings = design_state();
    settings.tab = Tab::Settings;
    settings.mode = InputMode::ValueEdit;
    settings.edit_draft = "10".into();
    check_golden("07-settings-164x34", &settings, 164, 34);

    let empty = AppState::new(NOW, Some(0));
    check_golden("empty-164x34", &empty, 164, 34);
}

fn check_reply_golden(name: &str, state: &AppState, width: u16, height: u16) {
    let buf = render_to_buffer(state, width, height, ColorMode::TrueColor);
    let actual = buffer_to_string(&buf);
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/goldens")
        .join(format!("{name}.txt"));
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &actual).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path).unwrap_or_else(|_| {
        panic!(
            "missing golden {} (run with UPDATE_GOLDENS=1)",
            path.display()
        )
    });
    assert_eq!(actual, expected, "golden mismatch for {name}");
}

#[test]
fn goldens_m9_reply_and_permission() {
    let mut detail = design_state();
    detail.data.sessions[0].can_reply = true;
    detail.open_sid = Some(detail.data.sessions[0].sid.clone());
    detail.detail_sid = detail.data.sessions[0].sid.clone();
    detail.mode = InputMode::Reply;
    detail.reply_draft = "Mark them deprecated and keep them for one release.".into();
    check_reply_golden("02-session-reply-164x34", &detail, 164, 34);

    let mut perm = design_state();
    perm.selected_watch = 1;
    perm.data.sessions[1].can_reply = true;
    perm.data.sessions[1].can_answer = true;
    if let Some(ref mut p) = perm.data.sessions[1].permission {
        p.always_rule = Some("Bash(npm run migrate:*)".into());
        p.rule_file = Some(".claude/settings.local.json".into());
    }
    perm.permission_sid = Some(perm.data.sessions[1].sid.clone());
    perm.mode = InputMode::Permission;
    check_reply_golden("03-permission-164x34", &perm, 164, 34);
}

#[test]
fn color_modes_respect_no_color_and_ansi256_tokens() {
    let mut palette = design_state();
    palette.mode = InputMode::Palette;
    let mut signals = design_state();
    signals.tab = Tab::Signals;
    let mut settings = design_state();
    settings.tab = Tab::Settings;

    for st in [&design_state(), &palette, &signals, &settings] {
        // NoColor -> zero non-Reset colors anywhere in the buffer.
        let nc_buf = render_to_buffer(st, 164, 34, ColorMode::NoColor);
        for y in 0..nc_buf.area.height {
            for x in 0..nc_buf.area.width {
                let cell = nc_buf.cell((x, y)).unwrap();
                assert_eq!(cell.fg, Color::Reset, "fg at ({x},{y})");
                assert_eq!(cell.bg, Color::Reset, "bg at ({x},{y})");
            }
        }

        // Ansi256 -> only Indexed or Reset (never Rgb).
        let a_buf = render_to_buffer(st, 164, 34, ColorMode::Ansi256);
        for y in 0..a_buf.area.height {
            for x in 0..a_buf.area.width {
                let cell = a_buf.cell((x, y)).unwrap();
                assert!(
                    !matches!(cell.fg, Color::Rgb(_, _, _)),
                    "fg rgb at ({x},{y})"
                );
                assert!(
                    !matches!(cell.bg, Color::Rgb(_, _, _)),
                    "bg rgb at ({x},{y})"
                );
            }
        }
    }
    let st = design_state();
    assert_ne!(
        tokens::color::BACKGROUND.ansi256,
        tokens::color::TAB_BAR.ansi256
    );
    assert_ne!(
        tokens::color::TAB_BAR.ansi256,
        tokens::color::SURFACE.ansi256
    );
    assert_ne!(
        tokens::color::SURFACE.ansi256,
        tokens::color::SELECTION.ansi256
    );
    assert_ne!(
        tokens::color::BORDER_FAINT.ansi256,
        tokens::color::BORDER.ansi256
    );

    // TrueColor -> emits Rgb matching tokens.json.
    let tc_buf = render_to_buffer(&st, 164, 34, ColorMode::TrueColor);
    assert_eq!(
        tc_buf.cell((0, 0)).unwrap().bg,
        tokens::color::TAB_BAR.to_ratatui(ColorMode::TrueColor)
    );
    assert_eq!(
        tokens::detect_color_mode(&|k| (k == "NO_COLOR").then(|| "1".into())),
        ColorMode::NoColor
    );
    assert_eq!(
        tokens::detect_color_mode(&|k| (k == "COLORTERM").then(|| "truecolor".into())),
        ColorMode::TrueColor
    );
    assert_eq!(tokens::detect_color_mode(&|_| None), ColorMode::Ansi256);
}

#[test]
fn ctrl_c_quits_from_any_mode() {
    let mut st = design_state();
    st.handle_key(KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE));
    st.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    assert!(st.should_quit);
}

struct KillChild(Child);
impl Drop for KillChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn live_source_reads_agent_socket_and_falls_back_to_files() {
    let dir = PathBuf::from(format!("/tmp/wk-tui-live-{}-{}", std::process::id(), NOW));
    let _ = std::fs::remove_dir_all(&dir);
    let wk = dir.join("wk");
    std::fs::create_dir_all(wk.join("sessions")).unwrap();
    std::fs::write(wk.join("config"), "notify=desktop\n").unwrap();
    std::fs::write(
        wk.join("sessions/s-live.json"),
        serde_json::json!({
            "session_id": "s-live",
            "cwd": "/Users/you/code/app",
            "state": "needs-you",
            "reason": "question",
            "mission": "live socket check",
            "updated_at": NOW - 600,
            "turn_ended_at": NOW - 600,
            "started_at": NOW - 1200,
            "transcript_path": "/dev/null"
        })
        .to_string(),
    )
    .unwrap();

    // 1. No agent running -> LiveSource loads session directly from files and executes actions offline.
    let (tx, rx) = mpsc::channel();
    let live = LiveSource::start(wk.clone(), tx.clone());
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut got_file_session = false;
    while Instant::now() < deadline {
        if let Ok(SourceEvent::Snapshot(data)) = rx.recv_timeout(Duration::from_millis(100)) {
            if data.sessions.iter().any(|s| s.sid == "s-live") {
                got_file_session = true;
                break;
            }
        }
    }
    assert!(
        got_file_session,
        "LiveSource must load from files without agent"
    );
    live.send(SourceCmd::ToggleMute {
        sid: "s-live".into(),
        on: true,
    });
    live.send(SourceCmd::TogglePause { pause: true });
    live.send(SourceCmd::ConfigSet {
        key: "notify_after".into(),
        value: "15".into(),
    });
    let mut muted = false;
    let mut paused = false;
    let mut saved_15 = false;
    let act_wait = Instant::now() + Duration::from_secs(3);
    while Instant::now() < act_wait && !(muted && paused && saved_15) {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(SourceEvent::Snapshot(data)) => {
                muted |= data.sessions.iter().any(|s| s.sid == "s-live" && s.muted);
                paused |= data.signals.paused_until.is_some();
            }
            Ok(SourceEvent::Settings(list)) => {
                saved_15 |= list
                    .iter()
                    .any(|s| s.key == "notify_after" && s.value == "15");
            }
            _ => {}
        }
    }
    assert!(
        muted && paused && saved_15,
        "offline LiveSource actions must update files & snapshot (muted={muted}, paused={paused}, saved_15={saved_15})"
    );
    assert_eq!(
        load_settings_from_files(&wk)
            .into_iter()
            .find(|s| s.key == "notify_after")
            .unwrap()
            .value,
        "15"
    );
    live.send(SourceCmd::ConfigReset {
        key: "notify_after".into(),
    });
    drop(live);

    // 2. If watchkeeper binary exists in target/, verify live agent.sock subscription too.
    let bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/watchkeeper");
    if bin.is_file() {
        let fake_bin = dir.join("bin");
        std::fs::create_dir_all(&fake_bin).unwrap();
        let fake_claude = fake_bin.join("claude");
        std::fs::write(&fake_claude, "#!/bin/sh\nprintf '[]\\n'\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&fake_claude, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let child = Command::new(&bin)
            .arg("agent")
            .env("WATCHKEEPER_DIR", &wk)
            .env("WATCHKEEPER_NOW", NOW.to_string())
            .env("WATCHKEEPER_CLAUDE", &fake_claude)
            .env("WATCHKEEPER_SECRET_BACKEND", "file")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let _guard = KillChild(child);
        let sock = wk_core::client::sock_path(&wk);
        let sock_wait = Instant::now() + Duration::from_secs(5);
        while Instant::now() < sock_wait && !sock.exists() {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(sock.exists(), "agent.sock did not appear");
        let (tx2, rx2) = mpsc::channel();
        let _live2 = LiveSource::start(wk.clone(), tx2);
        let mut connected = false;
        let conn_wait = Instant::now() + Duration::from_secs(3);
        while Instant::now() < conn_wait {
            if let Ok(SourceEvent::Connected(true)) = rx2.recv_timeout(Duration::from_millis(100)) {
                connected = true;
                break;
            }
        }
        assert!(connected, "LiveSource must connect when agent.sock is up");
    }

    let _ = std::fs::remove_dir_all(&dir);
}
