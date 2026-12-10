use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::Color;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use wk_tui::model::{
    load_settings_from_files, AppData, DoctorCheckItem, HistorySegmentItem, LogbookDayItem,
    LogbookEntryItem, LogbookSummaryItem, PermissionItem, PingStepItem, SessionItem, SignalsItem,
    StateKind, ToolCallItem, TranscriptTurnItem,
};
use wk_tui::source::{LiveSource, SourceCmd, SourceEvent};
use wk_tui::state::{Action, AppState, InputMode, Preview, Tab};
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
            Some("iTerm2 · tab 3".into())
        } else {
            None
        },
        terminal_program: Some("iTerm2".into()),
        jump: Some("iterm2".into()),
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
        // The design's missions are status-line ones, what Slack gets.
        status_mission: (!mission.is_empty() && mission != "—").then(|| mission.to_string()),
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
    st.config_path = "/Users/you/.claude/watchkeeper/config".into();
    st.config_exists = true;
    st.is_mac = true;
    st.connected = true;
    st.data = AppData {
        sessions: vec![s1, s2, s3, s4, s5, s6, s7, s8],
        signals: design_signals(),
        problems: Vec::new(),
    };
    st.settings = design_settings();
    st.settings_selected = st
        .settings
        .iter()
        .position(|s| s.key == "notify_after")
        .unwrap();
    let (checked_at, checks) = design_doctor();
    st.doctor_checked_at = Some(checked_at);
    st.doctor_checks = checks;
    st.data_stats = wk_tui::model::parse_data_stats(&serde_json::json!({
        "folders": [
            {"name": "sessions", "files": 8, "bytes": 4096},
            {"name": "events", "files": 3, "bytes": 2048},
            {"name": "logbook", "files": 46, "bytes": 24576},
            {"name": "state", "files": 2, "bytes": 512},
        ],
        "total_bytes": 31232,
    }));
    // Counted from the logbook's day files, not sent by the agent.
    st.data_stats.days_logged = 23;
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
    st.detail_sid = st.data.sessions[0].sid.clone();
    st.detail_turns = design_transcript();
    // The Watch detail box's footer: the last reply, read for the selection.
    st.preview = Some(Preview {
        sid: st.data.sessions[0].sid.clone(),
        at: st.data.sessions[0].last_reply_at,
        footer: design_transcript().last().unwrap().footer.clone(),
    });
    st.logbook_path = "~/.claude/watchkeeper/logbook/2026-12-04.md".into();
    st.logbook_entries = design_logbook();
    st.today_entries = design_logbook();
    // The agent's check: the selected entry can resume in a new tab.
    st.apply_source(SourceEvent::NewTabCheck {
        sid: st.logbook_entries[0].sid.clone(),
        ok: true,
    });
    // Entries per day, 21 Nov .. 4 Dec: the template's bar heights.
    let counts = [0, 0, 4, 6, 3, 7, 5, 0, 1, 6, 8, 5, 7, 6];
    st.logbook_range = counts
        .iter()
        .enumerate()
        .map(|(i, &n)| LogbookDayItem {
            date: wk_tui::model::shift_ymd("2026-12-04", i as i64 - 13),
            entries: n,
            done: n,
            open: 0,
        })
        .collect();
    st
}

/// `tui/06`'s signals in the snapshot's shape (§3), read by the TUI's parser.
/// `sent` is oldest first, as the agent lists it.
fn design_signals() -> SignalsItem {
    let ping = |hh, mm, sid: &str, folder: &str, state: &str, wait: i64| {
        serde_json::json!({"at": at(hh, mm), "sid": sid, "folder": folder, "state": state,
            "wait": wait, "channels": ["desktop", "slack"], "answered_at": null,
            "is_test": false})
    };
    let mut mobile = ping(
        12,
        31,
        "91c00000-0000-4000-8000-000000000007",
        "mobile",
        "blocked",
        600,
    );
    mobile["answered_at"] = at(12, 40).into();
    wk_tui::model::parse_signals(&serde_json::json!({
        "paused_until": null, "quiet_until": null, "sent_today": 7, "daily_max": 20,
        "channels": [{"id": "desktop", "label": "Mac", "on": true},
                     {"id": "slack", "label": "Slack", "on": true}],
        "slack": {"mode": "webhook", "connected": true, "stored_in": "keychain",
                  "channel_name": "#claude-pings"},
        "last_test_at": at(9, 2),
        "scheduled": [
            {"at": at(14, 39), "sid": "b41a0000-0000-4000-8000-000000000001", "folder": "billing",
             "kind": "ping", "level": 1, "minutes": 10, "why": "permission"},
            {"at": at(14, 44), "sid": "e8120000-0000-4000-8000-000000000005",
             "folder": "data-pipeline", "kind": "logbook", "level": 0, "minutes": 60, "why": "idle"},
            {"at": at(14, 50), "sid": "7c2e91f0-4b1d-4e8a-9c3f-2d61b0a7e5c4", "folder": "docs",
             "kind": "ping", "level": 2, "minutes": 30, "why": "question"},
            {"at": at(15, 21), "sid": "0d9f0000-0000-4000-8000-000000000002", "folder": "infra",
             "kind": "ping", "level": 3, "minutes": 90, "why": "blocked"},
        ],
        "sent": [
            {"at": at(9, 2), "sid": null, "folder": null, "state": null, "wait": null,
             "channels": ["desktop", "slack"], "answered_at": null, "is_test": true},
            ping(11, 8, "c0de0000-0000-4000-8000-000000000008", "web-dashboard", "needs-you", 600),
            ping(11, 28, "c0de0000-0000-4000-8000-000000000008", "web-dashboard", "needs-you", 1800),
            mobile,
            ping(14, 1, "0d9f0000-0000-4000-8000-000000000002", "infra", "blocked", 600),
            ping(14, 21, "0d9f0000-0000-4000-8000-000000000002", "infra", "blocked", 1800),
            ping(14, 30, "7c2e91f0-4b1d-4e8a-9c3f-2d61b0a7e5c4", "docs", "needs-you", 600),
        ],
        "quiet_catchup": [],
    }))
}

/// `tui/07`'s 12 settings with the design's config, in `config_list`'s shape:
/// default, group and description come from the registry, as the agent's.
fn design_settings() -> Vec<wk_tui::model::SettingItem> {
    let values = [
        ("stale_minutes", "15"),
        ("enforce_footer", "0"),
        ("notify", "desktop,slack"),
        ("notify_after", "10"),
        ("notify_repeat", "30,90"),
        ("notify_done", "0"),
        ("notify_detail", "mission"),
        ("notify_daily_max", "20"),
        ("quiet_hours", "22-8"),
        ("logbook_after", "60"),
        ("logbook_days", "30"),
        ("logbook_summary", "ai"),
    ];
    let settings: Vec<serde_json::Value> = values
        .iter()
        .map(|(key, value)| {
            let st = wk_core::settings::find(key).unwrap();
            serde_json::json!({"key": key, "value": value, "default": st.default,
                "group": st.group, "description": wk_core::settings::describe(st, value),
                "changed": *value != st.default})
        })
        .collect();
    wk_tui::model::parse_config_list(&serde_json::json!({ "settings": settings }))
}

/// `tui/07`'s 7 checks in the `doctor` answer's shape.
fn design_doctor() -> (i64, Vec<DoctorCheckItem>) {
    let ok = |id: &str, title: &str, detail: &str| serde_json::json!({"id": id, "ok": true, "level": "ok", "title": title, "detail": detail});
    wk_tui::model::parse_doctor(&serde_json::json!({
        "checked_at": at(14, 31),
        "checks": [
            ok("claude", "Claude Code lists sessions", "claude agents"),
            ok("jq", "jq", "/opt/homebrew/bin/jq"),
            ok("plugin", "plugin watchkeeper 0.2.0", "6 hooks"),
            ok("menu_bar", "menu bar", "SwiftBar is running"),
            ok("desktop", "Mac notifications", "allowed"),
            ok("slack", "Slack link", "in Keychain"),
            {"id": "before_install", "ok": false, "level": "info",
             "title": "2 sessions started before install",
             "detail": "they show up fully after a restart, or resume them with claude -r"},
        ],
    }))
}

/// Today at `hh:mm` (the fixture clock is UTC, offset 0).
fn at(hh: i64, mm: i64) -> i64 {
    NOW - (NOW % 86_400) + hh * 3600 + mm * 60
}

fn tool(name: &str, input: &str) -> ToolCallItem {
    ToolCallItem {
        name: name.into(),
        input: input.into(),
        ..ToolCallItem::default()
    }
}

fn turn(role: &str, at: i64, text: &str) -> TranscriptTurnItem {
    TranscriptTurnItem {
        role: role.into(),
        text: text.into(),
        at: Some(at),
        ..TranscriptTurnItem::default()
    }
}

/// The `docs` transcript of `tui/02`: 10 turns, the last 6 on screen.
fn design_transcript() -> Vec<TranscriptTurnItem> {
    let d = "/Users/you/code/docs";
    let mut read = turn("assistant", at(13, 58), "");
    read.tools = vec![
        tool("Read", &format!("{d}/openapi.yaml")),
        tool("Read", &format!("{d}/docs/reference/billing.md")),
    ];
    let mut grep = turn("assistant", at(14, 4), "");
    grep.tools = vec![ToolCallItem {
        path: Some(format!("{d}/docs/")),
        matches: Some(23),
        ..tool("Grep", "/v2/")
    }];
    let mut edit = turn("assistant", at(14, 6), "");
    edit.tools = vec![ToolCallItem {
        added: Some(84),
        removed: Some(31),
        ..tool("Edit", &format!("{d}/docs/reference/billing.md"))
    }];
    let mut bash = turn("assistant", at(14, 12), "");
    bash.tools = vec![ToolCallItem {
        note: Some("built in 9.2s".into()),
        ..tool("Bash", "npm run docs:build")
    }];
    // Written when the session list says the last reply was (14:20:08).
    let mut reply = turn(
        "assistant",
        NOW - 12 * 60,
        "I've regenerated the endpoint table from openapi.yaml. Two endpoints changed shape, /v2/invoices and /v2/refunds. Should I mark the old ones deprecated, or remove them from the reference?",
    );
    reply.footer = Some(
        "⟦mission: update API reference⟧ ⟦state: needs-you⟧ ⟦next: approve the new endpoint table⟧"
            .into(),
    );
    // Every reply so far carries the footer (tui/02: "✓ in every reply so far").
    let replied = |text: &str, next: &str| TranscriptTurnItem {
        footer: Some(format!(
            "⟦mission: update API reference⟧ ⟦state: done⟧ ⟦next: {next}⟧"
        )),
        ..turn("assistant", at(13, 58), text)
    };
    vec![
        turn("user", at(13, 58), "check the docs build first"),
        replied("The docs build passes.", "update the reference"),
        turn("user", at(13, 58), "good, keep the old URLs"),
        replied("Noted.", "update the reference"),
        turn(
            "user",
            at(13, 58),
            "update the API reference for the v2 billing endpoints",
        ),
        read,
        grep,
        edit,
        bash,
        reply,
    ]
}

#[allow(clippy::too_many_arguments)]
fn entry(
    sid: &str,
    folder: &str,
    mission: &str,
    state: StateKind,
    reason: &str,
    from: (i64, i64),
    to: (i64, i64),
    next: &str,
) -> LogbookEntryItem {
    let cwd = format!("/Users/you/code/{folder}");
    LogbookEntryItem {
        sid: sid.into(),
        folder: folder.into(),
        resume_cmd: format!("cd '{cwd}' && claude -r {sid}"),
        cwd,
        mission: mission.into(),
        state,
        reason: reason.into(),
        next: Some(next.into()),
        started_at: Some(at(from.0, from.1)),
        ended_at: at(to.0, to.1),
        summary: None,
        summary_model: None,
    }
}

/// The 6 entries of `tui/05`.
fn design_logbook() -> Vec<LogbookEntryItem> {
    let mut api = entry(
        "6f1c2a9e-3d4b-4c5e-8f60-7a1b2c3d4e5f",
        "api",
        "fix flaky test",
        StateKind::Done,
        "ended",
        (9, 5),
        (10, 40),
        "open the PR",
    );
    api.summary = Some(LogbookSummaryItem {
        goal: "make the reconnect test stop failing on CI".into(),
        done: "found a race in the retry timer, added a fake clock".into(),
        next: "open the PR".into(),
        blocked: "nothing".into(),
    });
    api.summary_model = Some("Haiku".into());
    vec![
        api,
        // The infra session ended at 11:10 and was resumed since: it is
        // the live blocked infra session of `tui/01`, so the palette's
        // "closed today" leaves it out, as `tui/04` does.
        entry(
            "0d9f0000-0000-4000-8000-000000000002",
            "infra",
            "terraform plan for staging",
            StateKind::Done,
            "ended",
            (9, 20),
            (11, 10),
            "apply in the prod window",
        ),
        entry(
            "d02b7e69-c4a1-4853-8e0f-5b2a9c6d1e37",
            "web-dashboard",
            "login redirect loop",
            StateKind::NeedsYou,
            "idle",
            (10, 15),
            (12, 2),
            "confirm the fix",
        ),
        entry(
            "5c61f8a3-7d2e-49b0-a3c5-0e8f4b19d6a2",
            "docs-site",
            "changelog for 0.3",
            StateKind::Done,
            "ended",
            (11, 30),
            (13, 27),
            "publish the changelog",
        ),
        entry(
            "e93a17d4-2b60-4c85-9f1d-7a3e5c8b0d64",
            "mobile",
            "push token refresh",
            StateKind::Blocked,
            "idle",
            (12, 10),
            (13, 30),
            "needs the APNs key",
        ),
        entry(
            "a4e8c5b1-30d9-4f67-b2a8-91e5d7c03f48",
            "billing",
            "stripe webhook retries",
            StateKind::Done,
            "ended",
            (13, 15),
            (14, 26),
            "watch the retry queue",
        ),
    ]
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
    check_golden("02-session-80x24", &detail, 80, 24);

    let mut logbook = design_state();
    logbook.tab = Tab::Logbook;
    check_golden("05-logbook-164x34", &logbook, 164, 34);

    let mut palette = design_state();
    palette.mode = InputMode::Palette;
    check_golden("04-palette-164x34", &palette, 164, 34);

    let mut help = design_state();
    help.mode = InputMode::Help;
    check_golden("help-164x34", &help, 164, 34);
    // M12: the screens M7 added, at the smallest compact size.
    check_golden("help-80x24", &help, 80, 24);

    let mut signals = design_state();
    signals.tab = Tab::Signals;
    check_golden("06-signals-164x34", &signals, 164, 34);
    check_golden("06-signals-80x24", &signals, 80, 24);

    let mut settings = design_state();
    settings.tab = Tab::Settings;
    settings.mode = InputMode::ValueEdit;
    settings.edit_draft = "10".into();
    check_golden("07-settings-164x34", &settings, 164, 34);
    settings.mode = InputMode::Normal;
    check_golden("07-settings-80x24", &settings, 80, 24);

    let empty = AppState::new(NOW, Some(0));
    check_golden("empty-164x34", &empty, 164, 34);
}

#[test]
fn color_modes_respect_no_color_and_ansi256_tokens() {
    let mut palette = design_state();
    palette.mode = InputMode::Palette;
    let mut signals = design_state();
    signals.tab = Tab::Signals;
    let mut settings = design_state();
    settings.tab = Tab::Settings;
    let mut help = design_state();
    help.mode = InputMode::Help;

    for st in [&design_state(), &palette, &signals, &settings, &help] {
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
    // Native plan Part A item 8: dialogs (tui/03 draws border_faint on
    // surface), tabs and the selected row keep their contrast in ansi256.
    let c = |t: tokens::ColorToken| t.ansi256;
    use tokens::color::{BACKGROUND, BORDER, BORDER_FAINT, SELECTION, SURFACE, TAB_BAR};
    for (a, b, what) in [
        (BACKGROUND, SURFACE, "background/surface"),
        (BACKGROUND, TAB_BAR, "background/tab_bar"),
        (SURFACE, TAB_BAR, "surface/tab_bar"),
        (SELECTION, BORDER_FAINT, "selection/border_faint"),
        (SURFACE, BORDER_FAINT, "surface/border_faint"),
        (BORDER, BORDER_FAINT, "border/border_faint"),
    ] {
        assert_ne!(c(a), c(b), "{what} share an ansi256 value");
    }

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
            r#"{"type":"assistant","timestamp":"2026-12-04T14:22:08Z","message":{"content":[{"type":"text","text":"Planted reply from the temp transcript?\n⟦mission: live socket check⟧ ⟦state: needs-you⟧ ⟦next: answer it⟧"}]}}"#,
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

    // No agent running: LiveSource loads the session straight from the files
    // and runs the actions on them.
    let (tx, rx) = mpsc::channel();
    let live = LiveSource::start_with_check(wk.clone(), tx.clone(), file_link_check);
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

    // The Watch preview reads only the last reply: its time and footer.
    let (at, footer) = wk_tui::source::load_preview(&wk, "s-live");
    assert_eq!(at, s.last_reply_at);
    assert_eq!(
        footer.as_deref(),
        Some("⟦mission: live socket check⟧ ⟦state: needs-you⟧ ⟦next: answer it⟧")
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// RF-1: the webhook link check these tests pass: the secret file only,
/// with a runner that refuses to start a process.
fn file_link_check(root: &Path) -> Option<bool> {
    let no_process = |_: &wk_core::proc::Spec, _| -> Result<Vec<u8>, wk_core::proc::RunError> {
        panic!("a test started a process")
    };
    wk_core::notify::slack_link_known(&no_process, root, false)
}

/// RF-1: these tests, and the watchkeeper crate's, link the library without
/// `cfg(test)`, so the real link check (`security` on a Mac) is live there.
/// None of them may reach it: no test file calls the entry points that use
/// it, only the `_with_check` ones.
#[test]
fn no_test_reaches_the_real_link_check() {
    let real = [
        format!("LiveSource::{}(", "start"),
        format!("{}(", "load_from_files"),
        format!("{}(", "render_once_for_perf"),
        format!("::{}", "real_link_check"),
    ];
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut seen = 0;
    for dir in [
        crates.join("wk-tui/tests"),
        crates.join("watchkeeper/tests"),
    ] {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            seen += 1;
            let text = std::fs::read_to_string(&path).unwrap();
            for r in &real {
                assert!(!text.contains(r.as_str()), "{} calls {r}", path.display());
            }
        }
    }
    assert!(seen > 2, "the scan found no test files");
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
fn a_blocked_summary_is_dim_only_when_nothing_blocks() {
    let mut st = design_state();
    st.tab = Tab::Logbook;
    let buf = render_to_buffer(&st, 164, 34, ColorMode::TrueColor);
    assert_eq!(fg_at(&buf, "nothing"), design_rgb("text_dim"));

    st.logbook_entries[0].summary.as_mut().unwrap().blocked = "waiting on CI access".into();
    let buf = render_to_buffer(&st, 164, 34, ColorMode::TrueColor);
    assert_eq!(fg_at(&buf, "waiting on CI access"), design_rgb("text"));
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

#[test]
fn parses_detailed_transcript_turns() {
    let v = serde_json::json!({"turns": [
        {"role": "assistant", "text": "", "at": 5, "tools": [
            {"name": "Edit", "input": "/w/a.md", "added": 84, "removed": 31},
            {"name": "Grep", "input": "/v2/", "path": "/w/docs/", "matches": 23},
            {"name": "Bash", "input": "npm test", "error": true}
        ]},
        {"role": "assistant", "text": "Done?", "at": 6, "footer": "⟦state: done⟧"}
    ]});
    let t = wk_tui::model::parse_transcript_tail(&v);
    assert_eq!(t.len(), 2);
    assert_eq!(t[0].tools.len(), 3);
    assert_eq!(
        t[0].tools[0],
        ToolCallItem {
            name: "Edit".into(),
            input: "/w/a.md".into(),
            added: Some(84),
            removed: Some(31),
            ..ToolCallItem::default()
        }
    );
    assert_eq!(t[0].tools[1].path.as_deref(), Some("/w/docs/"));
    assert_eq!(t[0].tools[1].matches, Some(23));
    assert!(t[0].tools[2].error);
    assert_eq!(t[1].footer.as_deref(), Some("⟦state: done⟧"));
    assert!(t[1].tools.is_empty());
}

/// Column of `needle` on screen row `y` (one cell per char).
fn col_on_row(text: &str, y: usize, needle: &str) -> Option<usize> {
    let line = text.lines().nth(y)?;
    let byte = line.find(needle)?;
    Some(line[..byte].chars().count())
}

#[test]
fn watch_screen_follows_the_template() {
    let text = screen_text(&design_state(), 164, 34);
    // The template grid: 2ch 13ch 6ch 14ch 1fr 1fr 22ch 5ch, 2ch apart.
    for (label, col) in [
        ("STATE", 7),
        ("AGE", 22),
        ("FOLDER", 30),
        ("MISSION", 46),
        ("NEXT", 89),
        ("PINGS", 132),
        ("ID", 156),
    ] {
        assert_eq!(col_on_row(&text, 2, label), Some(col), "{label}\n{text}");
    }
    for needle in [
        "~ 4 stale hasn't changed for 15m+",
        "group: state ▾   filter: all",
        "✓10m · 30m at 14:50",
        "✓10m ✓30m · 1h 30m at",
        "~/code/docs · 7c2e91f0 · started 13:58 · iTerm2 · tab 3",
        "state   ▲ needs you · asked a question 12m ago",
        "pings   ✓ 10m sent 14:30 → Mac, Slack · 30m at 14:50 · 1h 30m at 15:50 · replying cancels them",
        "── last reply ──",
        "⟦mission: update API reference⟧ ⟦state: needs-you⟧ ⟦next: approve the new endpoint table⟧",
        " o  open session",
    ] {
        assert!(text.contains(needle), "{needle:?} missing:\n{text}");
    }
    // The detail box follows the table after one blank row.
    let table_end = text
        .lines()
        .position(|l| l.contains("offline sync queue"))
        .unwrap();
    assert_eq!(text.lines().nth(table_end + 1), Some(""));
    assert!(text
        .lines()
        .nth(table_end + 2)
        .unwrap()
        .contains("┌ docs · update API reference"));
}

#[test]
fn compact_screen_follows_the_template() {
    let text = screen_text(&design_state(), 80, 24);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(
        lines[0],
        "watchkeeper  ▲2 ■1 ✓2 ○1 ●2 ~4             Mac+Slack  14:32"
    );
    // The mission column stays at the template's column 24, even when an
    // age (`~1h 5m`) widens the age column.
    assert_eq!(col_on_row(&text, 2, "update API reference"), Some(24));
    assert!(lines[1].starts_with("────"));
    // One line per session; the next step under the ones that wait.
    for needle in [
        "▶▲ 12m    docs          update API reference",
        "          → approve the new endpoint table",
        " ▲ 3m     billing       permission? upgrade Stripe SDK",
        " ■ ~41m   infra         nightly backup job",
        " ✓ ~1h 5m site          pricing page copy",
        " ○ ~48m   data-pipeline null date parsing",
        " ● 6m     api           flaky reconnect test",
        "pings ✓10m · 30m at 14:50 · 1h 30m at 15:50",
    ] {
        assert!(lines.contains(&needle), "{needle:?} missing:\n{text}");
    }
    let last = lines
        .iter()
        .position(|l| l.contains("offline sync queue"))
        .unwrap();
    assert_eq!(lines[last + 1], "");
    assert!(lines[last + 2].starts_with("─ docs ───"), "{text}");
    assert!(lines[last + 3].starts_with("Should I mark the old ones deprecated"));
    // tui/08's chips, less `r reply` (M9).
    assert_eq!(
        lines[23],
        " ↵  jump   o  open   n  next   :  cmds   q  quit"
    );
}

fn session_state() -> AppState {
    let mut st = design_state();
    st.open_sid = Some(st.data.sessions[0].sid.clone());
    st.detail_sid = st.data.sessions[0].sid.clone();
    st
}

/// The line on screen that holds `needle`, and the column it starts at.
fn line_with<'a>(text: &'a str, needle: &str) -> (usize, &'a str, usize) {
    let (y, line) = text
        .lines()
        .enumerate()
        .find(|(_, l)| l.contains(needle))
        .unwrap_or_else(|| panic!("{needle:?} missing:\n{text}"));
    (y, line, col_on_row(text, y, needle).unwrap())
}

#[test]
fn session_screen_follows_the_template() {
    let text = screen_text(&session_state(), 164, 34);
    let lines: Vec<&str> = text.lines().collect();

    // Breadcrumb, then one blank row, then the boxes.
    assert!(
        lines[1].starts_with("  ‹ Watch  /  docs · update API reference"),
        "{text}"
    );
    assert!(
        lines[1].ends_with("▲ NEEDS YOU · asked a question 12m ago"),
        "{text}"
    );
    assert_eq!(lines[1].chars().count(), 162);
    assert_eq!(lines[2], "");
    assert_eq!(col_on_row(&text, 3, "┌ transcript ─"), Some(2));
    assert_eq!(col_on_row(&text, 3, "┌ session ─"), Some(105));
    assert!(lines[3].contains("─ last 6 turns of 10 ┐"), "{text}");

    // The transcript: the current exchange, tool rows and the footer line.
    assert_eq!(
        col_on_row(&text, 4, "··· 4 earlier turns · k to scroll up"),
        Some(4)
    );
    // A blank row between the hint and the first turn.
    let row5: Vec<char> = lines[5].chars().collect();
    assert_eq!((row5[2], row5[102]), ('│', '│'), "{text}");
    assert!(row5[3..102].iter().all(|c| *c == ' '), "{text}");
    for (needle, col) in [
        ("13:58  you     update the API reference for the v2 billing endpoints", 4),
        ("13:58  claude  ● Read  openapi.yaml", 4),
        ("● Read  docs/reference/billing.md", 19),
        ("14:04          ● Grep  \"/v2/\" in docs/", 4),
        ("23 matches", 54),
        ("14:06          ● Edit  docs/reference/billing.md  +84 −31", 4),
        ("14:12          ● Bash  npm run docs:build", 4),
        ("✓ built in 9.2s", 54),
        ("14:20  claude  I've regenerated the endpoint table from openapi.yaml. Two endpoints changed", 4),
        ("shape, /v2/invoices and /v2/refunds. Should I mark the old ones deprecated, or", 19),
        ("⟦mission: update API reference⟧ ⟦state: needs-you⟧ ⟦next: approve the new endpoint", 19),
        ("table⟧", 19),
    ] {
        assert_eq!(line_with(&text, needle).2, col, "{needle:?}\n{text}");
    }
    assert_eq!(line_with(&text, "13:58  you").0, 6);

    // The sidebar boxes, one blank row apart, sized to what they hold.
    for (needle, col) in [
        ("folder    ~/code/docs", 107),
        ("session   7c2e91f0-4b1d-4e8a-9c3f-2d61b0a7e5c4", 107),
        ("terminal  iTerm2 · tab 3", 107),
        ("started   13:58 · 34m ago", 107),
        ("footer    ✓ in every reply so far", 107),
        ("13:58  ● working     22m", 107),
        ("14:20  ▲ needs you   12m ← now", 107),
        ("✓  10m    14:30  sent to Mac, Slack", 107),
        ("·  1h 30m 15:50  reminder", 107),
        ("replying cancels the rest", 107),
        ("attach   claude attach 7c2e", 107),
        ("resume   cd ~/code/docs && claude -r 7c2e91f0…", 107),
        ("logbook  entry when it ends or sits idle 1h", 107),
    ] {
        assert_eq!(line_with(&text, needle).2, col, "{needle:?}\n{text}");
    }
    let (y, _, _) = line_with(&text, "footer    ✓");
    assert!(lines[y + 1].contains("└"));
    let gap: String = lines[y + 2].chars().skip(105).collect();
    assert!(gap.trim().is_empty(), "{text}");
    assert!(lines[y + 3].contains("┌ state history ─"));

    // Rule 10: the folder form, never a full path.
    assert!(!text.contains("/Users/"), "full path on screen:\n{text}");
}

#[test]
fn session_transcript_scrolls_up_by_turn() {
    let mut st = session_state();
    st.detail_scroll = 2;
    let text = screen_text(&st, 164, 34);
    assert!(text.contains("─ turns 3–10 of 10 ┐"), "{text}");
    assert!(
        text.contains("··· 2 earlier turns · k to scroll up"),
        "{text}"
    );
    assert!(
        text.contains("13:58  you     good, keep the old URLs"),
        "{text}"
    );

    st.detail_scroll = 4;
    let text = screen_text(&st, 164, 34);
    assert!(!text.contains("earlier turn"), "{text}");
    assert!(
        text.contains("13:58  you     check the docs build first"),
        "{text}"
    );
}

#[test]
fn session_screen_fits_80_columns() {
    let text = screen_text(&session_state(), 80, 24);
    assert!(text.contains("‹ Watch  /  docs"), "{text}");
    assert!(text.contains("┌ transcript"), "{text}");
    assert!(text.contains("┌ session"), "{text}");
    assert!(!text.contains("/Users/"), "full path on screen:\n{text}");
    // Too short for all four boxes: pick it up later wins over state history.
    // Its commands, wrapped into the 10 columns left beside the copy keys,
    // don't fit, so the labels show with their copy keys.
    assert!(text.contains("┌ pick it up later"), "{text}");
    assert!(text.contains("│ attach            a copy │"), "{text}");
    assert!(text.contains("│ resume            y copy │"), "{text}");
    assert!(!text.contains("state history"), "{text}");
    // Values that don't fit end in …, never cut silently.
    let (_, started, _) = line_with(&text, "started   ");
    assert!(
        started
            .trim_end()
            .trim_end_matches('│')
            .trim_end()
            .ends_with('…'),
        "{text}"
    );

    // Wide but short: the gaps go first, so all four boxes still fit...
    let text = screen_text(&session_state(), 164, 28);
    assert!(text.contains("┌ state history"), "{text}");
    assert!(
        text.contains("logbook  entry when it ends or sits idle 1h"),
        "{text}"
    );
    // ...and shorter still, state history goes before pick it up later.
    let text = screen_text(&session_state(), 164, 24);
    assert!(text.contains("┌ pick it up later"), "{text}");
    assert!(
        text.contains("logbook  entry when it ends or sits idle 1h"),
        "{text}"
    );
    assert!(!text.contains("state history"), "{text}");
}

#[test]
fn folders_outside_home_show_no_full_path() {
    let mut st = design_state();
    st.home_dir = Some("/nowhere".into());
    let watch = screen_text(&st, 164, 34);
    assert!(watch.contains("…/docs · 7c2e91f0"), "{watch}");
    st.open_sid = Some(st.data.sessions[0].sid.clone());
    st.detail_sid = st.data.sessions[0].sid.clone();
    let session = screen_text(&st, 164, 34);
    assert!(session.contains("folder    …/docs"), "{session}");
    assert!(
        session.contains("resume   cd …/docs && claude -r"),
        "{session}"
    );
    for text in [watch, session] {
        assert!(!text.contains("/Users/"), "full path on screen:\n{text}");
    }
}

/// The attach and resume commands show whole (wrapped onto more rows), or
/// not at all: never a command cut short.
fn assert_whole_commands_or_none(text: &str) {
    let rows: Vec<Vec<char>> = text.lines().map(|l| l.chars().collect()).collect();
    // Columns `a..b` of a row, as text (box edges and padding trimmed).
    let cut = |r: &[char], a: usize, b: usize| -> String {
        let s: String = r.iter().skip(a).take(b.saturating_sub(a)).collect();
        s.trim_end().trim_end_matches('│').trim().to_string()
    };
    for (label, whole, key) in [
        ("attach   ", "claude attach 7c2e", "a copy"),
        (
            "resume   ",
            "cd ~/code/docs && claude -r 7c2e91f0…",
            "y copy",
        ),
    ] {
        // Inside the sidebar box: its edge and one column of padding.
        let want: Vec<char> = format!("│ {label}").chars().collect();
        let found = rows.iter().enumerate().find_map(|(y, r)| {
            (0..r.len())
                .find(|&x| r[x..].starts_with(&want))
                .map(|x| (y, x + 2))
        });
        let Some((y, col)) = found else { continue };
        let start = col + want.len() - 2;
        // The copy key ends the first row, at the box's right edge.
        let first = cut(&rows[y], start, usize::MAX);
        let first = first
            .strip_suffix(key)
            .unwrap_or_else(|| panic!("{label}: no `{key}` at the end of {first:?}\n{text}"))
            .trim()
            .to_string();
        // The value's rows: the label row, then rows with a blank label
        // column and something in the value column.
        let mut parts = vec![first];
        for r in &rows[y + 1..] {
            let blank_label = cut(r, col, start).is_empty();
            let value = cut(r, start, usize::MAX);
            if !blank_label || value.is_empty() {
                break;
            }
            parts.push(value);
        }
        let joined = parts.join(" ");
        let joined = joined.trim();
        assert!(
            joined.is_empty() || joined == whole,
            "{label}: {joined:?} is neither whole nor empty\n{text}"
        );
    }
}

#[test]
fn pickup_commands_show_whole_or_not_at_all() {
    let st = session_state();
    let text = screen_text(&st, 80, 24);
    assert!(text.contains("┌ pick it up later"), "{text}");
    assert_whole_commands_or_none(&text);
    // Wrapped under its label, beside the copy key.
    let text = screen_text(&st, 100, 34);
    assert!(text.contains("7c2e91f0…"), "{text}");
    assert_whole_commands_or_none(&text);
    for (w, h) in [(80, 16), (80, 12), (100, 20), (164, 34), (164, 20)] {
        assert_whole_commands_or_none(&screen_text(&st, w, h));
    }
}

#[test]
fn tool_rows_show_no_full_path() {
    let mut st = session_state();
    let mut t = turn("assistant", at(14, 25), "");
    t.tools = vec![
        tool("Read", "/Users/you/code/docs/guide/intro.md"),
        tool("Read", "/Users/you/notes/todo.md"),
        tool("Read", "/etc/hosts"),
        ToolCallItem {
            path: Some("/opt/shared/specs".into()),
            ..tool("Grep", "v2")
        },
    ];
    st.detail_turns.push(t);
    let text = screen_text(&st, 164, 34);
    assert!(text.contains("● Read  guide/intro.md"), "{text}");
    assert!(text.contains("● Read  ~/notes/todo.md"), "{text}");
    assert!(text.contains("● Read  …/hosts"), "{text}");
    assert!(text.contains("● Grep  \"v2\" in …/specs"), "{text}");
    for full in ["/etc/", "/opt/", "/Users/"] {
        assert!(!text.contains(full), "full path on screen:\n{text}");
    }
}

#[test]
fn tool_rows_show_relative_paths_as_written() {
    let mut st = session_state();
    let mut t = turn("assistant", at(14, 25), "");
    t.tools = vec![
        ToolCallItem {
            path: Some("src/lib".into()),
            ..tool("Grep", "v2")
        },
        ToolCallItem {
            path: Some(".".into()),
            ..tool("Glob", "*.md")
        },
    ];
    st.detail_turns.push(t);
    let text = screen_text(&st, 164, 34);
    assert!(text.contains("● Grep  \"v2\" in src/lib"), "{text}");
    assert!(text.contains("● Glob  *.md in ."), "{text}");
    assert!(!text.contains("…/lib"), "{text}");
}

#[test]
fn logbook_screen_follows_the_template() {
    let mut st = design_state();
    st.tab = Tab::Logbook;
    let text = screen_text(&st, 164, 34);
    let lines: Vec<&str> = text.lines().collect();

    // Day bar: 3ch apart; the search hint with the configured days.
    assert!(
        lines[1].starts_with("  ◀ Thu 3 Dec   Fri 4 Dec · today   ▶"),
        "{text}"
    );
    assert!(
        lines[1].ends_with(
            "/ search the last 30 days   ·   ~/.claude/watchkeeper/logbook/2026-12-04.md"
        ),
        "{text}"
    );
    assert_eq!(lines[1].chars().count(), 162);
    assert_eq!(lines[2], "");

    // One sparkline row over the day numbers, 4ch a day from column 17.
    let glyphs: Vec<char> = lines[3].chars().collect();
    let expect = "··▄▆▃▇▅·▁▆█▅▇▆";
    for (i, g) in expect.chars().enumerate() {
        assert_eq!(glyphs[19 + 4 * i], g, "day {i}\n{text}");
    }
    assert_eq!(col_on_row(&text, 4, "last 14 days"), Some(2));
    assert_eq!(col_on_row(&text, 4, "21  22  23"), Some(18));
    assert_eq!(col_on_row(&text, 4, "sessions per day"), Some(76));
    assert_eq!(lines[5], "");

    // Entries: 2ch 15ch 15ch 1fr 13ch 17ch, 2ch apart, sized to the 6 entries.
    assert_eq!(col_on_row(&text, 6, "┌ 6 entries ─"), Some(2));
    for (label, col) in [
        ("▶", 4),
        ("09:05 → 10:40", 8),
        ("api", 25),
        ("fix flaky test", 42),
        ("✓ done", 128),
        ("ended", 143),
    ] {
        assert_eq!(col_on_row(&text, 7, label), Some(col), "{label}\n{text}");
    }
    assert_eq!(col_on_row(&text, 9, "idle, still open"), Some(143));
    assert_eq!(col_on_row(&text, 12, "stripe webhook retries"), Some(42));
    assert!(lines[13].trim_start().starts_with('└'), "{text}");
    assert_eq!(lines[14], "");

    // The selected entry: facts on the left, the summary on the right.
    assert_eq!(
        col_on_row(&text, 15, "┌ ## 09:05 → 10:40 · api — fix flaky test ─"),
        Some(2)
    );
    for (y, label, col) in [
        (16, "state   ✓ done", 4),
        (16, "summary · written by Haiku", 85),
        (17, "next    open the PR", 4),
        (
            17,
            "Goal     make the reconnect test stop failing on CI",
            85,
        ),
        (18, "folder  ~/code/api", 4),
        (19, "resume  cd ~/code/api && claude -r 6f1c2a9e", 4),
        (20, "Blocked  nothing", 85),
    ] {
        assert_eq!(col_on_row(&text, y, label), Some(col), "{label}\n{text}");
    }
    // A blank row, then the entry's chips.
    assert_eq!(lines[21].trim_matches(|c| c == ' ' || c == '│'), "");
    assert_eq!(
        col_on_row(
            &text,
            22,
            " ↵  resume in a new tab   y  copy resume command   o  open 2026-12-04.md"
        ),
        Some(4)
    );
    assert!(lines[23].trim_start().starts_with('└'), "{text}");

    assert_eq!(
        col_on_row(
            &text,
            32,
            "An entry is written when a session ends or sits idle for 1h. Entries are kept for 30 days."
        ),
        Some(2)
    );
    assert!(!text.contains("/Users/"), "full path on screen:\n{text}");
}

#[test]
fn truecolor_session_and_logbook_cells_use_the_design_palette() {
    let buf = render_to_buffer(&session_state(), 164, 34, ColorMode::TrueColor);
    assert_eq!(fg_at(&buf, "you     update"), design_rgb("accent"));
    assert_eq!(fg_at(&buf, "claude  ●"), design_rgb("working"));
    assert_eq!(fg_at(&buf, "● Read"), design_rgb("working"));
    assert_eq!(fg_at(&buf, "+84"), design_rgb("done"));
    assert_eq!(fg_at(&buf, "−31"), design_rgb("blocked"));
    assert_eq!(fg_at(&buf, "23 matches"), design_rgb("text_dim"));
    assert_eq!(
        fg_at(&buf, "⟦mission: update API reference⟧ ⟦state: needs"),
        design_rgb("text_dim")
    );
    assert_eq!(fg_at(&buf, "··· 4 earlier"), design_rgb("text_faint"));
    assert_eq!(fg_at(&buf, "✓ in every reply"), design_rgb("done"));
    assert_eq!(fg_at(&buf, "reminder"), design_rgb("text_muted"));

    let mut st = design_state();
    st.tab = Tab::Logbook;
    let buf = render_to_buffer(&st, 164, 34, ColorMode::TrueColor);
    assert_eq!(fg_at(&buf, "idle, still open"), design_rgb("stale"));
    assert_eq!(fg_at(&buf, "ended"), design_rgb("text_dim"));
    assert_eq!(bg_at(&buf, "09:05 → 10:40    api"), design_rgb("selection"));
    assert_eq!(fg_at(&buf, "## 09:05"), design_rgb("accent"));
    assert_eq!(fg_at(&buf, "Goal "), design_rgb("text_muted"));
    assert_eq!(fg_at(&buf, "Fri 4 Dec · today"), design_rgb("accent"));
    assert_eq!(fg_at(&buf, "   ▶"), design_rgb("text_faint"));
}

#[test]
fn logbook_entry_without_a_summary_shows_mission_and_next() {
    // logbook_summary=basic (the default): Goal = mission, Next = next.
    let mut st = design_state();
    st.tab = Tab::Logbook;
    st.logbook_selected = 1;
    let text = screen_text(&st, 164, 34);
    let (y, _, col) = line_with(&text, "Goal     terraform plan for staging");
    assert_eq!(col, 85, "{text}");
    assert_eq!(col_on_row(&text, y - 1, "summary"), Some(85), "{text}");
    assert_eq!(
        col_on_row(&text, y + 1, "Next     apply in the prod window"),
        Some(85)
    );
    assert!(!text.contains("written by"), "{text}");
    assert!(!text.contains("Blocked"), "{text}");
}

#[test]
fn session_screen_never_shows_another_sessions_transcript() {
    let mut st = session_state();
    st.detail_sid = st.data.sessions[1].sid.clone();
    st.detail_turns = vec![turn("assistant", at(14, 0), "Foreign reply text")];
    let text = screen_text(&st, 164, 34);
    assert!(!text.contains("Foreign reply text"), "{text}");
    // Until its own transcript arrives: the last reply the session list carries.
    assert!(
        text.contains("Should I mark the old ones deprecated"),
        "{text}"
    );
    assert!(!text.contains("footer    "), "{text}");
}

#[test]
fn a_transcript_read_up_to_the_cap_claims_no_total() {
    // The app reads at most DETAIL_TURNS turns; older ones may exist.
    let mut st = session_state();
    let mut turns = Vec::new();
    for i in 0..wk_tui::model::DETAIL_TURNS / 2 {
        turns.push(turn("user", at(13, 30), &format!("prompt {i}")));
        turns.push(TranscriptTurnItem {
            footer: Some("⟦mission: m⟧ ⟦state: done⟧ ⟦next: n⟧".into()),
            ..turn("assistant", at(13, 31), &format!("reply {i}"))
        });
    }
    st.detail_turns = turns;
    st.data.sessions[0].last_reply_at = Some(at(13, 31));
    let text = screen_text(&st, 164, 34);
    assert!(text.contains("─ last 2 turns ┐"), "{text}");
    assert!(!text.contains(" of 20"), "{text}");
    assert!(
        text.contains("footer    ✓ in the last 10 replies"),
        "{text}"
    );
    assert!(!text.contains("so far"), "{text}");

    st.detail_scroll = 18;
    let text = screen_text(&st, 164, 34);
    assert!(text.contains("··· older turns not shown"), "{text}");
    assert!(text.contains("of the last 20"), "{text}");
}

#[test]
fn a_footer_from_an_older_reply_is_not_shown() {
    let footer = "⟦mission: update API reference⟧ ⟦state: needs-you⟧";
    // A newer reply arrived after the transcript was read.
    let mut st = design_state();
    st.data.sessions[0].last_reply_at = Some(NOW - 60);
    let watch = screen_text(&st, 164, 34);
    assert!(!watch.contains(footer), "{watch}");

    st.open_sid = Some(st.data.sessions[0].sid.clone());
    let session = screen_text(&st, 164, 34);
    assert!(!session.contains("footer    "), "{session}");
}

#[test]
fn key_bars_carry_the_designs_words() {
    // Each template's key bar, less what waits for M9 (`r reply`, `↵ send reply`).
    let last = |st: &AppState| {
        screen_text(st, 164, 34)
            .lines()
            .nth(33)
            .unwrap()
            .to_string()
    };
    let watch = design_state();
    assert_eq!(
        last(&watch),
        "  ↑↓  move   ↵  jump   o  open   n  next waiting   /  filter   g  group   \
         p  pause pings   :  commands   ?  help   q  quit"
    );
    assert_eq!(
        last(&session_state()),
        "  esc  back   ↑↓  scroll   ^j  jump to terminal   a  copy attach   y  copy resume   \
         m  mute pings   l  logbook"
    );
    let mut logbook = design_state();
    logbook.tab = Tab::Logbook;
    assert_eq!(
        last(&logbook),
        "  ←→  day   ↑↓  entry   ↵  resume   y  copy resume   o  open file   /  search   \
         :  commands   q  quit"
    );
    let mut signals = design_state();
    signals.tab = Tab::Signals;
    assert_eq!(
        last(&signals),
        "  tab  next box   space  toggle   p  pause 1h   t  test   d  ping when done   \
         s  Slack setup   4  all settings   q  quit"
    );
    let mut settings = design_state();
    settings.tab = Tab::Settings;
    assert_eq!(
        last(&settings),
        "  ↑↓  setting   ↵  edit / save   esc  cancel   d  default   o  open file   \
         r  recheck   q  quit"
    );
    let mut palette = design_state();
    palette.mode = InputMode::Palette;
    assert_eq!(
        last(&palette),
        "  type  filter by folder, mission or action   ↑↓  choose   ↵  run   esc  close"
    );
}

/// I5: while pings are paused, `p` resumes them, and every bar says so.
#[test]
fn paused_bars_say_p_resumes() {
    let last = |st: &AppState, w: u16, h: u16| {
        screen_text(st, w, h)
            .lines()
            .nth(usize::from(h) - 1)
            .unwrap()
            .to_string()
    };
    let mut watch = design_state();
    watch.data.signals.paused_until = Some(NOW + 58 * 60);
    let mut signals = watch.clone();
    signals.tab = Tab::Signals;
    for (st, w, h) in [(&watch, 164, 34), (&signals, 164, 34), (&signals, 100, 30)] {
        let bar = last(st, w, h);
        assert!(bar.contains("p  resume"), "{w}x{h}: {bar}");
        assert!(!bar.contains("pause"), "{w}x{h}: {bar}");
    }
    assert!(last(&watch, 164, 34).contains("p  resume pings"));
}

/// I2 (rule 3): with the agent down, no `r` (doctor) and no `t` (test)
/// control shows anywhere on 06 and 07, full or compact; the doctor box says
/// the agent is stopped and where the checks run instead.
#[test]
fn agent_down_hides_r_and_t() {
    let mut st = design_state();
    st.connected = false;
    for (w, h) in [(164, 34), (100, 30)] {
        let mut settings = st.clone();
        settings.tab = Tab::Settings;
        let text = screen_text(&settings, w, h);
        for gone in ["r  recheck", "r again", "run checks again", "Press r"] {
            assert!(!text.contains(gone), "{w}x{h} shows {gone:?}:\n{text}");
        }
        assert!(
            text.contains("agent is not running") && text.contains("watchkeeper doctor runs"),
            "{w}x{h}:\n{text}"
        );
        let mut signals = st.clone();
        signals.tab = Tab::Signals;
        signals.data.signals.last_test_at = None;
        let text = screen_text(&signals, w, h);
        for gone in ["t  test", "send a test"] {
            assert!(!text.contains(gone), "{w}x{h} shows {gone:?}:\n{text}");
        }
    }
    // Up, but no channel on: still nothing to test.
    let mut off = design_state();
    off.tab = Tab::Signals;
    off.data.signals.last_test_at = None;
    for c in &mut off.data.signals.channels {
        c.on = false;
    }
    let text = screen_text(&off, 164, 34);
    assert!(
        !text.contains("send a test") && !text.contains("t  test"),
        "{text}"
    );
    // Up with a channel on: both show.
    let mut on = design_state();
    on.tab = Tab::Signals;
    on.data.signals.last_test_at = None;
    let text = screen_text(&on, 164, 34);
    assert!(
        text.contains("t  send a test") && text.contains("t  test"),
        "{text}"
    );
}

/// M7 (rule 3): no config file yet, so nothing to open.
#[test]
fn settings_hide_o_without_a_config_file() {
    let mut st = design_state();
    st.tab = Tab::Settings;
    st.config_exists = false;
    for (w, h) in [(164, 34), (100, 30)] {
        let text = screen_text(&st, w, h);
        assert!(
            !text.contains("o  open file") && !text.contains("open the config file"),
            "{w}x{h}:\n{text}"
        );
    }
}

/// M14: the channel rows follow the agent's order (↑↓ and space use it).
#[test]
fn channel_rows_follow_the_agents_order() {
    let mut st = design_state();
    st.tab = Tab::Signals;
    st.data.signals.channels.reverse();
    let text = screen_text(&st, 164, 34);
    let row = |name: &str| {
        text.lines()
            .position(|l| l.contains(&format!("]  {name}")))
            .unwrap()
    };
    assert!(row("Slack") < row("Mac"), "{text}");
}

/// I3 (rule 3): without the agent's yes for this entry, no `↵ resume in a
/// new tab` (chip or bar); `y` stays.
#[test]
fn new_tab_shows_only_where_the_check_said_yes() {
    let mut st = design_state();
    st.tab = Tab::Logbook;
    let sid = st.logbook_entries[0].sid.clone();
    st.apply_source(SourceEvent::NewTabCheck { sid, ok: false });
    for (w, h) in [(164, 34), (100, 30)] {
        let text = screen_text(&st, w, h);
        assert!(!text.contains("resume in a new tab"), "{w}x{h}:\n{text}");
        assert!(!text.contains("↵  resume"), "{w}x{h}:\n{text}");
        assert!(text.contains("y  copy resume"), "{w}x{h}:\n{text}");
    }
}

/// I6: below 80 columns no overlay is drawn (no key there works one), so
/// the screen stays the list the bar's keys act on.
#[test]
fn narrow_draws_no_overlay() {
    for mode in [InputMode::Palette, InputMode::Help] {
        let mut st = design_state();
        st.mode = mode;
        let text = screen_text(&st, 60, 18);
        assert_eq!(text, screen_text(&design_state(), 60, 18), "{mode:?}");
    }
}

/// I10: the data box counts the days the logbook holds, not its files
/// (each day has a markdown file and one JSON file per session).
#[test]
fn the_logbook_row_counts_days() {
    let mut st = design_state();
    st.tab = Tab::Settings;
    // The logbook folder's files (by name: the fixture's order may change).
    st.data_stats
        .folders
        .iter_mut()
        .find(|f| f.name == "logbook")
        .unwrap()
        .files = 99;
    st.data_stats.days_logged = 23;
    let text = buffer_to_string(&render_to_buffer(&st, 164, 34, ColorMode::NoColor));
    assert!(text.contains("23 days"), "{text}");
    assert!(!text.contains("99 days"), "{text}");
}

/// I12: where the Slack link is kept comes from the agent's
/// `slack.stored_in`, not from the OS.
#[test]
fn slack_link_words_follow_stored_in() {
    let cases = [
        (Some("keychain"), Some("link kept in Keychain")),
        (Some("file"), Some("link kept in a secret file")),
        (None, None),
    ];
    for (stored, words) in cases {
        let mut st = design_state();
        st.tab = Tab::Signals;
        st.is_mac = true;
        st.data.signals.slack_stored_in = stored.map(String::from);
        let text = buffer_to_string(&render_to_buffer(&st, 164, 34, ColorMode::NoColor));
        match words {
            Some(w) => assert!(text.contains(w), "{stored:?}:\n{text}"),
            None => assert!(!text.contains("link kept"), "{stored:?}:\n{text}"),
        }
        if stored != Some("keychain") {
            assert!(!text.contains("Keychain"), "{stored:?}:\n{text}");
        }
    }
}

/// I11: `quiet_hours` reads through `settings::parse_quiet`, so the spec's
/// `22:00-08:00` form shows like `22-8`.
#[test]
fn quiet_hours_read_both_forms() {
    for v in ["22-8", "22:00-08:00"] {
        let mut st = design_state();
        st.tab = Tab::Signals;
        let mut list = st.settings.clone();
        list.iter_mut()
            .find(|s| s.key == "quiet_hours")
            .unwrap()
            .value = v.into();
        st.apply_source(SourceEvent::Settings(list));
        let text = buffer_to_string(&render_to_buffer(&st, 164, 34, ColorMode::NoColor));
        assert!(text.contains("quiet hours   22:00 → 08:00"), "{v}:\n{text}");
    }
}

/// Rule 3: a key that can't work for this session right now isn't shown.
#[test]
fn keys_that_cannot_work_are_not_shown() {
    let mut st = design_state();
    for s in &mut st.data.sessions {
        s.jump = None;
    }
    st.data.sessions[0].attach_cmd = None;
    let watch = screen_text(&st, 164, 34);
    let bar = watch.lines().nth(33).unwrap();
    assert!(
        !bar.contains("jump") && !bar.contains("next waiting"),
        "{bar}"
    );
    assert!(
        watch.contains(" o  open session   y  copy resume command   m  mute pings"),
        "{watch}"
    );
    assert!(
        !watch.contains("jump to terminal") && !watch.contains("copy attach"),
        "{watch}"
    );
    let compact = screen_text(&st, 80, 24);
    assert_eq!(
        compact.lines().nth(23).unwrap(),
        " o  open   :  cmds   q  quit"
    );
    // Below 80 columns there is no session screen to open, so `o` stays
    // hidden; `↵` shows only when the selected session can jump.
    let narrow = screen_text(&st, 60, 18);
    assert_eq!(narrow.lines().nth(17).unwrap().trim_end(), "  q  quit");
    let narrow = screen_text(&design_state(), 60, 18);
    assert_eq!(
        narrow.lines().nth(17).unwrap().trim_end(),
        "  ↵  jump   q  quit"
    );
    // The narrow screen always draws the Watch list, so `↵ jump` shows only
    // when `↵` would jump: not on another tab, not with a session open.
    for tab in [Tab::Logbook, Tab::Signals, Tab::Settings] {
        let mut other = design_state();
        other.tab = tab;
        let bar = screen_text(&other, 60, 18);
        assert_eq!(
            bar.lines().nth(17).unwrap().trim_end(),
            "  q  quit",
            "{tab:?}"
        );
    }
    let mut open = design_state();
    open.open_sid = Some(open.data.sessions[0].sid.clone());
    let bar = screen_text(&open, 60, 18);
    assert_eq!(bar.lines().nth(17).unwrap().trim_end(), "  q  quit");

    st.open_sid = Some(st.data.sessions[0].sid.clone());
    st.detail_sid = st.data.sessions[0].sid.clone();
    let session = screen_text(&st, 164, 34);
    assert!(
        !session.contains("^j") && !session.contains("a copy"),
        "{session}"
    );
    assert!(session.contains("y copy"), "{session}");

    let mut logbook = design_state();
    logbook.tab = Tab::Logbook;
    logbook.connected = false;
    let text = screen_text(&logbook, 164, 34);
    assert!(!text.contains("resume in a new tab"), "{text}");
    assert!(!text.lines().nth(33).unwrap().contains("↵"), "{text}");
    assert!(
        text.contains(" y  copy resume command   o  open 2026-12-04.md"),
        "{text}"
    );
}

/// The copy keys copy the whole command (full path, whole session id),
/// never the shortened form the screen shows.
#[test]
fn copy_keys_copy_the_full_command() {
    let mut st = session_state();
    let s = st.data.sessions[0].clone();
    let text = screen_text(&st, 164, 34);
    assert!(
        text.contains("cd ~/code/docs && claude -r 7c2e91f0…"),
        "{text}"
    );
    let copied = |acts: Vec<Action>| match acts.as_slice() {
        [Action::Copy { text, .. }] => text.clone(),
        other => panic!("not a copy: {other:?}"),
    };
    let resume = copied(st.handle_key(KeyEvent::from(KeyCode::Char('y'))));
    assert_eq!(resume, s.resume_cmd);
    assert!(resume.contains("/Users/you/code/docs"), "{resume}");
    assert!(resume.contains(&s.sid), "{resume}");
    assert!(!resume.contains('…') && !resume.contains('~'), "{resume}");
    let attach = copied(st.handle_key(KeyEvent::from(KeyCode::Char('a'))));
    assert_eq!(attach, "claude attach 7c2e");

    // A command too long for an 80-column screen is still copied whole.
    let long = format!("claude attach {}-0000-4000-8000-000000000000", s.sid);
    st.data.sessions[0].attach_cmd = Some(long.clone());
    let small = screen_text(&st, 80, 24);
    assert!(!small.contains(&long), "{small}");
    let attach = copied(st.handle_key(KeyEvent::from(KeyCode::Char('a'))));
    assert_eq!(attach, long);
}

#[test]
fn logbook_resume_shows_the_short_session_id() {
    let mut st = design_state();
    st.tab = Tab::Logbook;
    let text = screen_text(&st, 164, 34);
    assert!(
        text.contains("resume  cd ~/code/api && claude -r 6f1c2a9e…  "),
        "{text}"
    );
}

#[test]
fn palette_follows_the_design_grid() {
    use ratatui::style::Modifier;
    let mut st = design_state();
    st.mode = InputMode::Palette;
    let buf = render_to_buffer(&st, 164, 34, ColorMode::TrueColor);
    let sym = |x: u16, y: u16| buf.cell((x, y)).unwrap().symbol().to_string();
    let cell = |x: u16, y: u16| buf.cell((x, y)).unwrap().clone();

    // The box is 102 wide, starts under the stats row and is as tall as its rows.
    let (px, py) = find_cell(&buf, "type a command or a session");
    let left = px - 5;
    assert_eq!((left, py - 1), (31, 2));
    assert_eq!(sym(left, py - 1), "┌");
    assert_eq!(sym(left + 101, py - 1), "┐");
    assert_eq!(sym(left + 4, py), "▌");
    assert_eq!(cell(left + 4, py).fg, design_rgb("accent"));
    let (_, last) = find_cell(&buf, "fix flaky test");
    assert_eq!(sym(left, last + 1), "└", "the box ends under its last row");

    // Sessions: 2ch mark, 2ch state, 14ch folder, mission, 6ch age, 2ch ↵.
    let (mx, y) = find_cell(&buf, "update API reference");
    assert_eq!(mx - left, 23);
    assert_eq!(sym(left + 2, y), "▶");
    assert_eq!(sym(left + 5, y), "▲");
    assert_eq!(sym(left + 8, y), "d");
    assert!(cell(left + 8, y).modifier.contains(Modifier::BOLD));
    assert_eq!(sym(left + 91, y), "1");
    assert_eq!(cell(left + 91, y).fg, design_rgb("text_muted"));
    assert_eq!(sym(left + 98, y), "↵");
    assert_eq!(cell(left + 98, y).fg, design_rgb("accent"));
    assert_eq!(cell(left + 23, y).fg, design_rgb("text"));

    let (bx, by) = find_cell(&buf, "billing");
    assert_eq!((bx - left, by), (8, y + 1));
    assert!(!cell(bx, by).modifier.contains(Modifier::BOLD));
    assert_eq!(sym(left + 98, by), " ", "↵ only on the selected row");
    assert_eq!(fg_at(&buf, "permission?"), design_rgb("needs_you"));
    let (_, iy) = find_cell(&buf, "nightly backup job");
    assert_eq!(sym(left + 91, iy), "~");
    assert_eq!(cell(left + 91, iy).fg, design_rgb("stale"));
    assert_eq!(fg_at(&buf, "··· 4 more sessions"), design_rgb("text_faint"));

    // Actions: 2ch, the label with a dim suffix, the key right-aligned in 6ch.
    let (ax, ay) = find_cell(&buf, "Pause pings for 1 hour");
    assert_eq!(ax - left, 5);
    assert_eq!(sym(left + 99, ay), "p");
    assert_eq!(cell(left + 99, ay).fg, design_rgb("text_muted"));
    assert_eq!(fg_at(&buf, "· infra"), design_rgb("text_dim"));
    assert_eq!(fg_at(&buf, "Jump to the session"), design_rgb("text"));

    // Closed today: 2ch, 14ch folder, mission, 15ch times right-aligned, dim.
    let (cx, cy) = find_cell(&buf, "fix flaky test");
    assert_eq!(cx - left, 20);
    assert_eq!(sym(left + 5, cy), "a");
    let (tx, ty) = find_cell(&buf, "09:05 → 10:40");
    assert_eq!((tx - left, ty), (87, cy));
    assert_eq!(fg_at(&buf, "09:05 → 10:40"), design_rgb("text_dim"));
}

/// I4: the search hint, the results and Help use the configured days.
#[test]
fn logbook_search_uses_the_configured_days() {
    let mut st = design_state();
    st.tab = Tab::Logbook;
    st.logbook_days = 14;
    let text = screen_text(&st, 164, 34);
    assert!(
        text.contains("/ search the last 14 days   ·   ~/"),
        "{text}"
    );

    st.mode = InputMode::Help;
    let text = screen_text(&st, 164, 34);
    assert!(text.contains("search the last 14 days"), "{text}");
    assert!(!text.contains("logbook_days"), "{text}");

    st.mode = InputMode::Normal;
    st.logbook_filter = "nothing like it".into();
    st.apply_source(SourceEvent::LogbookFound {
        q: "nothing like it".into(),
        entries: vec![],
    });
    let text = screen_text(&st, 164, 34);
    assert!(text.contains("/nothing like it   ·   ~/"), "{text}");
    assert!(text.contains("Nothing found in the last 14 days"), "{text}");
    assert!(!text.contains("open 2026-12-04.md"), "{text}");
    let text = screen_text(&st, 100, 30);
    assert!(text.contains(" /nothing like it · 0 entries"), "{text}");
    assert!(text.contains("Nothing found in the last 14 days"), "{text}");
}

/// Without colour the selected palette row is reversed across the whole box.
#[test]
fn no_color_palette_selection_spans_the_row() {
    use ratatui::style::Modifier;
    let mut st = design_state();
    st.mode = InputMode::Palette;
    let buf = render_to_buffer(&st, 164, 34, ColorMode::NoColor);
    let (mx, y) = find_cell(&buf, "update API reference");
    let left = mx - 23;
    for x in left + 1..left + 101 {
        let c = buf.cell((x, y)).unwrap();
        assert!(
            c.modifier.contains(Modifier::REVERSED),
            "column {}",
            x - left
        );
    }
}

/// I4: a search lists entries from other days; each row and the detail say
/// which day.
#[test]
fn search_results_say_their_day() {
    let mut st = design_state();
    st.tab = Tab::Logbook;
    st.logbook_filter = "flaky".into();
    let mut old = design_logbook().remove(0);
    old.started_at = old.started_at.map(|t| t - 86_400);
    old.ended_at -= 86_400;
    st.apply_source(SourceEvent::LogbookFound {
        q: "flaky".into(),
        entries: vec![old],
    });
    let text = screen_text(&st, 164, 34);
    assert!(text.contains("3 Dec 09:05"), "{text}");
    assert!(
        text.contains("## Thu 3 Dec · 09:05 → 10:40 · api"),
        "{text}"
    );
}

/// I8: scheduled rows say what the design says, from the agent's codes, on
/// the 6/14/16/1fr grid; sent rows are newest first on 6/14/1fr/10ch.
/// Durations follow rule 10 (`wk_core::fmt::age`): `1h 30m`, `idle 1h`.
#[test]
fn signals_rows_use_the_designs_words() {
    let mut st = design_state();
    st.tab = Tab::Signals;
    let buf = render_to_buffer(&st, 164, 34, ColorMode::TrueColor);
    let text = buffer_to_string(&buf);
    let row = |time: &str| -> String {
        let (x, y) = find_cell(&buf, time);
        (x..buf.area.width)
            .map(|c| buf.cell((c, y)).unwrap().symbol().to_string())
            .collect::<String>()
    };
    for (time, folder, kind, why) in [
        ("14:39", "billing", "first ping", "permission prompt"),
        ("14:44", "data-pipeline", "logbook entry", "idle 1h"),
        ("14:50", "docs", "reminder", "30m"),
        ("15:21", "infra", "reminder", "1h 30m"),
    ] {
        let r = row(time);
        let want = format!("{time:<6} {folder:<14} {kind:<16} {why}");
        assert!(r.starts_with(&want), "{r:?}\n{text}");
    }
    for raw in ["permission  ", "question", " idle  ", "90m", "60m"] {
        assert!(!text.contains(raw), "raw why {raw:?}:\n{text}");
    }
    assert_eq!(fg_at(&buf, "14:39"), design_rgb("accent"));
    assert_eq!(fg_at(&buf, "14:44"), design_rgb("text_muted"));
    assert_eq!(fg_at(&buf, "permission prompt"), design_rgb("text_dim"));

    let (_, newest) = find_cell(&buf, "14:30  docs");
    let (_, oldest) = find_cell(&buf, "09:02  test");
    assert!(newest < oldest, "{text}");
    let r = row("12:31");
    assert!(
        r.starts_with("12:31  mobile         blocked, waiting 10m ✓ answered 12:40"),
        "{r:?}"
    );
    assert_eq!(fg_at(&buf, "✓ answered 12:40"), design_rgb("done"));
    assert_eq!(fg_at(&buf, "14:30  docs"), design_rgb("text_dim"));
    assert_eq!(fg_at(&buf, "test notification"), design_rgb("text_muted"));
}

/// I8: a code the TUI doesn't know shows nothing, never the code.
#[test]
fn an_unknown_why_shows_nothing() {
    let mut st = design_state();
    st.tab = Tab::Signals;
    st.data.signals.scheduled[0].why = "brand_new_reason".into();
    let text = screen_text(&st, 164, 34);
    assert!(!text.contains("brand_new_reason"), "{text}");
    assert!(text.contains("billing        first ping"), "{text}");
}

/// Settings in `config_list`'s shape: the registry, with `values` set.
fn settings_with(values: &[(&str, &str)]) -> Vec<wk_tui::model::SettingItem> {
    let settings: Vec<serde_json::Value> = wk_core::settings::ALL
        .iter()
        .map(|st| {
            let value = values
                .iter()
                .find(|(k, _)| *k == st.key)
                .map_or(st.default, |(_, v)| *v);
            serde_json::json!({"key": st.key, "value": value, "default": st.default,
                "group": st.group, "description": wk_core::settings::describe(st, value),
                "changed": value != st.default})
        })
        .collect();
    wk_tui::model::parse_config_list(&serde_json::json!({ "settings": settings }))
}

/// I1 (RF-9): with no session waiting, the preview uses neutral words; the
/// track shows exactly the configured steps; nothing from the design's
/// sample data is drawn.
#[test]
fn signals_draw_no_sample_data() {
    let mut st = AppState::new(NOW, Some(0));
    st.tab = Tab::Signals;
    st.connected = true;
    st.apply_source(SourceEvent::Settings(settings_with(&[
        ("notify_after", "5"),
        ("notify_repeat", "20"),
    ])));
    let text = screen_text(&st, 164, 34);
    assert!(
        text.contains("project · what the session is for — needs you, waiting 5m"),
        "{text}"
    );
    assert!(text.contains("Next: what comes next"), "{text}");
    for sample in [
        "docs",
        "update API reference",
        "approve the new endpoint table",
        "10m",
        "30m",
        "90m",
        "1h 30m",
        "needs-you",
    ] {
        assert!(!text.contains(sample), "{sample:?} on screen:\n{text}");
    }
    let track = text.lines().find(|l| l.contains('├')).unwrap();
    assert_eq!(track.matches('●').count(), 2, "{text}");
    let mins = text.lines().find(|l| l.contains("5m ")).unwrap();
    assert!(mins.contains("20m"), "{text}");
}

/// I1: the preview is the composer's words for the waiting session, with
/// notify_detail, and never an entity.
#[test]
fn slack_preview_follows_the_composer() {
    let mut st = design_state();
    st.tab = Tab::Signals;
    let text = screen_text(&st, 164, 34);
    assert!(
        text.contains("docs · update API reference — needs you, waiting 10m"),
        "{text}"
    );
    assert!(
        text.contains("Next: approve the new endpoint table"),
        "{text}"
    );

    st.data.sessions[0].status_mission = Some("fix <auth> & tests".into());
    let text = screen_text(&st, 164, 34);
    assert!(
        text.contains("docs · fix <auth> & tests — needs you"),
        "{text}"
    );

    st.apply_source(SourceEvent::Settings(settings_with(&[(
        "notify_detail",
        "minimal",
    )])));
    let text = screen_text(&st, 164, 34);
    assert!(text.contains(" docs — needs you, waiting 10m"), "{text}");
    assert!(!text.contains("Next: approve"), "{text}");
}

/// M8: in app mode the preview is what the Slack app composer posts: the
/// header, the next step and the terminal tab line, in plain words; with
/// `notify_detail=minimal` the header line only (RF-27, RF-27b).
#[test]
fn app_mode_preview_shows_what_the_slack_app_sends() {
    let mut st = design_state();
    st.tab = Tab::Signals;
    let text = screen_text(&st, 164, 34);
    assert!(!text.contains("In iTerm2 · tab 3"), "webhook:\n{text}");

    st.data.signals.slack_mode = "app".into();
    st.data.sessions[0].status_mission = Some("fix <auth> & tests".into());
    let text = screen_text(&st, 164, 34);
    assert!(
        text.contains(" docs · fix <auth> & tests — needs you, waiting 10m"),
        "{text}"
    );
    assert!(
        text.contains("Next: approve the new endpoint table"),
        "{text}"
    );
    assert!(text.contains("In iTerm2 · tab 3"), "{text}");
    assert!(!text.contains("*docs*") && !text.contains("&lt;"), "{text}");

    st.apply_source(SourceEvent::Settings(settings_with(&[(
        "notify_detail",
        "minimal",
    )])));
    let text = screen_text(&st, 164, 34);
    assert!(text.contains(" docs — needs you, waiting 10m"), "{text}");
    assert!(!text.contains("Next: approve"), "{text}");
    assert!(!text.contains("In iTerm2 · tab 3"), "{text}");
}

/// M8: with only a permission prompt waiting, app mode says what it posts
/// for one: the command wait and that prompts are answered on the computer.
#[test]
fn app_mode_preview_for_a_permission_prompt() {
    let mut st = design_state();
    st.tab = Tab::Signals;
    st.data.signals.slack_mode = "app".into();
    st.data
        .sessions
        .retain(|s| !(s.state == StateKind::NeedsYou && s.reason != "permission"));
    let text = screen_text(&st, 164, 34);
    assert!(
        text.contains(" billing · upgrade Stripe SDK — wants to run a command, waiting 10m"),
        "{text}"
    );
    assert!(
        text.contains(wk_core::copy::SLACK_APP_PERMISSION_CONTEXT),
        "{text}"
    );
    assert!(!text.contains("Next: Bash"), "{text}");
}

/// M8: the Slack row says what is kept: the webhook link, or the app's
/// tokens in app mode.
#[test]
fn signals_slack_row_names_the_app_tokens_in_app_mode() {
    let mut st = design_state();
    st.tab = Tab::Signals;
    let text = screen_text(&st, 164, 34);
    assert!(text.contains("✓ link kept in Keychain"), "{text}");
    st.data.signals.slack_mode = "app".into();
    let text = screen_text(&st, 164, 34);
    assert!(text.contains("✓ app tokens kept in Keychain"), "{text}");
    assert!(!text.contains("link kept"), "{text}");
    st.data.signals.slack_stored_in = Some("file".into());
    let text = screen_text(&st, 164, 34);
    assert!(
        text.contains("✓ app tokens kept in a secret file"),
        "{text}"
    );
}

/// RF-31: with the agent down in app mode the preview is what the bash
/// timers send. `dispatch.sh` posts the webhook words through a kept webhook
/// link, so with one the preview is those words, and a permission prompt
/// reads "needs you"; with none (or not known) it is one plain line.
#[test]
fn app_mode_with_the_agent_down_previews_the_bash_timers() {
    let waits = "Slack messages wait for the agent";
    let privacy = "never your prompts, the transcript or your code";
    let mut st = design_state();
    st.tab = Tab::Signals;
    st.connected = false;
    st.data.signals.slack_mode = "app".into();
    st.data.signals.slack_fallback = Some(true);
    let text = screen_text(&st, 164, 34);
    assert!(
        text.contains(" docs · update API reference — needs you, waiting 10m"),
        "{text}"
    );
    assert!(
        text.contains("Next: approve the new endpoint table"),
        "{text}"
    );
    assert!(!text.contains("In iTerm2 · tab 3"), "{text}");
    assert!(!text.contains(waits), "{text}");

    st.data
        .sessions
        .retain(|s| !(s.state == StateKind::NeedsYou && s.reason != "permission"));
    let text = screen_text(&st, 164, 34);
    assert!(
        text.contains(" billing · upgrade Stripe SDK — needs you, waiting 10m"),
        "{text}"
    );
    assert!(!text.contains("wants to run a command"), "{text}");

    // No webhook link: the plain line. Not known yet (M2: the agent's last
    // data right after it stops) or the check failed (M3): no Slack body.
    for (fallback, says_wait) in [(Some(false), true), (None, false)] {
        st.data.signals.slack_fallback = fallback;
        let text = screen_text(&st, 164, 34);
        assert_eq!(text.contains(waits), says_wait, "{fallback:?}:\n{text}");
        assert!(text.contains(privacy), "{fallback:?}:\n{text}");
        assert!(!text.contains("billing · upgrade"), "{fallback:?}:\n{text}");
        assert!(
            !text.contains(wk_core::copy::SLACK_APP_PERMISSION_CONTEXT),
            "{fallback:?}:\n{text}"
        );
    }
    st.data.signals.slack_fallback = Some(false);

    // The agent up in app mode, and webhook mode with it down, are as before.
    st.connected = true;
    let text = screen_text(&st, 164, 34);
    assert!(
        text.contains(" billing · upgrade Stripe SDK — wants to run a command, waiting 10m"),
        "{text}"
    );
    assert!(!text.contains(waits), "{text}");
    st.connected = false;
    st.data.signals.slack_mode = "webhook".into();
    let text = screen_text(&st, 164, 34);
    assert!(
        text.contains(" billing · upgrade Stripe SDK — needs you, waiting 10m"),
        "{text}"
    );
    assert!(!text.contains(waits), "{text}");
}

/// RF-33: the preview's mission is the one Slack gets: the session file's
/// status-line `mission`, the senders' own input. The list falls back to a
/// guess (`mission_guess`, the first prompt, the name); the preview never
/// shows it. Webhook mode, app mode, and app mode with the agent down.
#[test]
fn slack_preview_never_shows_a_guessed_mission() {
    let dir = std::env::temp_dir().join(format!(
        "wk-tui-rf33-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let wk = dir.join("wk");
    std::fs::create_dir_all(wk.join("sessions")).unwrap();
    std::fs::write(wk.join("config"), "notify=desktop,slack\nnotify_after=10\n").unwrap();
    let write = |mission: Option<&str>| {
        let mut f = serde_json::json!({
            "session_id": "s-guess",
            "cwd": "/home/u/app",
            "state": "needs-you",
            "reason": "question",
            "mission_guess": "fix the login page",
            "next": "run the tests",
            "terminal": {"label": "iTerm2 · tab 3"},
            "updated_at": NOW - 600,
            "turn_ended_at": NOW - 600,
            "started_at": NOW - 1200,
        });
        if let Some(m) = mission {
            f["mission"] = m.into();
        }
        std::fs::write(wk.join("sessions/s-guess.json"), f.to_string()).unwrap();
    };
    let state = || {
        let data = wk_tui::model::load_from_files_with(
            &wk,
            None,
            NOW,
            Err(wk_core::problems::claude_cannot_list()),
        );
        let mut st = AppState::new(NOW, Some(0));
        st.tab = Tab::Signals;
        st.connected = true;
        st.apply_source(SourceEvent::Settings(settings_with(&[
            ("notify", "desktop,slack"),
            ("notify_after", "10"),
        ])));
        st.apply_source(SourceEvent::Snapshot(data));
        st
    };

    write(None);
    let mut st = state();
    let s = st
        .data
        .sessions
        .iter()
        .find(|s| s.sid == "s-guess")
        .unwrap();
    assert_eq!(s.mission, "fix the login page", "the list keeps its guess");
    let webhook = screen_text(&st, 164, 34);
    st.data.signals.slack_mode = "app".into();
    let app = screen_text(&st, 164, 34);
    st.connected = false;
    st.data.signals.slack_fallback = Some(true);
    let down = screen_text(&st, 164, 34);
    for (name, text) in [("webhook", &webhook), ("app", &app), ("agent down", &down)] {
        assert!(!text.contains("fix the login page"), "{name}:\n{text}");
        assert!(
            text.contains(" app — needs you, waiting 10m"),
            "{name}:\n{text}"
        );
        assert!(text.contains("Next: run the tests"), "{name}:\n{text}");
    }

    // With a status-line mission, that is what every path shows.
    write(Some("ship the login fix"));
    let mut st = state();
    let webhook = screen_text(&st, 164, 34);
    st.data.signals.slack_mode = "app".into();
    let app = screen_text(&st, 164, 34);
    st.connected = false;
    st.data.signals.slack_fallback = Some(true);
    let down = screen_text(&st, 164, 34);
    for (name, text) in [("webhook", &webhook), ("app", &app), ("agent down", &down)] {
        assert!(
            text.contains(" app · ship the login fix — needs you, waiting 10m"),
            "{name}:\n{text}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// M1: the app-mode header is built from its parts, so a folder name with
/// `*` in it draws as it is.
#[test]
fn app_mode_preview_keeps_a_star_in_the_folder_name() {
    let mut st = design_state();
    st.tab = Tab::Signals;
    st.data.signals.slack_mode = "app".into();
    st.data.sessions[0].cwd = "/Users/you/code/a*b".into();
    st.data.sessions[0].folder = "a*b".into();
    let text = screen_text(&st, 164, 34);
    assert!(
        text.contains(" a*b · update API reference — needs you, waiting 10m"),
        "{text}"
    );
}

/// settings.md: 07 shows every key in its group, M8's `slack_mode` under
/// signals and `digest` under logbook among them, marked when changed.
#[test]
fn settings_show_every_key_in_its_group() {
    let mut st = design_state();
    st.tab = Tab::Settings;
    st.settings = settings_with(&[("slack_mode", "app"), ("digest", "18:00")]);
    st.settings_selected = 0;
    let text = screen_text(&st, 164, 60);
    let lines: Vec<&str> = text.lines().collect();
    let cell = |l: &str| l.split('│').nth(1).unwrap_or("").to_string();
    let header = |g: &str| {
        lines
            .iter()
            .position(|l| cell(l).trim() == g)
            .unwrap_or_else(|| panic!("no {g} group:\n{text}"))
    };
    let groups = [
        ("watch", header("watch")),
        ("signals", header("signals")),
        ("logbook", header("logbook")),
    ];
    assert!(
        groups[0].1 < groups[1].1 && groups[1].1 < groups[2].1,
        "{text}"
    );
    // A key longer than its 18 columns ends in an ellipsis.
    let shows =
        |w: &str, key: &str| w == key || w.strip_suffix('…').is_some_and(|p| key.starts_with(p));
    for s in wk_core::settings::ALL {
        let row = lines
            .iter()
            .position(|l| cell(l).split_whitespace().any(|w| shows(w, s.key)))
            .unwrap_or_else(|| panic!("{} not shown:\n{text}", s.key));
        let g = groups.iter().rposition(|g| g.1 < row).unwrap();
        assert_eq!(
            groups[g].0, s.group,
            "{} in the wrong group:\n{text}",
            s.key
        );
    }
    let row = |key: &str| {
        cell(
            lines
                .iter()
                .find(|l| cell(l).contains(&format!(" {key} ")))
                .unwrap(),
        )
    };
    assert!(row("slack_mode").contains(" app "), "{text}");
    assert!(row("digest").contains(" 18:00 "), "{text}");
    for key in ["slack_mode", "digest"] {
        assert!(row(key).trim_start().starts_with('•'), "{key}:\n{text}");
    }

    // At 80×24 the list scrolls to the selected row.
    st.settings_selected = st.settings.iter().position(|s| s.key == "digest").unwrap();
    let text = screen_text(&st, 80, 24);
    assert!(
        text.lines()
            .any(|l| l.contains("digest") && l.contains("18:00")),
        "{text}"
    );
}

/// M9: an entry without a start time shows only its end, never `??:??`.
#[test]
fn a_logbook_entry_without_a_start_invents_none() {
    let mut st = design_state();
    st.tab = Tab::Logbook;
    st.logbook_entries[0].started_at = None;
    let text = screen_text(&st, 164, 34);
    assert!(!text.contains("??"), "{text}");
    assert!(text.contains("## → 10:40 · api"), "{text}");
}

/// M13: Signals' strip says what holds pings back in the Mac app's words
/// (m5), in its order: agent down, then paused, daily limit, quiet.
#[test]
fn signal_strips_use_the_mac_words() {
    let strip = |st: &AppState| -> String {
        let text = screen_text(st, 164, 34);
        text.lines().nth(1).unwrap().to_string()
    };
    let mut base = design_state();
    base.tab = Tab::Signals;
    assert!(
        strip(&base).contains("● on · pings go out when"),
        "{}",
        strip(&base)
    );

    let mut paused = base.clone();
    paused.data.signals.paused_until = Some(NOW + 58 * 60);
    let s = strip(&paused);
    assert!(
        s.contains("Paused until 15:30 · No pings for the next 58m"),
        "{s}"
    );
    assert!(!s.contains("pings go out"), "{s}");

    let mut limit = base.clone();
    limit.data.signals.sent_today = 20;
    let s = strip(&limit);
    assert!(
        s.contains(
            "Daily limit reached · Pings start again tomorrow. Raise the limit in Settings."
        ),
        "{s}"
    );

    let mut quiet = base.clone();
    quiet.data.signals.quiet_until = Some(at(15, 0));
    quiet.data.signals.quiet_catchup = vec![wk_tui::model::CatchupItem {
        at: at(15, 0),
        sid: "7c2e91f0-4b1d-4e8a-9c3f-2d61b0a7e5c4".into(),
        folder: "docs".into(),
    }];
    let s = strip(&quiet);
    assert!(
        s.contains(
            "Quiet until 15:00 · docs will get one message at 15:00 if it is still waiting."
        ),
        "{s}"
    );

    let mut all = quiet.clone();
    all.data.signals.paused_until = Some(NOW + 58 * 60);
    all.data.signals.sent_today = 20;
    let s = strip(&all);
    assert!(
        s.contains("Paused until 15:30 · No pings for the next 58m · Daily limit reached · Quiet until 15:00"),
        "{s}"
    );

    let mut down = all.clone();
    down.connected = false;
    let s = strip(&down);
    assert!(
        s.contains("The watchkeeper agent is not running · Pings use the bash timers until it starts again."),
        "{s}"
    );
    assert!(!s.contains("Paused") && !s.contains("pings go out"), "{s}");
}

/// M5: Help lists only the keys that work now, with the words they do.
#[test]
fn help_lists_only_keys_that_work() {
    let help = |st: &AppState| {
        let mut st = st.clone();
        st.mode = InputMode::Help;
        screen_text(&st, 164, 34)
    };
    let mut st = design_state();
    st.data.sessions[0].jump = None;
    let text = help(&st);
    assert!(!text.contains("jump to the session's terminal"), "{text}");
    assert!(text.contains("open session"), "{text}");

    st.data.signals.paused_until = Some(NOW + 600);
    assert!(help(&st).contains("resume pings"));

    let mut down = design_state();
    down.apply_source(SourceEvent::Connected(false));
    down.tab = Tab::Logbook;
    let text = help(&down);
    assert!(!text.contains("resume in a new tab"), "{text}");
    assert!(text.contains("copy resume command"), "{text}");
    down.tab = Tab::Settings;
    assert!(!help(&down).contains("run doctor checks again"));
    down.tab = Tab::Signals;
    assert!(!help(&down).contains("send a test"));
}

/// I9: 06 on the template's grid: two 79-column columns 2 apart, boxes as
/// tall as their rows with a blank row between, the chips under "sent".
#[test]
fn signals_screen_follows_the_template() {
    use ratatui::style::Modifier;
    let mut st = design_state();
    st.tab = Tab::Signals;
    let buf = render_to_buffer(&st, 164, 34, ColorMode::TrueColor);
    let text = buffer_to_string(&buf);
    let sym = |x: u16, y: u16| buf.cell((x, y)).unwrap().symbol().to_string();
    let row1: String = (0..164).map(|x| sym(x, 1)).collect();
    // `gap: 0 3ch` after the title; the note ends 2 columns from the edge.
    assert!(row1.starts_with("  Signals   ● on · pings"), "{text}");
    assert!(row1.ends_with("its pending pings  "), "{text}");
    // HTML collapses the template's runs of spaces: one space each.
    assert!(text.contains("next step ○ minimal"), "{text}");
    assert!(text.contains("█ 7 of 20 used"), "{text}");

    // Left: channels 4/16/15/1fr, 2 columns in from the border.
    assert_eq!((sym(2, 2), sym(80, 2)), ("┌".into(), "┐".into()), "{text}");
    assert!(buf.cell((4, 2)).unwrap().modifier.contains(Modifier::BOLD));
    assert_eq!(find_cell(&buf, "[x] "), (4, 3));
    assert_eq!(find_cell(&buf, "Mac   ").0, 9);
    assert_eq!(find_cell(&buf, "sound Glass"), (26, 3));
    assert_eq!(find_cell(&buf, "✓ test reached you 09:02"), (42, 3));
    // channels ends on row 5; a blank row; when to ping from row 7.
    assert_eq!(sym(2, 5), "└");
    assert_eq!(sym(2, 6), " ");
    assert_eq!(find_cell(&buf, "when to ping").1, 7);
    let (_, done_y) = find_cell(&buf, "when done");
    assert_eq!(sym(2, done_y + 1), "└", "{text}");
    let (_, privacy) = find_cell(&buf, "never your prompts");
    assert_eq!(sym(2, privacy + 1), "└", "{text}");
    assert_eq!(find_cell(&buf, "message").0, 4);
    assert_eq!(find_cell(&buf, "● mission").0, 18);

    // Daily cap: one cell per ping of the day's 20, 7 used.
    let (cap_x, cap_y) = find_cell(&buf, "█");
    let cells: Vec<Color> = (cap_x..cap_x + 21)
        .map(|x| buf.cell((x, cap_y)).unwrap().fg)
        .collect();
    assert!(
        cells[..7].iter().all(|c| *c == design_rgb("accent")),
        "{cells:?}"
    );
    assert!(
        cells[7..20].iter().all(|c| *c == design_rgb("meter_empty")),
        "{cells:?}"
    );
    assert_eq!(sym(cap_x + 20, cap_y), " ");

    // Right: scheduled from column 83, sent fitted, the chips a row under it.
    assert_eq!(
        (sym(83, 2), sym(161, 2)),
        ("┌".into(), "┐".into()),
        "{text}"
    );
    assert_eq!(find_cell(&buf, "14:39"), (85, 3));
    let (_, last_sent) = find_cell(&buf, "09:02  test");
    assert_eq!(sym(83, last_sent + 1), "└", "{text}");
    let (px, py) = find_cell(&buf, " p ");
    assert_eq!((px, py), (83, last_sent + 3), "{text}");
}

/// Every screen draws at any size without a panic, and Signals and Settings
/// never draw a box cut off at the bottom: a box that doesn't fit is left out.
#[test]
fn every_size_draws_whole_boxes() {
    let screens: Vec<(&str, AppState)> = {
        let mut out = Vec::new();
        for (name, tab, mode) in [
            ("signals", Tab::Signals, InputMode::Normal),
            ("settings", Tab::Settings, InputMode::Normal),
            ("settings-edit", Tab::Settings, InputMode::ValueEdit),
            ("palette", Tab::Watch, InputMode::Palette),
            ("help", Tab::Signals, InputMode::Help),
        ] {
            let mut st = design_state();
            st.tab = tab;
            st.mode = mode;
            out.push((name, st));
        }
        out
    };
    for (name, st) in &screens {
        for w in [40u16, 60, 79, 80, 99, 100, 119, 120, 140, 164, 220] {
            for h in [
                3u16, 4, 5, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 27, 30, 34, 40,
            ] {
                let buf = render_to_buffer(st, w, h, ColorMode::TrueColor);
                if st.mode != InputMode::Normal || w < 120 {
                    continue;
                }
                let text = buffer_to_string(&buf);
                let top = text.matches('┌').count();
                let bottom = text.matches('└').count();
                assert_eq!(top, bottom, "{name} {w}x{h}:\n{text}");
            }
        }
    }
}

/// I9: Settings follows `tui/07` item by item (columns from the template's
/// grids: header gap 3ch, boxes 1.55 : 1 with a 2ch gap, rows 2/18/15/1fr,
/// doctor 2ch/1fr, data 10/12/1fr).
#[test]
fn settings_screen_follows_the_template() {
    use ratatui::style::Modifier;
    let mut st = design_state();
    st.tab = Tab::Settings;
    st.mode = InputMode::ValueEdit;
    st.edit_draft = "10".into();
    let buf = render_to_buffer(&st, 164, 34, ColorMode::TrueColor);
    let text = buffer_to_string(&buf);
    let sym = |x: u16, y: u16| buf.cell((x, y)).unwrap().symbol().to_string();
    let row = |y: u16| -> String { (0..164).map(|x| sym(x, y)).collect() };
    let fg = |x: u16, y: u16| buf.cell((x, y)).unwrap().fg;
    let bg = |x: u16, y: u16| buf.cell((x, y)).unwrap().bg;
    let left = |y: u16| -> String { (0..98).map(|x| sym(x, y)).collect() };

    assert!(
        row(1).starts_with("  Settings   ~/.claude/watchkeeper/config"),
        "{text}"
    );
    assert!(row(1).ends_with("• changed from the default  "), "{text}");
    assert_eq!(fg(136, 1), design_rgb("accent"));

    // The list box 2..97, the right column 100..161.
    assert_eq!((sym(2, 2), sym(97, 2)), ("┌".into(), "┐".into()), "{text}");
    assert!(buf.cell((4, 2)).unwrap().modifier.contains(Modifier::BOLD));
    assert_eq!(sym(2, 32), "└", "{text}");
    // Groups at column 4, a blank row before signals and logbook.
    assert!(left(3).starts_with("  │ watch "), "{text}");
    assert_eq!(find_cell(&buf, "stale_minutes"), (7, 4));
    assert_eq!(find_cell(&buf, "15 "), (26, 4));
    assert_eq!(find_cell(&buf, "mark a session stale").0, 42);
    assert_eq!(left(6).trim_matches(|c| c == ' ' || c == '│'), "", "{text}");
    assert_eq!(find_cell(&buf, "signals  ").1, 7);
    assert_eq!(
        left(15).trim_matches(|c| c == ' ' || c == '│'),
        "",
        "{text}"
    );
    assert_eq!(find_cell(&buf, "logbook_after").1, 17);
    // Changed: an accent `•`; the value stays in the text colour.
    assert_eq!((sym(4, 8), fg(4, 8)), ("•".into(), design_rgb("accent")));
    assert_eq!(fg(26, 8), design_rgb("text"));
    // Selected and editing: `▶`, bold key, the value in an accent box.
    assert_eq!((sym(4, 9), fg(4, 9)), ("▶".into(), design_rgb("accent")));
    assert!(buf.cell((7, 9)).unwrap().modifier.contains(Modifier::BOLD));
    assert_eq!(
        (bg(3, 9), bg(96, 9)),
        (design_rgb("selection"), design_rgb("selection"))
    );
    assert_eq!((sym(26, 9), fg(26, 9)), ("│".into(), design_rgb("accent")));
    assert_eq!(find_cell(&buf, "10█│"), (27, 9));
    // The dashed rule and the hint at the bottom of the box.
    assert_eq!(
        (sym(3, 30), sym(96, 30)),
        ("╌".into(), "╌".into()),
        "{text}"
    );
    assert_eq!(
        find_cell(
            &buf,
            "editing notify_after · default 10 · ↵ save · esc cancel"
        ),
        (4, 31)
    );
    assert_eq!(fg(4, 31), design_rgb("text_dim"));

    // Doctor: as tall as its rows, `!` and its detail wrapped below.
    assert_eq!(
        (sym(100, 2), sym(161, 2)),
        ("┌".into(), "┐".into()),
        "{text}"
    );
    assert!(row(2).contains("checked 14:31"), "{text}");
    assert_eq!(find_cell(&buf, "Claude Code lists sessions"), (105, 3));
    assert_eq!((sym(102, 3), fg(102, 3)), ("✓".into(), design_rgb("done")));
    let (_, warn) = find_cell(&buf, "2 sessions started before install");
    assert_eq!(
        (sym(102, warn), fg(102, warn)),
        ("!".into(), design_rgb("accent"))
    );
    assert_eq!(fg(105, warn), design_rgb("accent"));
    assert_eq!(find_cell(&buf, "they show up fully").0, 105);
    assert_eq!(fg(105, warn + 1), design_rgb("text_dim"));
    let doctor_end = (warn + 1..34).find(|y| sym(100, *y) == "└").unwrap();
    assert!(doctor_end <= warn + 3, "{text}");
    // Data: a blank row, then 10/12/1fr.
    assert_eq!(sym(100, doctor_end + 2), "┌", "{text}");
    let (sx, sy) = find_cell(&buf, "sessions  ");
    assert_eq!((sx, sy), (102, doctor_end + 3), "{text}");
    assert_eq!(find_cell(&buf, "8 files"), (113, sy));
    assert_eq!(find_cell(&buf, "deleted after 7 days"), (126, sy));
    assert_eq!(fg(126, sy), design_rgb("text_muted"));
}

/// I6 (the bar matches what every shown key does): while a text field takes
/// the keys, `q`, `d`, `o`, `r`... type into it, so the bar names only what
/// `↵` and `esc` do there and the chips that need other keys go.
#[test]
fn typing_shows_only_the_keys_that_work_while_typing() {
    for (w, h) in [(164u16, 34u16), (100, 30)] {
        let mut st = design_state();
        st.tab = Tab::Settings;
        st.mode = InputMode::ValueEdit;
        st.edit_draft = "10".into();
        let text = screen_text(&st, w, h);
        let bar = text.lines().last().unwrap();
        assert!(
            bar.contains("↵  save") && bar.contains("esc  cancel"),
            "{w}: {bar}"
        );
        for gone in ["quit", "default", "recheck", "setting", "row"] {
            assert!(!bar.contains(gone), "{w}: {gone} in {bar}");
        }
        assert!(!text.contains("open the config file"), "{w}:\n{text}");
        assert!(!text.contains("r again"), "{w}:\n{text}");

        let mut st = design_state();
        st.tab = Tab::Logbook;
        st.mode = InputMode::Filter;
        st.logbook_filter = "api".into();
        let text = screen_text(&st, w, h);
        let bar = text.lines().last().unwrap();
        assert!(
            bar.contains("↵  search") && bar.contains("esc  cancel"),
            "{w}: {bar}"
        );
        assert!(
            !bar.contains("quit") && !bar.contains("copy resume"),
            "{w}: {bar}"
        );

        let mut st = design_state();
        st.mode = InputMode::Filter;
        st.watch_filter = "api".into();
        let text = screen_text(&st, w, h);
        let bar = text.lines().last().unwrap();
        assert!(
            bar.contains("↵  keep filter") && bar.contains("esc  clear filter"),
            "{w}: {bar}"
        );
        assert!(!bar.contains("quit") && !bar.contains("jump"), "{w}: {bar}");
    }
}

/// M12: at 80×24 Signals and Settings keep whole words: a column with no
/// room for its words goes (the reason, the channels, the description)
/// instead of showing a stub.
#[test]
fn compact_signals_and_settings_keep_whole_words() {
    let mut st = design_state();
    st.tab = Tab::Signals;
    let text = screen_text(&st, 80, 24);
    assert!(text.contains("first ping  "), "{text}");
    assert!(text.contains("docs           needs you,"), "{text}");

    st.tab = Tab::Settings;
    let text = screen_text(&st, 80, 24);
    let row = text.lines().find(|l| l.contains("stale_minutes")).unwrap();
    let left: String = row.chars().take(46).collect();
    assert!(!left.contains('…'), "{row}");
    assert!(text.contains("stale_minutes      15"), "{text}");
    // The data notes go rather than show a letter; a check's detail goes
    // rather than end mid-word; the doctor gives way whole checks.
    let data = text
        .lines()
        .find(|l| l.contains("sessions   8 files"))
        .unwrap();
    assert!(!data.contains('…'), "{data}");
    assert!(!text.contains("allo…"), "{text}");
    // Short of room, the check that needs you comes first and whole.
    assert!(text.contains("!  2 sessions started"), "{text}");
    assert!(text.contains("they show up fully"), "{text}");
    assert!(text.contains("··· "), "{text}");
}

/// M12: Help at 80×24 lists every global key (in rows of pairs when a row
/// each doesn't fit).
#[test]
fn help_at_80x24_lists_every_global_key() {
    let mut st = design_state();
    st.mode = InputMode::Help;
    let text = screen_text(&st, 80, 24);
    for (k, desc) in tokens::keys::GLOBAL {
        assert!(text.contains(&format!("{k} {desc}")), "{k} {desc}:\n{text}");
    }
    assert!(text.contains("mute pings for this session"), "{text}");
}

/// Rule 10: a 90-minute step reads `1h 30m` on the 06 track, as M6 shows
/// it on the Watch screen.
#[test]
fn step_minutes_read_like_every_other_time() {
    let mut st = design_state();
    st.tab = Tab::Signals;
    let text = screen_text(&st, 164, 34);
    let mins = text.lines().find(|l| l.contains("10m ")).unwrap();
    assert!(mins.contains("30m") && mins.contains("1h 30m"), "{text}");
    assert!(!text.contains("90m"), "{text}");
}

/// Round 3: off a Mac, a sent ping's desktop channel says "Desktop" on the
/// Watch preview, the Session pings and the Signals sent rows (the fixture
/// is a Mac's, so the goldens say "Mac").
#[test]
fn sent_desktop_pings_are_named_for_the_platform() {
    let mut st = design_state();
    st.is_mac = false;
    let watch = screen_text(&st, 164, 34);
    assert!(watch.contains("→ Desktop, Slack"), "{watch}");
    assert!(!watch.contains("→ Mac"), "{watch}");

    st.open_sid = Some(st.data.sessions[0].sid.clone());
    st.detail_sid = st.data.sessions[0].sid.clone();
    let session = screen_text(&st, 164, 34);
    assert!(session.contains("sent to Desktop, Slack"), "{session}");
    assert!(!session.contains("sent to Mac"), "{session}");

    st.open_sid = None;
    st.tab = Tab::Signals;
    let signals = screen_text(&st, 164, 34);
    let row = signals.lines().find(|l| l.contains("14:30  docs")).unwrap();
    assert!(row.contains("Desktop") && !row.contains("Mac"), "{row}");
}
