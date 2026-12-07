use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::Color;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use wk_tui::model::{
    AppData, ChannelItem, HistorySegmentItem, LogbookDayItem, LogbookEntryItem, LogbookSummaryItem,
    PermissionItem, PingStepItem, SessionItem, SignalsItem, StateKind, TranscriptTurnItem,
};
use wk_tui::source::{LiveSource, SourceEvent};
use wk_tui::state::{AppState, Tab};
use wk_tui::tokens::{self, ColorMode};
use wk_tui::{buffer_to_string, render_to_buffer};

const NOW: i64 = 1_796_394_728; // Fri 2026-12-04 14:32:08 UTC (the design day)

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
        permission: if reason == "permission" {
            Some(PermissionItem {
                tool: "Bash".into(),
                input: "npm run migrate".into(),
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
            slack_connected: true,
            slack_channel: Some("#claude-pings".into()),
        },
        problems: Vec::new(),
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
    st.logbook_path = "~/.claude/watchkeeper/logbook/2026-12-04.md".into();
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
            date: "2026-11-21".into(),
            entries: 0,
            done: 0,
            open: 0,
        },
        LogbookDayItem {
            date: "2026-11-22".into(),
            entries: 0,
            done: 0,
            open: 0,
        },
        LogbookDayItem {
            date: "2026-11-23".into(),
            entries: 2,
            done: 2,
            open: 0,
        },
        LogbookDayItem {
            date: "2026-11-24".into(),
            entries: 3,
            done: 2,
            open: 1,
        },
        LogbookDayItem {
            date: "2026-11-25".into(),
            entries: 1,
            done: 1,
            open: 0,
        },
        LogbookDayItem {
            date: "2026-11-26".into(),
            entries: 4,
            done: 3,
            open: 1,
        },
        LogbookDayItem {
            date: "2026-11-27".into(),
            entries: 2,
            done: 2,
            open: 0,
        },
        LogbookDayItem {
            date: "2026-11-28".into(),
            entries: 0,
            done: 0,
            open: 0,
        },
        LogbookDayItem {
            date: "2026-11-29".into(),
            entries: 1,
            done: 1,
            open: 0,
        },
        LogbookDayItem {
            date: "2026-11-30".into(),
            entries: 3,
            done: 3,
            open: 0,
        },
        LogbookDayItem {
            date: "2026-12-01".into(),
            entries: 5,
            done: 4,
            open: 1,
        },
        LogbookDayItem {
            date: "2026-12-02".into(),
            entries: 2,
            done: 2,
            open: 0,
        },
        LogbookDayItem {
            date: "2026-12-03".into(),
            entries: 3,
            done: 2,
            open: 1,
        },
        LogbookDayItem {
            date: "2026-12-04".into(),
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

    let empty = AppState::new(NOW, Some(0));
    check_golden("empty-164x34", &empty, 164, 34);
}

#[test]
fn color_modes_respect_no_color_and_ansi256_tokens() {
    let st = design_state();

    // NoColor -> zero non-Reset colors anywhere in the buffer.
    let nc_buf = render_to_buffer(&st, 164, 34, ColorMode::NoColor);
    for y in 0..nc_buf.area.height {
        for x in 0..nc_buf.area.width {
            let cell = nc_buf.cell((x, y)).unwrap();
            assert_eq!(cell.fg, Color::Reset, "fg at ({x},{y})");
            assert_eq!(cell.bg, Color::Reset, "bg at ({x},{y})");
        }
    }

    // Ansi256 -> only Indexed or Reset (never Rgb), and distinct contrast tokens.
    let a_buf = render_to_buffer(&st, 164, 34, ColorMode::Ansi256);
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

/// The live half (a real agent on `agent.sock`) is
/// `crates/watchkeeper/tests/tui_live_cli.rs`, under the fail-closed guard.
#[test]
fn live_source_falls_back_to_files() {
    // A per-test temp dir, and a planted transcript the session file points at:
    // the recorded path is a real file, so the loader never lists the
    // developer's own `~/.claude/projects` to look for one.
    let dir = std::env::temp_dir().join(format!(
        "wk-tui-offline-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let wk = dir.join("wk");
    std::fs::create_dir_all(wk.join("sessions")).unwrap();
    std::fs::write(wk.join("config"), "notify=desktop\n").unwrap();
    let transcript = dir.join("s-live.jsonl");
    std::fs::write(
        &transcript,
        concat!(
            r#"{"type":"user","timestamp":"2026-12-04T14:12:00Z","message":{"content":"check the socket"}}"#,
            "\n",
            r#"{"type":"assistant","timestamp":"2026-12-04T14:22:08Z","message":{"content":[{"type":"text","text":"Planted reply from the temp transcript?"}]}}"#,
            "\n"
        ),
    )
    .unwrap();
    std::fs::write(
        wk.join("sessions/s-live.json"),
        serde_json::json!({
            "session_id": "s-live",
            "cwd": "/home/u/app",
            "state": "needs-you",
            "reason": "question",
            "mission": "live socket check",
            "updated_at": NOW - 600,
            "turn_ended_at": NOW - 600,
            "started_at": NOW - 1200,
            "transcript_path": transcript.display().to_string()
        })
        .to_string(),
    )
    .unwrap();

    // No agent running: LiveSource loads the session straight from the files.
    let (tx, rx) = mpsc::channel();
    let live = LiveSource::start(wk.clone(), tx.clone());
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut got_file_session = None;
    while Instant::now() < deadline {
        if let Ok(SourceEvent::Snapshot(data)) = rx.recv_timeout(Duration::from_millis(100)) {
            if let Some(s) = data.sessions.into_iter().find(|s| s.sid == "s-live") {
                got_file_session = Some(s);
                break;
            }
        }
    }
    let s = got_file_session.expect("LiveSource must load from files without agent");
    // The reply comes from the planted file, so the recorded path was used.
    assert_eq!(
        s.last_reply.as_deref(),
        Some("Planted reply from the temp transcript?")
    );
    drop(live);

    let _ = std::fs::remove_dir_all(&dir);
}

fn screen_text(state: &AppState, width: u16, height: u16) -> String {
    buffer_to_string(&render_to_buffer(
        state,
        width,
        height,
        ColorMode::TrueColor,
    ))
}

#[test]
fn logbook_fixture_uses_the_design_day() {
    let mut st = design_state();
    st.tab = Tab::Logbook;
    let text = screen_text(&st, 164, 34);
    assert!(text.contains("◀ Thu 3 Dec"), "{text}");
    assert!(text.contains("Fri 4 Dec · today"), "{text}");
    assert!(text.contains("logbook/2026-12-04.md"), "{text}");
}

/// `docs/design/tokens.json` → `terminal.color.<name>.hex`, as a TrueColor cell colour.
fn design_rgb(name: &str) -> Color {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/tokens.json");
    let json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let hex = json["terminal"]["color"][name]["hex"]
        .as_str()
        .unwrap_or_else(|| panic!("no terminal.color.{name}.hex in tokens.json"));
    let v = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap();
    Color::Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// The first cell of `needle` on screen, by cell column (one cell per char).
fn find_cell(buf: &ratatui::buffer::Buffer, needle: &str) -> (u16, u16) {
    for y in 0..buf.area.height {
        let row: Vec<String> = (0..buf.area.width)
            .map(|x| buf.cell((x, y)).unwrap().symbol().to_string())
            .collect();
        let line: String = row.concat();
        if let Some(byte) = line.find(needle) {
            let mut col = 0usize;
            let mut acc = 0usize;
            for (i, sym) in row.iter().enumerate() {
                if acc >= byte {
                    col = i;
                    break;
                }
                acc += sym.len();
            }
            return (col as u16, y);
        }
    }
    panic!("{needle:?} not on screen");
}

fn fg_at(buf: &ratatui::buffer::Buffer, needle: &str) -> Color {
    let (x, y) = find_cell(buf, needle);
    buf.cell((x, y)).unwrap().fg
}

fn bg_at(buf: &ratatui::buffer::Buffer, needle: &str) -> Color {
    let (x, y) = find_cell(buf, needle);
    buf.cell((x, y)).unwrap().bg
}

#[test]
fn truecolor_cells_use_the_design_palette() {
    let st = design_state();
    let buf = render_to_buffer(&st, 164, 34, ColorMode::TrueColor);

    // Bars and background.
    assert_eq!(bg_at(&buf, " watchkeeper"), design_rgb("tab_bar"));
    assert_eq!(fg_at(&buf, "watchkeeper"), design_rgb("accent"));
    assert_eq!(bg_at(&buf, "1 Watch"), design_rgb("accent"));
    assert_eq!(fg_at(&buf, "1 Watch"), design_rgb("background"));
    assert_eq!(fg_at(&buf, "2 Logbook"), design_rgb("text_muted"));
    assert_eq!(buf.cell((0, 20)).unwrap().bg, design_rgb("background"));
    let last = buf.area.height - 1;
    assert_eq!(buf.cell((0, last)).unwrap().bg, design_rgb("bar"));

    // Table header band: inverse text.
    assert_eq!(bg_at(&buf, "STATE"), design_rgb("text"));
    assert_eq!(fg_at(&buf, "STATE"), design_rgb("background"));

    // The selected row and its marker.
    assert_eq!(fg_at(&buf, "▶"), design_rgb("accent"));
    assert_eq!(bg_at(&buf, "▶"), design_rgb("selection"));
    assert_eq!(bg_at(&buf, "update API reference"), design_rgb("selection"));
    assert_eq!(bg_at(&buf, "upgrade Stripe SDK"), design_rgb("background"));

    // State words, the stale age, the group rule.
    assert_eq!(fg_at(&buf, "▲ NEEDS YOU"), design_rgb("needs_you"));
    assert_eq!(fg_at(&buf, "■ BLOCKED"), design_rgb("blocked"));
    assert_eq!(fg_at(&buf, "✓ DONE"), design_rgb("done"));
    assert_eq!(fg_at(&buf, "○ IDLE"), design_rgb("idle"));
    assert_eq!(fg_at(&buf, "● WORKING"), design_rgb("working"));
    assert_eq!(fg_at(&buf, "~41m"), design_rgb("stale"));
    assert_eq!(fg_at(&buf, "permission?"), design_rgb("needs_you"));
    assert_eq!(fg_at(&buf, "╌"), design_rgb("border"));

    // Session screen: the split state-history bar.
    let mut detail = design_state();
    detail.open_sid = Some(detail.data.sessions[0].sid.clone());
    detail.detail_sid = detail.data.sessions[0].sid.clone();
    let dbuf = render_to_buffer(&detail, 164, 34, ColorMode::TrueColor);
    let (x, y) = find_cell(&dbuf, "█");
    assert_eq!(dbuf.cell((x, y)).unwrap().fg, design_rgb("working"));
    let mut xe = x;
    while dbuf.cell((xe + 1, y)).unwrap().symbol() == "█" {
        xe += 1;
    }
    assert_eq!(dbuf.cell((xe, y)).unwrap().fg, design_rgb("needs_you"));
    assert_eq!(fg_at(&dbuf, "┌"), design_rgb("border"));
}
