//! Full-width Signals screen (`06-signals.png`).

use super::{chip, fit_rows, pad_right, stack, sty, titled_box, truncate_chars, visible_keys};
use crate::model::{format_hhmm, ScheduledItem, SentItem, SessionItem, StateKind};
use crate::state::{AppState, SignalsFocus};
use crate::tokens::{self, ColorMode};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::Modifier,
    text::{Line, Span},
    widgets::{Paragraph, Widget},
};
use wk_core::fmt::age;

pub fn render_full(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    if area.height < 6 || area.width < 40 {
        return;
    }
    // The strip, then two columns 2 in from the edges and 2 apart (`tui/06`).
    render_status_strip(
        state,
        Rect {
            x: area.x + 1,
            width: area.width - 2,
            height: 1,
            ..area
        },
        buf,
        mode,
    );
    let body = Rect {
        x: area.x + 2,
        y: area.y + 1,
        width: area.width - 4,
        height: area.height - 1,
    };
    let left_w = body.width.saturating_sub(2) / 2;
    let left = Rect {
        width: left_w,
        ..body
    };
    let right = Rect {
        x: body.x + left_w + 2,
        width: body.width - left_w - 2,
        ..body
    };
    render_left_column(state, left, buf, mode);
    render_right_column(state, right, buf, mode);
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
        " Signals",
        sty(tokens::color::TEXT, None, mode).add_modifier(Modifier::BOLD),
    )];
    // `gap: 0 3ch` in the template.
    left.push(Span::raw("   "));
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
    let cw = usize::from(area.width.saturating_sub(4));
    let boxes = [
        (
            "channels",
            channel_lines(state, mode),
            channel_selected(state),
        ),
        ("when to ping", when_lines(state, cw, mode), None),
        (
            "limits",
            limit_lines(state, cw, mode),
            limit_selected(state),
        ),
        ("what Slack receives", preview_lines(state, mode), None),
    ];
    let heights: Vec<u16> = boxes.iter().map(|b| b.1.len() as u16 + 2).collect();
    for (rect, (title, lines, selected)) in stack(area, &heights).into_iter().zip(boxes) {
        titled_box(title.to_string(), lines, selected, rect, buf, mode);
    }
}

/// The selected channel row while the channels box has the focus.
fn channel_selected(state: &AppState) -> Option<usize> {
    (state.signals_focus == SignalsFocus::Channels && !state.data.signals.channels.is_empty())
        .then_some(state.signals_channel_idx)
}

/// The `message` row while the limits box has the focus.
fn limit_selected(state: &AppState) -> Option<usize> {
    (state.signals_focus == SignalsFocus::Limits).then_some(0)
}

/// `[x] Mac  sound Glass  ✓ test reached you 09:02`: 4/16/15/1fr, 1 apart,
/// in the agent's channel order.
fn channel_lines(state: &AppState, mode: ColorMode) -> Vec<Line<'static>> {
    let sig = &state.data.signals;
    let s = |c| sty(c, None, mode);
    sig.channels
        .iter()
        .map(|c| {
            let check = if c.on { "[x]" } else { "[ ]" };
            let check_col = if c.on {
                tokens::color::ACCENT
            } else {
                tokens::color::TEXT_DIM
            };
            let (target, status): (String, Vec<Span<'static>>) = if c.id == "slack" {
                let target = sig.slack_channel.clone().unwrap_or_default();
                // M8: app mode keeps the app's tokens, not a webhook link.
                let kept = if sig.slack_mode == "app" {
                    "app tokens"
                } else {
                    "link"
                };
                let status = if sig.slack_connected {
                    match sig.slack_stored_in.as_deref() {
                        Some("keychain") => Some(wk_core::copy::DOCTOR_SLACK_IN_KEYCHAIN),
                        Some("file") => Some(wk_core::copy::DOCTOR_SLACK_IN_FILE),
                        _ => None,
                    }
                    .map(|w| {
                        vec![
                            Span::styled(tokens::glyph::SENT, s(tokens::color::DONE)),
                            Span::styled(format!(" {kept} kept {w}"), s(tokens::color::TEXT_DIM)),
                        ]
                    })
                    .unwrap_or_default()
                } else if state.key_works("s") {
                    vec![Span::styled("s set up Slack", s(tokens::color::TEXT_DIM))]
                } else {
                    Vec::new()
                };
                (target, status)
            } else {
                let status = match sig.last_test_at {
                    Some(at) => vec![
                        Span::styled(tokens::glyph::SENT, s(tokens::color::DONE)),
                        Span::styled(
                            format!(
                                " test reached you {}",
                                format_hhmm(at, state.tz_offset_secs)
                            ),
                            s(tokens::color::TEXT_DIM),
                        ),
                    ],
                    None if state.key_works("t") => {
                        vec![Span::styled("t send a test", s(tokens::color::TEXT_DIM))]
                    }
                    None => Vec::new(),
                };
                (format!("sound {}", state.notify_sound()), status)
            };
            let mut spans = vec![
                Span::styled(pad_right(check, 5), s(check_col)),
                Span::styled(pad_right(&c.label, 17), s(tokens::color::TEXT)),
                Span::styled(pad_right(&target, 16), s(tokens::color::TEXT_MUTED)),
            ];
            spans.extend(status);
            Line::from(spans)
        })
        .collect()
}

/// The triggers, the step track (3 rows) and `when done` (13ch label).
fn when_lines(state: &AppState, cw: usize, mode: ColorMode) -> Vec<Line<'static>> {
    let s = |c| sty(c, None, mode);
    let mut lines = vec![Line::from(vec![
        Span::styled("a session that ", s(tokens::color::TEXT_MUTED)),
        Span::styled(
            format!("{} needs you", tokens::state::NEEDS_YOU_GLYPH),
            s(tokens::color::NEEDS_YOU),
        ),
        Span::styled(", is ", s(tokens::color::TEXT_MUTED)),
        Span::styled(
            format!("{} blocked", tokens::state::BLOCKED_GLYPH),
            s(tokens::color::BLOCKED),
        ),
        Span::styled(
            " or shows a permission prompt",
            s(tokens::color::TEXT_MUTED),
        ),
    ])];
    let (track, minutes, kinds, dots) = timeline(&state.ping_minutes(), cw);
    if !track.is_empty() {
        lines.push(Line::from(
            track
                .chars()
                .enumerate()
                .map(|(i, ch)| {
                    let col = if dots.contains(&i) {
                        tokens::color::ACCENT
                    } else {
                        tokens::color::TEXT_FAINT
                    };
                    Span::styled(ch.to_string(), s(col))
                })
                .collect::<Vec<_>>(),
        ));
        lines.push(Line::from(Span::styled(minutes, s(tokens::color::TEXT))));
        lines.push(Line::from(Span::styled(kinds, s(tokens::color::TEXT_DIM))));
    }
    let done = state.notify_done();
    lines.push(Line::from(vec![
        Span::styled(pad_right("when done", 14), s(tokens::color::TEXT_DIM)),
        Span::styled(
            if done { "on" } else { "off" },
            s(if done {
                tokens::color::DONE
            } else {
                tokens::color::TEXT_MUTED
            }),
        ),
        Span::styled(
            if done {
                " · d turns it off"
            } else {
                " · d turns it on"
            },
            s(tokens::color::TEXT_DIM),
        ),
    ]));
    lines
}

/// `message`, `daily cap`, `quiet hours`, `after sleep` (13ch labels); the
/// cap draws one cell per ping of the day while they fit.
fn limit_lines(state: &AppState, cw: usize, mode: ColorMode) -> Vec<Line<'static>> {
    let s = |c| sty(c, None, mode);
    let sig = &state.data.signals;
    let label = |t: &str| Span::styled(pad_right(t, 14), s(tokens::color::TEXT_DIM));
    let minimal = state.notify_minimal();
    let (on, off) = (tokens::color::ACCENT, tokens::color::TEXT_MUTED);
    let used = format!(" {} of {} used", sig.sent_today, sig.daily_max);
    let room = cw.saturating_sub(14 + used.chars().count());
    let max = sig.daily_max as usize;
    let cells = max.min(room);
    let filled = (sig.sent_today as usize * cells)
        .checked_div(max)
        .unwrap_or(0)
        .min(cells);
    let quiet = match state.quiet_hours() {
        Some((f, t)) => format!("{f:02}:00 {} {t:02}:00", tokens::glyph::ARROW),
        None => "off".to_string(),
    };
    vec![
        Line::from(vec![
            label("message"),
            Span::styled(
                format!(
                    "{} mission",
                    if minimal {
                        tokens::state::IDLE_GLYPH
                    } else {
                        tokens::state::WORKING_GLYPH
                    }
                ),
                s(if minimal { off } else { on }),
            ),
            Span::styled(" folder, mission, next step ", s(tokens::color::TEXT_DIM)),
            Span::styled(
                format!(
                    "{} minimal",
                    if minimal {
                        tokens::state::WORKING_GLYPH
                    } else {
                        tokens::state::IDLE_GLYPH
                    }
                ),
                s(if minimal { on } else { off }),
            ),
            Span::styled(" folder only", s(tokens::color::TEXT_DIM)),
        ]),
        Line::from(vec![
            label("daily cap"),
            Span::styled(
                tokens::glyph::METER_FULL.repeat(filled),
                s(tokens::color::ACCENT),
            ),
            Span::styled(
                tokens::glyph::METER_EMPTY.repeat(cells - filled),
                s(tokens::color::METER_EMPTY),
            ),
            Span::styled(used, s(tokens::color::TEXT)),
        ]),
        Line::from(vec![
            label("quiet hours"),
            Span::styled(quiet, s(tokens::color::TEXT)),
        ]),
        Line::from(vec![
            label("after sleep"),
            Span::styled(
                "one message per waiting session at most",
                s(tokens::color::TEXT_MUTED),
            ),
        ]),
    ]
}

/// What Slack would get, then the privacy line. In app mode that is the
/// Slack app's message while the agent runs. With the agent down it is what
/// the bash timers send (RF-31): `dispatch.sh` posts the webhook words
/// through a kept webhook link, and nothing without one.
fn preview_lines(state: &AppState, mode: ColorMode) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let sig = &state.data.signals;
    let app = sig.slack_mode == "app";
    let file = preview_file(state);
    if file.is_some() && app && !state.connected && sig.slack_fallback != Some(true) {
        lines.push(Line::from(Span::styled(
            wk_core::copy::PREVIEW_SLACK_WAITS,
            sty(tokens::color::TEXT_MUTED, None, mode),
        )));
    } else if let Some(file) = file.as_ref().filter(|_| app && state.connected) {
        lines.extend(
            app_preview(file, state.now, state.notify_minimal())
                .into_iter()
                .map(|t| Line::from(Span::styled(t, sty(tokens::color::TEXT, None, mode)))),
        );
    } else if let Some(file) = &file {
        let w = wk_core::notify::words(file, state.now, state.notify_minimal());
        let mission = w
            .slack_mission
            .as_ref()
            .map(|m| format!(" · {m}"))
            .unwrap_or_default();
        lines.push(Line::from(Span::styled(
            format!(
                "{} {}{mission} — {}, waiting {}",
                w.icon, w.folder, w.what, w.ago
            ),
            sty(tokens::color::TEXT, None, mode),
        )));
        if let Some(next) = &w.next {
            lines.push(Line::from(Span::styled(
                format!("Next: {next}"),
                sty(tokens::color::TEXT, None, mode),
            )));
        }
    }
    lines.push(Line::from(Span::styled(
        "never your prompts, the transcript or your code",
        sty(tokens::color::TEXT_DIM, None, mode),
    )));
    lines
}

/// The Slack app's first ping (`slack_app::first_ping_payload`, the agent's
/// composer in app mode) as plain lines: the header and next step, then the
/// context line. The Mute button is left out: it goes only while Socket Mode
/// is connected, which the terminal app can't see.
fn app_preview(
    file: &serde_json::Map<String, serde_json::Value>,
    now: i64,
    minimal: bool,
) -> Vec<String> {
    let payload = wk_core::slack_app::first_ping_payload("", None, file, now, minimal);
    let blocks = payload["blocks"].as_array().cloned().unwrap_or_default();
    let mut lines = Vec::new();
    for (i, b) in blocks.iter().enumerate() {
        let text = match b["type"].as_str() {
            Some("section") => b["text"]["text"].as_str(),
            Some("context") => b["elements"][0]["text"].as_str(),
            _ => None,
        };
        let Some(text) = text else { continue };
        // Slack's markup: the folder in bold, and `&`, `<`, `>` escaped.
        let text = if i == 0 {
            text.replacen('*', "", 2)
        } else {
            text.to_string()
        };
        let text = text
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&");
        lines.extend(text.lines().map(str::to_string));
    }
    lines
}

/// The session file the preview is composed from: the session that needs you
/// (one waiting on a question before a permission prompt, as the Mac app
/// picks it), else neutral words. `None` with no steps configured.
fn preview_file(state: &AppState) -> Option<serde_json::Map<String, serde_json::Value>> {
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
            // `reason` and the tab label matter only to the Slack app's words.
            serde_json::json!({"cwd": cwd, "state": "needs-you", "mission": mission,
                "next": s.next, "reason": s.reason,
                "terminal": {"label": s.terminal_label}})
        }
        None => serde_json::json!({"cwd": copy::PREVIEW_FOLDER, "state": "needs-you",
            "mission": copy::PREVIEW_MISSION, "next": copy::PREVIEW_NEXT}),
    };
    file["updated_at"] = (state.now - (first * 60) as i64).into();
    match file {
        serde_json::Value::Object(m) => Some(m),
        _ => None,
    }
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
    // Rule 10, the shared formatter: `10m`, `1h 30m`.
    let mins: Vec<String> = steps.iter().map(|m| minutes(*m)).collect();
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
            // Under its dot, or moved left as far as the edge needs.
            let at = (*p).min(width.saturating_sub(text.len()));
            if at >= used + usize::from(used > 0) && at + text.len() <= width {
                out.push_str(&" ".repeat(at - used));
                out.push_str(&text);
                used = at + text.len();
            }
        }
        out
    };
    let minutes = row(&|i| mins[i].clone());
    let kinds = row(&|i| kind(i).to_string());
    (track, minutes, kinds, dots)
}

/// Scheduled and sent today, each as tall as its rows (a long list ends in
/// "··· N more"), then the chips a blank row under them.
fn render_right_column(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let sig = &state.data.signals;
    let want_s = sig.scheduled.len().max(1);
    let want_t = sig.sent.len().max(1);
    // Two boxes' borders, the gap between them, and the chips under a gap.
    let room = usize::from(area.height).saturating_sub(4 + 1 + 2);
    let (rows_s, rows_t) = if want_s + want_t <= room {
        (want_s, want_t)
    } else {
        let s_rows = want_s.min(room.div_ceil(2)).max(1);
        (s_rows, room.saturating_sub(s_rows).min(want_t))
    };
    let mut heights = vec![rows_s as u16 + 2];
    if rows_t > 0 {
        heights.push(rows_t as u16 + 2);
    }
    let rects = stack(
        Rect {
            height: area.height.saturating_sub(2),
            ..area
        },
        &heights,
    );
    let mut bottom = area.y;
    if let Some(r) = rects.first() {
        let lines = scheduled_lines(state, r.width.saturating_sub(4), rows_s, mode);
        titled_box(
            format!("scheduled · {}", sig.scheduled.len()),
            lines,
            None,
            *r,
            buf,
            mode,
        );
        bottom = r.y + r.height;
    }
    if let Some(r) = rects.get(1) {
        let lines = sent_lines(state, r.width.saturating_sub(4), rows_t, mode);
        titled_box(
            format!("sent today · {}", sig.sent_today),
            lines,
            None,
            *r,
            buf,
            mode,
        );
        bottom = r.y + r.height;
    }
    if bottom + 1 < area.y + area.height {
        // Whole chips only: one that doesn't fit is left out.
        let mut spans = Vec::new();
        let mut used = 0usize;
        for (k, label, accent) in visible_keys(
            state,
            &[
                ("p", "pause for 1 hour", true),
                ("t", "send a test", false),
                ("s", "set up Slack again", false),
            ],
        ) {
            let c = chip(k, label, mode, accent);
            let n: usize = c.iter().map(|s| s.content.chars().count()).sum();
            if used + n.saturating_sub(2) > usize::from(area.width) {
                break;
            }
            used += n;
            spans.extend(c);
        }
        Paragraph::new(Line::from(spans)).render(
            Rect {
                y: bottom + 1,
                height: 1,
                ..area
            },
            buf,
        );
    }
}

/// `minutes` as every time on screen reads (rule 10): `wk_core::fmt::age`.
fn minutes(m: u64) -> String {
    age(i64::try_from(m.saturating_mul(60)).unwrap_or(i64::MAX))
}

/// A scheduled row's kind and reason in the design's words (`tui/06`), from
/// the agent's codes (§3): the first ping says why, a reminder its step, a
/// logbook entry the idle time. A code it doesn't know shows nothing.
pub fn scheduled_words(r: &ScheduledItem) -> (&'static str, String) {
    if r.kind == "logbook" {
        return ("logbook entry", format!("idle {}", minutes(r.minutes)));
    }
    let kind = if r.level <= 1 {
        "first ping"
    } else {
        "reminder"
    };
    let why = match r.why.as_str() {
        "catch_up" => "after quiet hours".to_string(),
        _ if r.level > 1 => minutes(r.minutes),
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
fn scheduled_lines(
    state: &AppState,
    width: u16,
    rows: usize,
    mode: ColorMode,
) -> Vec<Line<'static>> {
    let sig = &state.data.signals;
    if sig.scheduled.is_empty() {
        return vec![Line::from(Span::styled(
            "Nothing scheduled",
            sty(tokens::color::TEXT_DIM, None, mode),
        ))];
    }
    // Too narrow for the reason (compact): the kind takes what is left.
    let why_w = usize::from(width).saturating_sub(6 + 14 + 16 + 3);
    let kind_w = if why_w < 8 {
        usize::from(width).saturating_sub(6 + 14 + 3)
    } else {
        16
    };
    let lines = sig
        .scheduled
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
                Span::styled(
                    pad_right(&format_hhmm(r.at, state.tz_offset_secs), 7),
                    sty(time_col, None, mode),
                ),
                Span::styled(
                    pad_right(&r.folder, 15),
                    sty(tokens::color::TEXT, None, mode),
                ),
                Span::styled(
                    pad_right(&truncate_chars(kind, kind_w), kind_w + 1),
                    sty(tokens::color::TEXT, None, mode),
                ),
                Span::styled(
                    if why_w < 8 {
                        String::new()
                    } else {
                        truncate_chars(&why, why_w)
                    },
                    sty(tokens::color::TEXT_DIM, None, mode),
                ),
            ])
        })
        .collect();
    fit_rows(lines, rows, mode)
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
fn sent_lines(state: &AppState, width: u16, rows: usize, mode: ColorMode) -> Vec<Line<'static>> {
    let sig = &state.data.signals;
    if sig.sent.is_empty() {
        return vec![Line::from(Span::styled(
            "No notifications sent today",
            sty(tokens::color::TEXT_DIM, None, mode),
        ))];
    }
    let mut sorted: Vec<&SentItem> = sig.sent.iter().collect();
    sorted.sort_by_key(|r| std::cmp::Reverse(r.at));
    // Too narrow for the channels (compact): the words take their place.
    let with_channels = usize::from(width) >= 6 + 14 + 16 + 10 + 3;
    let desc_w = usize::from(width).saturating_sub(if with_channels {
        6 + 14 + 10 + 3
    } else {
        6 + 14 + 2
    });
    let lines = sorted
        .into_iter()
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
                .map(|c| crate::model::channel_word(c, state.is_mac))
                .collect();
            Line::from(vec![
                Span::styled(
                    pad_right(&format_hhmm(r.at, state.tz_offset_secs), 7),
                    sty(tokens::color::TEXT_DIM, None, mode),
                ),
                Span::styled(pad_right(&folder, 15), sty(col, None, mode)),
                Span::styled(desc, sty(col, None, mode)),
                Span::styled(answered, sty(tokens::color::DONE, None, mode)),
                Span::raw(if with_channels {
                    " ".repeat(pad + 1)
                } else {
                    String::new()
                }),
                Span::styled(
                    if with_channels {
                        truncate_chars(&chs.join(" "), 10)
                    } else {
                        String::new()
                    },
                    sty(tokens::color::TEXT_DIM, None, mode),
                ),
            ])
        })
        .collect();
    fit_rows(lines, rows, mode)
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
        // columns further right (56, its dot at 54). Rule 10: `1h 30m`.
        assert_eq!(
            mins,
            "      10m         30m                                 1h 30m"
        );
        assert_eq!(
            kinds,
            "      first       reminder                            reminder"
        );
    }

    #[test]
    fn a_label_near_the_edge_moves_left_instead_of_going() {
        let (_, minutes, kinds, dots) = timeline(&[10, 30, 90], 53);
        assert_eq!(dots.len(), 3);
        assert_eq!(kinds.matches("reminder").count(), 2, "{kinds:?}");
        assert!(kinds.chars().count() <= 53, "{kinds:?}");
        assert!(minutes.ends_with("1h 30m"), "{minutes:?}");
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
        assert!(mins.contains("1m") && mins.contains("2m") && mins.contains("2h"));
        // Narrow boxes and many steps: the dots stay, labels may go (a
        // track needs 2 columns a step and its two ends).
        for width in [8, 12, 30, 40] {
            check(&[10, 30, 90], width);
            check(&[5, 10, 15, 20, 25, 30, 35, 40, 45], width.max(20));
        }
    }
}
