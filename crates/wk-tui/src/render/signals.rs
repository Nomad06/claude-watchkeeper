//! Full-width Signals screen (`06-signals.png`).

use super::{boxed_block, chip, pad_right, sty, truncate_chars, visible_keys};
use crate::model::format_hhmm;
use crate::state::{AppState, SignalsFocus};
use crate::tokens::{self, ColorMode};
use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Direction, Layout, Rect},
    style::Modifier,
    text::{Line, Span},
    widgets::{Paragraph, Widget},
};
use wk_core::fmt::age;

pub fn render_full(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    if area.height < 14 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(10)])
        .split(area);

    render_status_strip(state, chunks[0], buf, mode);

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(48), Constraint::Percentage(52)])
        .split(chunks[1]);

    render_left_column(state, cols[0], buf, mode);
    render_right_column(state, cols[1], buf, mode);
}

fn render_status_strip(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let sig = &state.data.signals;
    let (dot_col, state_word) = if sig.paused_until.is_some() {
        (tokens::color::STALE, "paused")
    } else if sig.quiet_until.is_some() {
        (tokens::color::TEXT_DIM, "quiet")
    } else {
        (tokens::color::DONE, "on")
    };
    let left = vec![
        Span::styled(
            " Signals  ",
            sty(tokens::color::TEXT, None, mode).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("{} ", tokens::state::WORKING_GLYPH),
            sty(dot_col, None, mode),
        ),
        Span::styled(
            format!("{state_word} "),
            sty(dot_col, None, mode).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            "· pings go out when a session has waited on you for a while",
            sty(tokens::color::TEXT_DIM, None, mode),
        ),
    ];
    let right = "replying to a session cancels its pending pings ";
    let used: usize = left.iter().map(|s| s.content.chars().count()).sum();
    let gap = usize::from(area.width).saturating_sub(used + right.chars().count());
    let mut spans = left;
    spans.push(Span::raw(" ".repeat(gap)));
    spans.push(Span::styled(
        right,
        sty(tokens::color::TEXT_DIM, None, mode),
    ));
    Paragraph::new(Line::from(spans)).render(area, buf);
}

fn render_left_column(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let outer = Rect {
        x: area.x + 1,
        y: area.y,
        width: area.width.saturating_sub(2),
        height: area.height,
    };
    let boxes = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(4),
            Constraint::Length(7),
            Constraint::Length(6),
            Constraint::Min(5),
        ])
        .split(outer);

    render_channels_box(state, boxes[0], buf, mode);
    render_when_to_ping_box(state, boxes[1], buf, mode);
    render_limits_box(state, boxes[2], buf, mode);
    render_slack_preview_box(state, boxes[3], buf, mode);
}

fn render_channels_box(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let focused = state.signals_focus == SignalsFocus::Channels;
    let border = if focused {
        tokens::color::ACCENT
    } else {
        tokens::color::BORDER
    };
    let block = boxed_block(
        Span::styled(" channels ", sty(tokens::color::TEXT, None, mode)),
        border,
        None,
        mode,
    );
    let inner = block.inner(area);
    block.render(area, buf);

    let sig = &state.data.signals;
    let desktop_on = sig
        .channels
        .iter()
        .find(|c| c.id == "desktop")
        .is_some_and(|c| c.on);
    let slack_on = sig
        .channels
        .iter()
        .find(|c| c.id == "slack")
        .is_some_and(|c| c.on);

    // The rows and the selection follow the agent's channel order.
    let picked = sig
        .channels
        .get(state.signals_channel_idx)
        .map(|c| c.id.as_str());
    let desktop_sel = focused && picked == Some("desktop");
    let slack_sel = focused && picked == Some("slack");
    let slack_first = sig.channels.first().is_some_and(|c| c.id == "slack");

    let d_check = if desktop_on { "[x]" } else { "[ ]" };
    let s_check = if slack_on { "[x]" } else { "[ ]" };
    let d_label = if state.is_mac { "Mac" } else { "Desktop" };
    let test_note = sig
        .last_test_at
        .map(|at| {
            format!(
                "{} test reached you {}",
                tokens::glyph::SENT,
                format_hhmm(at, state.tz_offset_secs)
            )
        })
        .unwrap_or_else(|| {
            if state.key_works("t") {
                "t send a test".to_string()
            } else {
                String::new()
            }
        });

    let slack_target = sig
        .slack_channel
        .as_deref()
        .unwrap_or(if sig.slack_connected {
            "webhook linked"
        } else {
            "not linked"
        });
    // Where the link is, as the agent says (§3 `stored_in`); nothing when
    // it doesn't say.
    let slack_store = if sig.slack_connected {
        match sig.slack_stored_in.as_deref() {
            Some("keychain") => format!(
                "{} link kept {}",
                tokens::glyph::SENT,
                wk_core::copy::DOCTOR_SLACK_IN_KEYCHAIN
            ),
            Some("file") => format!(
                "{} link kept {}",
                tokens::glyph::SENT,
                wk_core::copy::DOCTOR_SLACK_IN_FILE
            ),
            _ => String::new(),
        }
    } else {
        "s set up Slack".to_string()
    };

    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                if desktop_sel {
                    format!(" {} ", tokens::glyph::SELECTED)
                } else {
                    "   ".into()
                },
                sty(tokens::color::ACCENT, None, mode),
            ),
            Span::styled(
                format!("{d_check} "),
                sty(
                    if desktop_on {
                        tokens::color::ACCENT
                    } else {
                        tokens::color::TEXT_DIM
                    },
                    None,
                    mode,
                ),
            ),
            Span::styled(pad_right(d_label, 12), sty(tokens::color::TEXT, None, mode)),
            Span::styled(
                pad_right(&format!("sound {}", state.notify_sound()), 15),
                sty(tokens::color::TEXT_MUTED, None, mode),
            ),
            Span::styled(test_note, sty(tokens::color::DONE, None, mode)),
        ]),
        Line::from(vec![
            Span::styled(
                if slack_sel {
                    format!(" {} ", tokens::glyph::SELECTED)
                } else {
                    "   ".into()
                },
                sty(tokens::color::ACCENT, None, mode),
            ),
            Span::styled(
                format!("{s_check} "),
                sty(
                    if slack_on {
                        tokens::color::ACCENT
                    } else {
                        tokens::color::TEXT_DIM
                    },
                    None,
                    mode,
                ),
            ),
            Span::styled(pad_right("Slack", 12), sty(tokens::color::TEXT, None, mode)),
            Span::styled(
                pad_right(slack_target, 15),
                sty(tokens::color::TEXT_MUTED, None, mode),
            ),
            Span::styled(
                slack_store,
                sty(
                    if sig.slack_connected {
                        tokens::color::DONE
                    } else {
                        tokens::color::TEXT_DIM
                    },
                    None,
                    mode,
                ),
            ),
        ]),
    ];
    if slack_first {
        lines.reverse();
    }
    Paragraph::new(lines).render(inner, buf);
}

fn render_when_to_ping_box(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let block = boxed_block(
        Span::styled(" when to ping ", sty(tokens::color::TEXT, None, mode)),
        tokens::color::BORDER,
        None,
        mode,
    );
    let inner = block.inner(area);
    block.render(area, buf);

    let steps = state.ping_minutes();
    let step1 = steps.first().copied().unwrap_or(10);
    let step2 = steps.get(1).copied().unwrap_or(30);
    let step3 = steps.get(2).copied().unwrap_or(90);

    let notify_done = state.notify_done();
    let done_word = if notify_done { "on" } else { "off" };
    let lines = vec![
        Line::from(vec![
            Span::styled(
                " a session that ",
                sty(tokens::color::TEXT_MUTED, None, mode),
            ),
            Span::styled(
                format!("{} needs you", tokens::state::NEEDS_YOU_GLYPH),
                sty(tokens::color::NEEDS_YOU, None, mode),
            ),
            Span::styled(", is ", sty(tokens::color::TEXT_MUTED, None, mode)),
            Span::styled(
                format!("{} blocked", tokens::state::BLOCKED_GLYPH),
                sty(tokens::color::BLOCKED, None, mode),
            ),
            Span::styled(
                " or shows a permission prompt",
                sty(tokens::color::TEXT_MUTED, None, mode),
            ),
        ]),
        Line::from(vec![Span::styled(
            format!(
                " ├─────● {}───────● {}─────────────────────────● {} {} ",
                age((step1 * 60) as i64),
                age((step2 * 60) as i64),
                age((step3 * 60) as i64),
                tokens::glyph::ARROW
            ),
            sty(tokens::color::ACCENT, None, mode),
        )]),
        Line::from(Span::styled(
            "       first    reminder                   reminder",
            sty(tokens::color::TEXT_DIM, None, mode),
        )),
        Line::default(),
        Line::from(vec![
            Span::styled(" when done   ", sty(tokens::color::TEXT_DIM, None, mode)),
            Span::styled(
                format!("{done_word} · "),
                sty(
                    if notify_done {
                        tokens::color::DONE
                    } else {
                        tokens::color::TEXT
                    },
                    None,
                    mode,
                ),
            ),
            Span::styled(
                "d turns it on/off",
                sty(tokens::color::TEXT_DIM, None, mode),
            ),
        ]),
    ];
    Paragraph::new(lines).render(inner, buf);
}

fn render_limits_box(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let focused = state.signals_focus == SignalsFocus::Limits;
    let border = if focused {
        tokens::color::ACCENT
    } else {
        tokens::color::BORDER
    };
    let block = boxed_block(
        Span::styled(" limits ", sty(tokens::color::TEXT, None, mode)),
        border,
        None,
        mode,
    );
    let inner = block.inner(area);
    block.render(area, buf);

    let sig = &state.data.signals;
    let is_minimal = state.notify_minimal();
    let (m_glyph, f_glyph) = if is_minimal {
        (tokens::state::IDLE_GLYPH, tokens::state::WORKING_GLYPH)
    } else {
        (tokens::state::WORKING_GLYPH, tokens::state::IDLE_GLYPH)
    };
    let total_cells = 14usize;
    let filled = if sig.daily_max == 0 {
        0
    } else {
        ((sig.sent_today as usize * total_cells) / sig.daily_max as usize).min(total_cells)
    };
    let quiet = match state.quiet_hours() {
        Some((f, t)) => format!("{f:02}:00 {} {t:02}:00", tokens::glyph::ARROW),
        None => "off".to_string(),
    };

    let lines = vec![
        Line::from(vec![
            Span::styled(" message      ", sty(tokens::color::TEXT_DIM, None, mode)),
            Span::styled(
                format!("{m_glyph} mission "),
                sty(
                    if !is_minimal {
                        tokens::color::ACCENT
                    } else {
                        tokens::color::TEXT_DIM
                    },
                    None,
                    mode,
                ),
            ),
            Span::styled(
                "folder, mission, next step  ",
                sty(tokens::color::TEXT_DIM, None, mode),
            ),
            Span::styled(
                format!("{f_glyph} minimal "),
                sty(
                    if is_minimal {
                        tokens::color::ACCENT
                    } else {
                        tokens::color::TEXT_DIM
                    },
                    None,
                    mode,
                ),
            ),
            Span::styled("folder only", sty(tokens::color::TEXT_DIM, None, mode)),
        ]),
        Line::from(vec![
            Span::styled(" daily cap    ", sty(tokens::color::TEXT_DIM, None, mode)),
            Span::styled(
                tokens::glyph::METER_FULL.repeat(filled),
                sty(tokens::color::ACCENT, None, mode),
            ),
            Span::styled(
                tokens::glyph::METER_EMPTY.repeat(total_cells - filled),
                sty(tokens::color::METER_EMPTY, None, mode),
            ),
            Span::styled(
                format!(" {} of {} used", sig.sent_today, sig.daily_max),
                sty(tokens::color::TEXT_MUTED, None, mode),
            ),
        ]),
        Line::from(vec![
            Span::styled(" quiet hours  ", sty(tokens::color::TEXT_DIM, None, mode)),
            Span::styled(quiet, sty(tokens::color::TEXT, None, mode)),
        ]),
        Line::from(vec![
            Span::styled(" after sleep  ", sty(tokens::color::TEXT_DIM, None, mode)),
            Span::styled(
                "one message per waiting session at most",
                sty(tokens::color::TEXT_DIM, None, mode),
            ),
        ]),
    ];
    Paragraph::new(lines).render(inner, buf);
}

fn render_slack_preview_box(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let block = boxed_block(
        Span::styled(
            " what Slack receives ",
            sty(tokens::color::TEXT, None, mode),
        ),
        tokens::color::BORDER,
        None,
        mode,
    );
    let inner = block.inner(area);
    block.render(area, buf);

    let minimal = state.notify_minimal();
    let first_line = if minimal {
        " docs — needs you, waiting 10m"
    } else {
        " docs · update API reference — needs you, waiting 10m"
    };
    let second_line = if minimal {
        " (mission and next step hidden)"
    } else {
        " Next: approve the new endpoint table"
    };
    let lines = vec![
        Line::from(Span::styled(
            first_line,
            sty(tokens::color::TEXT, None, mode),
        )),
        Line::from(Span::styled(
            second_line,
            sty(tokens::color::TEXT_MUTED, None, mode),
        )),
        Line::from(Span::styled(
            " never your prompts, the transcript or your code",
            sty(tokens::color::TEXT_DIM, None, mode),
        )),
    ];
    Paragraph::new(lines).render(inner, buf);
}

fn render_right_column(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let outer = Rect {
        x: area.x,
        y: area.y,
        width: area.width.saturating_sub(1),
        height: area.height,
    };
    let boxes = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(7),
            Constraint::Min(9),
            Constraint::Length(3),
        ])
        .split(outer);

    let sig = &state.data.signals;
    let sched_block = boxed_block(
        Span::styled(
            format!(" scheduled · {} ", sig.scheduled.len()),
            sty(tokens::color::TEXT, None, mode),
        ),
        tokens::color::BORDER,
        None,
        mode,
    );
    let sched_inner = sched_block.inner(boxes[0]);
    sched_block.render(boxes[0], buf);
    let mut sched_lines = Vec::new();
    if sig.scheduled.is_empty() {
        sched_lines.push(Line::from(Span::styled(
            " Nothing scheduled",
            sty(tokens::color::TEXT_DIM, None, mode),
        )));
    } else {
        for r in sig.scheduled.iter().take(usize::from(sched_inner.height)) {
            let kind_txt = if r.kind == "logbook" {
                "logbook entry".to_string()
            } else if r.level <= 1 {
                "first ping".to_string()
            } else {
                "reminder".to_string()
            };
            sched_lines.push(Line::from(vec![
                Span::styled(
                    format!(" {} ", format_hhmm(r.at, state.tz_offset_secs)),
                    sty(tokens::color::ACCENT, None, mode),
                ),
                Span::styled(
                    pad_right(&r.folder, 15),
                    sty(tokens::color::TEXT, None, mode),
                ),
                Span::styled(
                    pad_right(&kind_txt, 15),
                    sty(tokens::color::TEXT_MUTED, None, mode),
                ),
                Span::styled(r.why.clone(), sty(tokens::color::TEXT_DIM, None, mode)),
            ]));
        }
    }
    Paragraph::new(sched_lines).render(sched_inner, buf);

    let sent_block = boxed_block(
        Span::styled(
            format!(" sent today · {} ", sig.sent_today),
            sty(tokens::color::TEXT, None, mode),
        ),
        tokens::color::BORDER,
        None,
        mode,
    );
    let sent_inner = sent_block.inner(boxes[1]);
    sent_block.render(boxes[1], buf);
    let mut sent_lines = Vec::new();
    if sig.sent.is_empty() {
        sent_lines.push(Line::from(Span::styled(
            " No notifications sent today",
            sty(tokens::color::TEXT_DIM, None, mode),
        )));
    } else {
        for r in sig.sent.iter().take(usize::from(sent_inner.height)) {
            let folder = r
                .folder
                .as_deref()
                .unwrap_or(if r.is_test { "test" } else { "—" });
            let desc = if r.is_test {
                "test notification".to_string()
            } else {
                let st = r.state.as_deref().unwrap_or("needs-you");
                let wait = r.wait.map(age).unwrap_or_else(|| "10m".into());
                format!("{}, waiting {wait}", st.replace('-', " "))
            };
            let ans = r
                .answered_at
                .map(|at| {
                    format!(
                        " {} answered {}",
                        tokens::glyph::SENT,
                        format_hhmm(at, state.tz_offset_secs)
                    )
                })
                .unwrap_or_default();
            let chs: Vec<&str> = r
                .channels
                .iter()
                .map(|c| crate::model::channel_word(c))
                .collect();
            let w_left = usize::from(sent_inner.width).saturating_sub(36);
            sent_lines.push(Line::from(vec![
                Span::styled(
                    format!(" {} ", format_hhmm(r.at, state.tz_offset_secs)),
                    sty(tokens::color::TEXT_DIM, None, mode),
                ),
                Span::styled(pad_right(folder, 15), sty(tokens::color::TEXT, None, mode)),
                Span::styled(
                    pad_right(
                        &truncate_chars(&format!("{desc}{ans}"), w_left),
                        w_left.max(12),
                    ),
                    sty(tokens::color::TEXT_MUTED, None, mode),
                ),
                Span::styled(chs.join(" "), sty(tokens::color::TEXT_DIM, None, mode)),
            ]));
        }
    }
    Paragraph::new(sent_lines).render(sent_inner, buf);

    let mut action_spans = vec![Span::raw(" ")];
    let pause_lbl = if sig.paused_until.is_some() {
        "resume pings"
    } else {
        "pause for 1 hour"
    };
    for (k, label, accent) in visible_keys(
        state,
        &[
            ("p", pause_lbl, true),
            ("t", "send a test", false),
            ("s", "set up Slack again", false),
        ],
    ) {
        action_spans.extend(chip(k, label, mode, accent));
    }
    Paragraph::new(Line::from(action_spans)).render(boxes[2], buf);
}
