//! Full-width Signals screen (`06-signals.png`).

use super::{boxed_block, chip, pad_right, sty, truncate_chars, visible_keys};
use crate::model::{format_hhmm, ScheduledItem, SentItem, SessionItem, StateKind};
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

/// What holds pings back, in the Mac app's order (Presentation.cards): the
/// agent down alone; else paused, the daily limit and quiet hours, the first
/// with its detail. Each is a (colour, words) pair; empty when pings go out.
pub fn hold_words(state: &AppState) -> Vec<(tokens::ColorToken, String)> {
    use wk_core::copy;
    let sig = &state.data.signals;
    let now = state.now;
    let clock = |at: i64| format_hhmm(at, state.tz_offset_secs);
    if !state.connected {
        return vec![
            (tokens::color::BLOCKED, copy::AGENT_DOWN_TITLE.to_string()),
            (
                tokens::color::TEXT_DIM,
                copy::DOCTOR_AGENT_DOWN_DETAIL.to_string(),
            ),
        ];
    }
    let mut out = Vec::new();
    if let Some(until) = sig.paused_until.filter(|u| *u > now) {
        out.push((tokens::color::ACCENT, copy::paused_until(&clock(until))));
        out.push((
            tokens::color::TEXT_DIM,
            copy::no_pings_for(&age(until - now)),
        ));
    }
    if sig.daily_max > 0 && sig.sent_today >= sig.daily_max {
        out.push((tokens::color::TEXT, copy::DAILY_LIMIT_TITLE.to_string()));
        if out.len() == 1 {
            out.push((
                tokens::color::TEXT_DIM,
                copy::DAILY_LIMIT_DETAIL.to_string(),
            ));
        }
    }
    if let Some(until) = sig.quiet_until.filter(|u| *u > now) {
        let first = out.is_empty();
        out.push((tokens::color::TEXT_MUTED, copy::quiet_until(&clock(until))));
        let folders: Vec<String> = sig.quiet_catchup.iter().map(|c| c.folder.clone()).collect();
        if let Some(c) = copy::quiet_catchup(&folders, &clock(until)).filter(|_| first) {
            out.push((tokens::color::TEXT_DIM, c));
        }
    }
    out
}

fn render_status_strip(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let holds = hold_words(state);
    let mut left = vec![Span::styled(
        " Signals  ",
        sty(tokens::color::TEXT, None, mode).add_modifier(Modifier::BOLD),
    )];
    if holds.is_empty() {
        left.push(Span::styled(
            format!("{} on ", tokens::state::WORKING_GLYPH),
            sty(tokens::color::DONE, None, mode),
        ));
        left.push(Span::styled(
            "· pings go out when a session has waited on you for a while",
            sty(tokens::color::TEXT_DIM, None, mode),
        ));
    } else {
        left.push(Span::styled(
            format!("{} ", tokens::state::WORKING_GLYPH),
            sty(holds[0].0, None, mode),
        ));
        for (i, (col, words)) in holds.into_iter().enumerate() {
            if i > 0 {
                left.push(Span::styled(
                    " · ",
                    sty(tokens::color::TEXT_DIM, None, mode),
                ));
            }
            left.push(Span::styled(words, sty(col, None, mode)));
        }
    }
    let right = "replying to a session cancels its pending pings ";
    let used: usize = left.iter().map(|s| s.content.chars().count()).sum();
    let mut spans = left;
    // The note on the right only while it fits.
    if used + right.chars().count() < usize::from(area.width) {
        let gap = usize::from(area.width) - used - right.chars().count();
        spans.push(Span::raw(" ".repeat(gap)));
        spans.push(Span::styled(
            right,
            sty(tokens::color::TEXT_DIM, None, mode),
        ));
    }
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

    let notify_done = state.notify_done();
    let done_word = if notify_done { "on" } else { "off" };
    let mut lines = vec![Line::from(vec![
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
    ])];
    let (track, minutes, kinds, dots) = timeline(
        &state.ping_minutes(),
        usize::from(inner.width).saturating_sub(2),
    );
    let mut track_spans = vec![Span::raw(" ")];
    for (i, ch) in track.chars().enumerate() {
        let col = if dots.contains(&i) {
            tokens::color::ACCENT
        } else {
            tokens::color::TEXT_FAINT
        };
        track_spans.push(Span::styled(ch.to_string(), sty(col, None, mode)));
    }
    lines.push(Line::from(track_spans));
    lines.push(Line::from(Span::styled(
        format!(" {minutes}"),
        sty(tokens::color::TEXT, None, mode),
    )));
    lines.push(Line::from(Span::styled(
        format!(" {kinds}"),
        sty(tokens::color::TEXT_DIM, None, mode),
    )));
    lines.push(Line::from(vec![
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
            if notify_done {
                "d turns it off"
            } else {
                "d turns it on"
            },
            sty(tokens::color::TEXT_DIM, None, mode),
        ),
    ]));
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

    let mut lines = Vec::new();
    if let Some(w) = preview_words(state) {
        let mission = w
            .slack_mission
            .as_ref()
            .map(|m| format!(" · {m}"))
            .unwrap_or_default();
        lines.push(Line::from(Span::styled(
            format!(
                " {} {}{mission} — {}, waiting {}",
                w.icon, w.folder, w.what, w.ago
            ),
            sty(tokens::color::TEXT, None, mode),
        )));
        if let Some(next) = &w.next {
            lines.push(Line::from(Span::styled(
                format!(" Next: {next}"),
                sty(tokens::color::TEXT, None, mode),
            )));
        }
    }
    lines.push(Line::from(Span::styled(
        " never your prompts, the transcript or your code",
        sty(tokens::color::TEXT_DIM, None, mode),
    )));
    Paragraph::new(lines).render(inner, buf);
}

/// What Slack would get for the first ping, from the agent's own composer
/// (`notify::words`, with `notify_detail`): for the session that needs you
/// (one waiting on a question before a permission prompt, as the Mac app
/// picks it), else the neutral words. `None` with no steps configured.
fn preview_words(state: &AppState) -> Option<wk_core::notify::Words> {
    use wk_core::copy;
    let first = *state.ping_minutes().first()?;
    let waiting: Vec<&SessionItem> = state
        .data
        .sessions
        .iter()
        .filter(|s| s.group == 1 && s.state == StateKind::NeedsYou)
        .collect();
    let session = waiting
        .iter()
        .find(|s| s.reason != "permission")
        .or_else(|| waiting.first());
    let mut file = match session {
        Some(s) => {
            let cwd = if s.cwd.is_empty() { &s.folder } else { &s.cwd };
            // The list shows "—" for a session without a mission.
            let mission = Some(s.mission.as_str()).filter(|m| !m.is_empty() && *m != "—");
            serde_json::json!({"cwd": cwd, "state": "needs-you", "mission": mission,
                "next": s.next})
        }
        None => serde_json::json!({"cwd": copy::PREVIEW_FOLDER, "state": "needs-you",
            "mission": copy::PREVIEW_MISSION, "next": copy::PREVIEW_NEXT}),
    };
    file["updated_at"] = (state.now - (first * 60) as i64).into();
    let file = file.as_object()?;
    Some(wk_core::notify::words(
        file,
        state.now,
        state.notify_minimal(),
    ))
}

/// The when-to-ping track (`tui/06`): one dot per configured step, placed by
/// its minutes on a 61-column track (narrower when the box is) and pushed
/// right of the last dot's labels; under each dot its minutes and
/// `first`/`reminder`. With no room for the labels the dots stay 2 apart and
/// a label that would overlap is left out; a dot never is.
/// Returns the track, the minutes row, the kinds row and the dots' columns.
pub fn timeline(steps: &[u64], width: usize) -> (String, String, String, Vec<usize>) {
    if steps.is_empty() || width < 3 {
        return Default::default();
    }
    let mins: Vec<String> = steps.iter().map(|m| format!("{m}m")).collect();
    let kind = |i: usize| if i == 0 { "first" } else { "reminder" };
    let track = width.min(61);
    let span = track.saturating_sub(7).max(1) as u64;
    let max = steps.iter().copied().max().unwrap_or(1).max(1);
    let place = |labels: bool| {
        let mut out = Vec::new();
        let mut min = 1usize;
        for (i, m) in steps.iter().enumerate() {
            let p = ((m.saturating_mul(span) / max) as usize).max(min);
            out.push(p);
            min = p + if labels {
                mins[i].len().max(kind(i).len()) + 1
            } else {
                2
            };
        }
        out
    };
    let mut dots = place(true);
    if dots.last().is_some_and(|l| l + 1 >= width) {
        dots = place(false);
    }
    let last = dots.last().copied().unwrap_or(0);
    let end = (last + 6).max(track - 1).min(width - 1).max(last + 1);
    let track: String = (0..=end)
        .map(|i| {
            if i == 0 {
                '├'
            } else if i == end {
                '▶'
            } else if dots.contains(&i) {
                '●'
            } else {
                '─'
            }
        })
        .collect();
    let row = |label: &dyn Fn(usize) -> String| {
        let mut out = String::new();
        let mut used = 0usize;
        for (i, p) in dots.iter().enumerate() {
            let text = label(i);
            let fits = *p >= used + usize::from(used > 0) && p + text.len() <= width;
            if fits {
                out.push_str(&" ".repeat(p - used));
                out.push_str(&text);
                used = p + text.len();
            }
        }
        out
    };
    let minutes = row(&|i| mins[i].clone());
    let kinds = row(&|i| kind(i).to_string());
    (track, minutes, kinds, dots)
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
    let sched_lines = scheduled_lines(state, sched_inner.width, mode);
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
    let sent_lines = sent_lines(state, sent_inner.width, mode);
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

/// A scheduled row's kind and reason in the design's words (`tui/06`), from
/// the agent's codes (§3): the first ping says why, a reminder its step, a
/// logbook entry the idle time. A code it doesn't know shows nothing.
pub fn scheduled_words(r: &ScheduledItem) -> (&'static str, String) {
    if r.kind == "logbook" {
        return ("logbook entry", format!("idle {}m", r.minutes));
    }
    let kind = if r.level <= 1 {
        "first ping"
    } else {
        "reminder"
    };
    let why = match r.why.as_str() {
        "catch_up" => "after quiet hours".to_string(),
        _ if r.level > 1 => format!("{}m", r.minutes),
        "permission" => "permission prompt".to_string(),
        "question" => "needs you".to_string(),
        "blocked" => "blocked".to_string(),
        "finishes" => "finished".to_string(),
        _ => String::new(),
    };
    (kind, why)
}

/// `14:39 billing  first ping  permission prompt`: 6/14/16/1fr, 1ch apart,
/// 1ch in from the border; only the next one's time in the accent colour.
fn scheduled_lines(state: &AppState, width: u16, mode: ColorMode) -> Vec<Line<'static>> {
    let sig = &state.data.signals;
    if sig.scheduled.is_empty() {
        return vec![Line::from(Span::styled(
            " Nothing scheduled",
            sty(tokens::color::TEXT_DIM, None, mode),
        ))];
    }
    let why_w = usize::from(width).saturating_sub(2 + 6 + 14 + 16 + 3);
    sig.scheduled
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let (kind, why) = scheduled_words(r);
            let time_col = if i == 0 {
                tokens::color::ACCENT
            } else {
                tokens::color::TEXT_MUTED
            };
            Line::from(vec![
                Span::raw(" "),
                Span::styled(
                    pad_right(&format_hhmm(r.at, state.tz_offset_secs), 7),
                    sty(time_col, None, mode),
                ),
                Span::styled(
                    pad_right(&r.folder, 15),
                    sty(tokens::color::TEXT, None, mode),
                ),
                Span::styled(pad_right(kind, 17), sty(tokens::color::TEXT, None, mode)),
                Span::styled(
                    truncate_chars(&why, why_w),
                    sty(tokens::color::TEXT_DIM, None, mode),
                ),
            ])
        })
        .collect()
}

/// `needs you, waiting 10m`: the state as the design says it and the wait;
/// a part the agent didn't send is left out.
fn sent_words(r: &SentItem) -> String {
    let state = match r.state.as_deref() {
        Some("needs-you") => Some("needs you"),
        Some("blocked") => Some("blocked"),
        Some("done") => Some("finished"),
        _ => None,
    };
    let wait = r.wait.map(|w| format!("waiting {}", age(w)));
    [state.map(str::to_string), wait]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ")
}

/// `14:30 docs  needs you, waiting 10m  Mac Slack`: 6/14/1fr/10ch, newest
/// first; a test row in the muted colour.
fn sent_lines(state: &AppState, width: u16, mode: ColorMode) -> Vec<Line<'static>> {
    let sig = &state.data.signals;
    if sig.sent.is_empty() {
        return vec![Line::from(Span::styled(
            " No notifications sent today",
            sty(tokens::color::TEXT_DIM, None, mode),
        ))];
    }
    let mut rows: Vec<&SentItem> = sig.sent.iter().collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.at));
    let desc_w = usize::from(width).saturating_sub(2 + 6 + 14 + 10 + 3);
    rows.into_iter()
        .map(|r| {
            let (folder, desc, col) = if r.is_test {
                (
                    "test".to_string(),
                    "test notification".to_string(),
                    tokens::color::TEXT_MUTED,
                )
            } else {
                (
                    r.folder.clone().unwrap_or_default(),
                    sent_words(r),
                    tokens::color::TEXT,
                )
            };
            let answered = r
                .answered_at
                .map(|at| {
                    format!(
                        "{} answered {}",
                        tokens::glyph::SENT,
                        format_hhmm(at, state.tz_offset_secs)
                    )
                })
                .unwrap_or_default();
            let desc = truncate_chars(&desc, desc_w);
            let room = desc_w.saturating_sub(desc.chars().count() + 1);
            let answered = if answered.is_empty() || room == 0 {
                String::new()
            } else {
                format!(" {}", truncate_chars(&answered, room))
            };
            let pad = desc_w.saturating_sub(desc.chars().count() + answered.chars().count());
            let chs: Vec<&str> = r
                .channels
                .iter()
                .map(|c| crate::model::channel_word(c))
                .collect();
            Line::from(vec![
                Span::raw(" "),
                Span::styled(
                    pad_right(&format_hhmm(r.at, state.tz_offset_secs), 7),
                    sty(tokens::color::TEXT_DIM, None, mode),
                ),
                Span::styled(pad_right(&folder, 15), sty(col, None, mode)),
                Span::styled(desc, sty(col, None, mode)),
                Span::styled(answered, sty(tokens::color::DONE, None, mode)),
                Span::raw(" ".repeat(pad + 1)),
                Span::styled(
                    truncate_chars(&chs.join(" "), 10),
                    sty(tokens::color::TEXT_DIM, None, mode),
                ),
            ])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::timeline;

    /// Every step gets its dot, in order, inside the width; labels never
    /// overlap or run past it.
    fn check(steps: &[u64], width: usize) -> (String, String, String) {
        let (track, mins, kinds, dots) = timeline(steps, width);
        assert_eq!(dots.len(), steps.len(), "{steps:?} at {width}");
        assert_eq!(track.matches('●').count(), steps.len(), "{track}");
        assert!(dots.windows(2).all(|w| w[0] < w[1]), "{dots:?}");
        for row in [&track, &mins, &kinds] {
            assert!(row.chars().count() <= width, "{row:?} at {width}");
        }
        (track, mins, kinds)
    }

    #[test]
    fn the_design_steps_sit_where_the_template_has_them() {
        let (track, mins, kinds) = check(&[10, 30, 90], 72);
        assert_eq!(
            track,
            "├─────●───────────●───────────────────────────────────●─────▶"
        );
        // Each label starts under its dot; the template has the last two
        // columns further right (56, its dot at 54).
        assert_eq!(
            mins,
            "      10m         30m                                 90m"
        );
        assert_eq!(
            kinds,
            "      first       reminder                            reminder"
        );
    }

    #[test]
    fn any_number_of_steps_keeps_every_dot() {
        assert_eq!(timeline(&[], 72).3, Vec::<usize>::new());
        let (_, mins, kinds) = check(&[25], 72);
        assert_eq!((mins.trim(), kinds.trim()), ("25m", "first"));
        let (_, mins, _) = check(&[10, 12, 15], 72);
        for m in ["10m", "12m", "15m"] {
            assert!(mins.contains(m), "{mins}");
        }
        let (_, mins, _) = check(&[1, 2, 120], 72);
        assert!(mins.contains("1m") && mins.contains("2m") && mins.contains("120m"));
        // Narrow boxes and many steps: the dots stay, labels may go (a
        // track needs 2 columns a step and its two ends).
        for width in [8, 12, 30, 40] {
            check(&[10, 30, 90], width);
            check(&[5, 10, 15, 20, 25, 30, 35, 40, 45], width.max(20));
        }
    }
}
