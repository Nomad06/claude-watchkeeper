//! Full-width Watch screen (`tui/01-watch`, `width >= 120`).
//!
//! The page has a 2-column margin; the table band and the detail box span it,
//! with 1 column of padding inside the band, as in the template.

use super::{boxed_block, pad_right, sty, truncate_chars};
use crate::model::{display_dir, format_hhmm, PingStepItem, SessionItem, StateKind};
use crate::state::{AppState, GroupBy, InputMode};
use crate::tokens::{self, ColorMode};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Widget},
};
use wk_core::fmt::age;

/// Page margin, left and right.
const MARGIN: u16 = 2;
/// Space between table columns.
const GAP: usize = 2;

pub fn render_full(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    if area.height < 8 || area.width < 2 * MARGIN + 40 {
        return;
    }
    let page = Rect {
        x: area.x + MARGIN,
        y: area.y,
        width: area.width - 2 * MARGIN,
        height: area.height,
    };
    render_summary_bar(state, row(page, 0), buf, mode);
    render_table_header(row(page, 1), buf, mode);

    let body = Rect {
        y: page.y + 2,
        height: page.height - 2,
        ..page
    };
    if state.visible_watch_rows().is_empty() {
        render_empty_or_problem(state, body, buf, mode);
        return;
    }

    let detail = state.selected_session().map(|s| {
        let lines = preview_lines(state, &s, usize::from(page.width.saturating_sub(4)), mode);
        (s, lines)
    });
    // The detail box follows the table after one blank row; the table keeps
    // at least 4 rows and scrolls when the box would not fit under it.
    let table_rows = table_row_count(state) as u16;
    let box_h = detail
        .as_ref()
        .map(|(_, l)| l.len() as u16 + 2)
        .unwrap_or(0);
    let table_h = table_rows.min(body.height.saturating_sub(box_h + 1).max(4));
    render_session_table(
        state,
        Rect {
            height: table_h.min(body.height),
            ..body
        },
        buf,
        mode,
    );
    if let Some((s, lines)) = detail {
        let top = body.y + table_h + 1;
        let room = (body.y + body.height).saturating_sub(top);
        if room >= 5 {
            let r = Rect {
                y: top,
                height: box_h.min(room),
                ..body
            };
            render_preview_box(state, &s, lines, r, buf, mode);
        }
    }
}

fn row(r: Rect, dy: u16) -> Rect {
    Rect {
        y: r.y + dy,
        height: 1,
        ..r
    }
}

fn render_summary_bar(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let c = state.data.counts();
    let sep = || Span::raw("   ");
    let mut left = vec![
        Span::styled(
            format!("{} sessions", c.total),
            sty(tokens::color::TEXT, None, mode).add_modifier(Modifier::BOLD),
        ),
        sep(),
        Span::styled(
            format!(
                "{} {} need you",
                tokens::state::NEEDS_YOU_GLYPH,
                c.needs_you
            ),
            sty(tokens::color::NEEDS_YOU, None, mode),
        ),
        sep(),
        Span::styled(
            format!("{} {} blocked", tokens::state::BLOCKED_GLYPH, c.blocked),
            sty(tokens::color::BLOCKED, None, mode),
        ),
        sep(),
        Span::styled(
            format!("{} {} done", tokens::state::DONE_GLYPH, c.done),
            sty(tokens::color::DONE, None, mode),
        ),
        sep(),
        Span::styled(
            format!("{} {} idle", tokens::state::IDLE_GLYPH, c.idle),
            sty(tokens::color::IDLE, None, mode),
        ),
        sep(),
        Span::styled(
            format!("{} {} working", tokens::state::WORKING_GLYPH, c.working),
            sty(tokens::color::WORKING, None, mode),
        ),
        sep(),
        Span::styled(
            format!("{} {} stale", tokens::state::STALE_GLYPH, c.stale),
            sty(tokens::color::STALE, None, mode),
        ),
    ];
    // Spec §1: stale means the session hasn't changed for `stale_minutes`.
    if state.stale_minutes > 0 {
        left.push(Span::styled(
            format!(
                " hasn't changed for {}+",
                age(state.stale_minutes as i64 * 60)
            ),
            sty(tokens::color::TEXT_DIM, None, mode),
        ));
    }

    let group_word = match state.group_by {
        GroupBy::State => "state",
        GroupBy::Folder => "folder",
    };
    let filter_word = if state.mode == InputMode::Filter {
        format!("/{}_", state.watch_filter)
    } else if state.watch_filter.trim().is_empty() {
        "all".to_string()
    } else {
        state.watch_filter.clone()
    };
    let right_txt = format!("group: {group_word} ▾   filter: {filter_word}");
    let left_len: usize = left.iter().map(|s| s.content.chars().count()).sum();
    let gap = usize::from(area.width).saturating_sub(left_len + right_txt.chars().count());
    left.push(Span::raw(" ".repeat(gap)));
    left.push(Span::styled(
        right_txt,
        if state.mode == InputMode::Filter {
            sty(tokens::color::ACCENT, None, mode)
        } else {
            sty(tokens::color::TEXT_DIM, None, mode)
        },
    ));
    Paragraph::new(Line::from(left)).render(area, buf);
}

/// Column widths of the template grid: `2ch 13ch 6ch 14ch 1fr 1fr 22ch 5ch`.
#[derive(Clone, Copy)]
struct Cols {
    marker: usize,
    state: usize,
    age: usize,
    folder: usize,
    mission: usize,
    next: usize,
    pings: usize,
    id: usize,
}

fn compute_cols(band_width: u16) -> Cols {
    let inner = usize::from(band_width).saturating_sub(2);
    let (marker, state, age, folder, pings, id) = (2, 13, 6, 14, 22, 5);
    let fixed = marker + state + age + folder + pings + id + 7 * GAP;
    let flex = inner.saturating_sub(fixed).max(32);
    let mission = flex / 2;
    Cols {
        marker,
        state,
        age,
        folder,
        mission,
        next: flex - mission,
        pings,
        id,
    }
}

fn gap() -> Span<'static> {
    Span::raw(" ".repeat(GAP))
}

fn render_table_header(area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let cols = compute_cols(area.width);
    let style = match mode {
        ColorMode::NoColor => Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD),
        _ => Style::default()
            .fg(tokens::color::BACKGROUND.to_ratatui(mode))
            .bg(tokens::color::TEXT.to_ratatui(mode))
            .add_modifier(Modifier::BOLD),
    };
    let g = " ".repeat(GAP);
    let line = format!(
        " {}{g}{}{g}{}{g}{}{g}{}{g}{}{g}{}{g}{}",
        " ".repeat(cols.marker),
        pad_right("STATE", cols.state),
        pad_right("AGE", cols.age),
        pad_right("FOLDER", cols.folder),
        pad_right("MISSION", cols.mission),
        pad_right("NEXT", cols.next),
        pad_right("PINGS", cols.pings),
        pad_right("ID", cols.id),
    );
    let filled = pad_right(&line, usize::from(area.width));
    Paragraph::new(Line::from(Span::styled(filled, style))).render(area, buf);
}

/// The PINGS cell: sent steps (`✓10m ✓30m`), then ` · ` and the next one.
fn pings_cell(s: &SessionItem, now: i64, tz: Option<i32>) -> Vec<(String, tokens::ColorToken)> {
    if s.muted {
        return vec![("muted".into(), tokens::color::TEXT_DIM)];
    }
    if !s.ping_steps.is_empty() {
        let sent: Vec<String> = s
            .ping_steps
            .iter()
            .filter(|st| st.sent_at.is_some())
            .map(|st| format!("{}{}", tokens::glyph::SENT, step_len(st)))
            .collect();
        let next = s.ping_steps.iter().find(|st| st.sent_at.is_none());
        if sent.is_empty() {
            if let Some(n) = next {
                return vec![(
                    format!("first at {}", format_hhmm(n.due, tz)),
                    tokens::color::TEXT_DIM,
                )];
            }
        }
        let mut out = vec![(sent.join(" "), tokens::color::DONE)];
        if let Some(n) = next {
            out.push((
                format!(" · {} at {}", step_len(n), format_hhmm(n.due, tz)),
                tokens::color::TEXT,
            ));
        }
        return out;
    }
    if let Some(due) = s.logbook_due_at {
        if due > now && s.state == StateKind::Idle {
            return vec![(
                format!("logbook at {}", format_hhmm(due, tz)),
                tokens::color::TEXT_DIM,
            )];
        }
    }
    vec![("—".into(), tokens::color::TEXT_FAINT)]
}

fn step_len(st: &PingStepItem) -> String {
    age((st.minutes * 60) as i64)
}

/// Group headers plus session rows.
fn table_row_count(state: &AppState) -> usize {
    state
        .grouped_watch()
        .iter()
        .map(|(_, rows)| rows.len() + 1)
        .sum()
}

/// Cut `cells` (text, colour) to `width` chars, with `…` when cut, then pad.
fn fit_spans(
    cells: Vec<(String, tokens::ColorToken)>,
    width: usize,
    bg: Option<tokens::ColorToken>,
    mode: ColorMode,
) -> Vec<Span<'static>> {
    let total: usize = cells.iter().map(|(t, _)| t.chars().count()).sum();
    let mut left = width;
    let mut out = Vec::new();
    for (text, color) in cells {
        if left == 0 {
            break;
        }
        let n = text.chars().count();
        let piece = if total > width && n >= left {
            truncate_chars(&text, left)
        } else {
            text
        };
        left -= piece.chars().count().min(left);
        out.push(Span::styled(piece, sty(color, bg, mode)));
    }
    if left > 0 {
        out.push(Span::styled(
            " ".repeat(left),
            sty(tokens::color::TEXT, bg, mode),
        ));
    }
    out
}

fn render_session_table(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let cols = compute_cols(area.width);
    let groups = state.grouped_watch();

    enum Row<'a> {
        Header(&'a str, usize),
        Session(usize, &'a SessionItem),
    }

    let mut flat: Vec<Row<'_>> = Vec::new();
    let mut flat_idx = 0usize;
    for (g_name, rows) in &groups {
        flat.push(Row::Header(g_name, rows.len()));
        for s in rows {
            flat.push(Row::Session(flat_idx, s));
            flat_idx += 1;
        }
    }

    let max_rows = usize::from(area.height);
    let selected_flat_pos = flat
        .iter()
        .position(|r| matches!(r, Row::Session(idx, _) if *idx == state.selected_watch))
        .unwrap_or(0);
    let offset = (selected_flat_pos + 1).saturating_sub(max_rows);

    for (dy, r) in flat.iter().skip(offset).take(max_rows).enumerate() {
        let row_rect = row(area, dy as u16);
        match r {
            Row::Header(label, count) => {
                let prefix = format!(" {label} · {count} ");
                let dash_n = usize::from(area.width).saturating_sub(prefix.chars().count() + 1);
                let line = Line::from(vec![
                    Span::styled(prefix, sty(tokens::color::TEXT_DIM, None, mode)),
                    Span::styled(
                        tokens::glyph::DASHED_RULE.repeat(dash_n),
                        sty(tokens::color::BORDER, None, mode),
                    ),
                ]);
                Paragraph::new(line).render(row_rect, buf);
            }
            Row::Session(idx, s) => render_session_row(
                state,
                s,
                *idx == state.selected_watch,
                cols,
                row_rect,
                buf,
                mode,
            ),
        }
    }
}

fn render_session_row(
    state: &AppState,
    s: &SessionItem,
    selected: bool,
    cols: Cols,
    row_rect: Rect,
    buf: &mut Buffer,
    mode: ColorMode,
) {
    let bg = selected.then_some(tokens::color::SELECTION);
    if selected {
        let row_bg = match mode {
            ColorMode::NoColor => Style::default().add_modifier(Modifier::REVERSED),
            _ => Style::default().bg(tokens::color::SELECTION.to_ratatui(mode)),
        };
        super::fill_rect(buf, row_rect, row_bg);
    }

    let marker = if selected {
        pad_right(tokens::glyph::SELECTED, cols.marker)
    } else {
        " ".repeat(cols.marker)
    };
    let state_cell = format!("{} {}", s.state.glyph(), s.state.word());
    let mut state_style = sty(s.state.color(), bg, mode);
    if s.state.group() == 1 {
        state_style = state_style.add_modifier(Modifier::BOLD);
    }
    let raw_age = s.age_text(state.now);
    let (age_cell, age_col) = if s.stale {
        (
            format!("{}{}", tokens::state::STALE_GLYPH, raw_age),
            tokens::color::STALE,
        )
    } else if s.state == StateKind::Working {
        (raw_age, tokens::color::TEXT_DIM)
    } else {
        (raw_age, tokens::color::TEXT)
    };
    let mut folder_style = sty(tokens::color::TEXT, bg, mode);
    if selected {
        folder_style = folder_style.add_modifier(Modifier::BOLD);
    }

    let mut mission = Vec::new();
    if s.reason == "permission" {
        mission.push(("permission? ".to_string(), tokens::color::NEEDS_YOU));
    }
    mission.push((s.mission.clone(), tokens::color::TEXT));
    let next = match s.next.as_deref() {
        Some(n) => vec![(n.to_string(), tokens::color::TEXT_MUTED)],
        None => vec![("—".to_string(), tokens::color::TEXT_FAINT)],
    };

    let mut spans = vec![
        Span::styled(" ", sty(tokens::color::TEXT, bg, mode)),
        Span::styled(
            marker,
            sty(tokens::color::ACCENT, bg, mode).add_modifier(Modifier::BOLD),
        ),
        gap(),
        Span::styled(pad_right(&state_cell, cols.state), state_style),
        gap(),
        Span::styled(pad_right(&age_cell, cols.age), sty(age_col, bg, mode)),
        gap(),
        Span::styled(pad_right(&s.folder, cols.folder), folder_style),
        gap(),
    ];
    spans.extend(fit_spans(mission, cols.mission, bg, mode));
    spans.push(gap());
    spans.extend(fit_spans(next, cols.next, bg, mode));
    spans.push(gap());
    spans.extend(fit_spans(
        pings_cell(s, state.now, state.tz_offset_secs),
        cols.pings,
        bg,
        mode,
    ));
    spans.push(gap());
    spans.push(Span::styled(
        pad_right(&s.short_id4(), cols.id),
        sty(tokens::color::TEXT_DIM, bg, mode),
    ));

    if selected && mode == ColorMode::NoColor {
        spans = spans
            .into_iter()
            .map(|sp| Span::styled(sp.content, sp.style.add_modifier(Modifier::REVERSED)))
            .collect();
    }
    Paragraph::new(Line::from(spans)).render(row_rect, buf);
}

/// `✓ 10m sent 14:30 → Mac, Slack · 30m at 14:50 · 1h 30m at 15:50`.
fn preview_pings(
    steps: &[PingStepItem],
    tz: Option<i32>,
    mac: bool,
    mode: ColorMode,
) -> Vec<Span<'static>> {
    let mut out = Vec::new();
    for (i, st) in steps.iter().enumerate() {
        if i > 0 {
            out.push(Span::styled(" · ", sty(tokens::color::TEXT, None, mode)));
        }
        if let Some(sent_at) = st.sent_at {
            let chs: Vec<&str> = st
                .channels
                .iter()
                .map(|c| crate::model::channel_word(c, mac))
                .collect();
            out.push(Span::styled(
                format!("{} {}", tokens::glyph::SENT, step_len(st)),
                sty(tokens::color::DONE, None, mode),
            ));
            out.push(Span::styled(
                format!(
                    " sent {} {} {}",
                    format_hhmm(sent_at, tz),
                    tokens::glyph::ARROW,
                    chs.join(", ")
                ),
                sty(tokens::color::TEXT, None, mode),
            ));
        } else {
            out.push(Span::styled(
                format!("{} at {}", step_len(st), format_hhmm(st.due, tz)),
                sty(tokens::color::TEXT, None, mode),
            ));
        }
    }
    out
}

/// Word-wrap `text` to `width` columns, keeping its own line breaks.
pub(crate) fn wrap_words(text: &str, width: usize) -> Vec<String> {
    let width = width.max(8);
    let mut out = Vec::new();
    for raw in text.lines() {
        let mut cur = String::new();
        for word in raw.split_whitespace() {
            let need = if cur.is_empty() {
                word.chars().count()
            } else {
                cur.chars().count() + 1 + word.chars().count()
            };
            if need > width && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(word);
        }
        if !cur.is_empty() {
            out.push(cur);
        }
    }
    out
}

/// The most reply lines the detail box shows (the end of the reply).
const PREVIEW_REPLY_LINES: usize = 3;

/// The rows inside the detail box, padding included.
fn preview_lines(
    state: &AppState,
    s: &SessionItem,
    width: usize,
    mode: ColorMode,
) -> Vec<Line<'static>> {
    let label = |t: &str| Span::styled(format!("{t:<8}"), sty(tokens::color::TEXT_DIM, None, mode));
    let wait = s.age_text(state.now);
    let state_desc = match s.reason.as_str() {
        "permission" => format!(" · wants permission · waiting {wait}"),
        "question" => format!(" · asked a question {wait} ago"),
        _ if s.state == StateKind::Blocked => format!(" · waiting {wait}"),
        _ => format!(" · {wait}"),
    };

    let mut lines = vec![
        Line::from(vec![
            label("state"),
            Span::styled(
                format!("{} {}", s.state.glyph(), s.state.lower_word()),
                sty(s.state.color(), None, mode),
            ),
            Span::styled(state_desc, sty(tokens::color::TEXT, None, mode)),
        ]),
        Line::from(vec![
            label("next"),
            match s.next.as_deref() {
                Some(n) => Span::styled(n.to_string(), sty(tokens::color::TEXT, None, mode)),
                None => Span::styled("—", sty(tokens::color::TEXT_FAINT, None, mode)),
            },
        ]),
    ];
    let mut pings = vec![label("pings")];
    if s.muted {
        pings.push(Span::styled(
            "muted for this session",
            sty(tokens::color::TEXT_DIM, None, mode),
        ));
    } else if s.ping_steps.is_empty() {
        pings.push(Span::styled(
            "—",
            sty(tokens::color::TEXT_FAINT, None, mode),
        ));
    } else {
        pings.extend(preview_pings(
            &s.ping_steps,
            state.tz_offset_secs,
            state.is_mac,
            mode,
        ));
        if s.ping_steps.iter().any(|st| st.sent_at.is_none()) {
            pings.push(Span::styled(
                " · replying cancels them",
                sty(tokens::color::TEXT_DIM, None, mode),
            ));
        }
    }
    lines.push(Line::from(pings));

    if let Some(reply) = &s.last_reply {
        let head = format!("{}{} last reply ", tokens::glyph::RULE, tokens::glyph::RULE);
        let rule_w = width.saturating_sub(head.chars().count());
        lines.push(Line::from(Span::styled(
            format!("{head}{}", tokens::glyph::RULE.repeat(rule_w)),
            sty(tokens::color::TEXT_FAINT, None, mode),
        )));
        let wrapped = wrap_words(reply, width);
        let skip = wrapped.len().saturating_sub(PREVIEW_REPLY_LINES);
        for (i, l) in wrapped.into_iter().skip(skip).enumerate() {
            let text = if i == 0 && skip > 0 {
                format!("…{l}")
            } else {
                l
            };
            lines.push(Line::from(Span::styled(
                truncate_chars(&text, width),
                sty(tokens::color::TEXT, None, mode),
            )));
        }
        // The footer line as the reply wrote it, when the transcript was read.
        if let Some(footer) = state.preview_footer(s) {
            for l in wrap_words(&footer, width) {
                lines.push(Line::from(Span::styled(
                    l,
                    sty(tokens::color::TEXT_DIM, None, mode),
                )));
            }
        }
    }

    // The template's action chips that work for this session; `r reply`
    // waits for M9.
    lines.push(Line::default());
    lines.push(super::action_chips(
        state,
        &[
            ("↵", "jump to terminal", true),
            ("o", "open session", false),
            ("a", "copy attach command", false),
            ("y", "copy resume command", false),
            ("m", "mute pings", false),
        ],
        mode,
    ));
    lines
}

fn render_preview_box(
    state: &AppState,
    s: &SessionItem,
    lines: Vec<Line<'static>>,
    area: Rect,
    buf: &mut Buffer,
    mode: ColorMode,
) {
    let title_left = format!(" {} · {} ", s.folder, truncate_chars(&s.mission, 48));
    let mut meta = vec![
        display_dir(&s.cwd, state.home_dir.as_deref()),
        s.short_id8(),
    ];
    if let Some(at) = s.started_at {
        meta.push(format!("started {}", format_hhmm(at, state.tz_offset_secs)));
    }
    if let Some(t) = s.terminal_label.as_deref() {
        meta.push(t.to_string());
    }
    let meta = format!(" {} ", meta.join(" · "));

    let block = boxed_block(
        Line::from(Span::styled(
            title_left,
            sty(tokens::color::ACCENT, None, mode).add_modifier(Modifier::BOLD),
        )),
        tokens::color::BORDER,
        None,
        mode,
    );
    let inner = block.inner(area);
    block.render(area, buf);

    let meta_w = meta.chars().count() as u16;
    if area.width > meta_w + 40 {
        let meta_rect = Rect {
            x: area.x + area.width.saturating_sub(meta_w + 1),
            y: area.y,
            width: meta_w,
            height: 1,
        };
        Paragraph::new(Line::from(Span::styled(
            meta,
            sty(tokens::color::TEXT_DIM, None, mode),
        )))
        .render(meta_rect, buf);
    }

    let content = Rect {
        x: inner.x + 1,
        width: inner.width.saturating_sub(2),
        ..inner
    };
    Paragraph::new(lines).render(content, buf);
}

fn render_empty_or_problem(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let mut lines = Vec::new();
    if let Some(p) = state.data.problems.first() {
        lines.push(Line::from(Span::styled(
            format!(" ! {} ", p.title),
            sty(tokens::color::BLOCKED, None, mode).add_modifier(Modifier::BOLD),
        )));
        lines.push(Line::from(Span::styled(
            format!("   {}", p.detail),
            sty(tokens::color::TEXT_MUTED, None, mode),
        )));
        if let Some(fix) = &p.fix_command {
            lines.push(Line::from(Span::styled(
                format!("   Run: {fix}"),
                sty(tokens::color::ACCENT, None, mode),
            )));
        }
        lines.push(Line::default());
    }
    if state.data.sessions.is_empty() {
        lines.push(Line::from(Span::styled(
            " No Claude Code sessions running",
            sty(tokens::color::TEXT, None, mode).add_modifier(Modifier::BOLD),
        )));
        lines.push(Line::from(Span::styled(
            " Start `claude` in any project folder and Watchkeeper will track it automatically.",
            sty(tokens::color::TEXT_DIM, None, mode),
        )));
    } else {
        lines.push(Line::from(Span::styled(
            format!(" No sessions match filter '{}'", state.watch_filter),
            sty(tokens::color::TEXT_MUTED, None, mode),
        )));
    }
    Paragraph::new(lines).render(area, buf);
}
