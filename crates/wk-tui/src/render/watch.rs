//! Full-width Watch screen (`01-watch.png`, `width >= 120`).

use super::{boxed_block, pad_left, pad_right, sty, truncate_chars};
use crate::model::{compact_home_path, format_hhmm, PingStepItem, SessionItem, StateKind};
use crate::state::{AppState, GroupBy, InputMode};
use crate::tokens::{self, ColorMode};
use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Widget, Wrap},
};
use wk_core::fmt::age;

pub fn render_full(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    if area.height < 8 {
        return;
    }
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(6),
            Constraint::Length(9),
        ])
        .split(area);

    render_summary_bar(state, chunks[0], buf, mode);
    render_table_header(chunks[1], buf, mode);

    if !state.data.problems.is_empty() && state.data.sessions.is_empty() {
        render_empty_or_problem(state, chunks[2], buf, mode);
        return;
    }
    if state.visible_watch_rows().is_empty() {
        render_empty_or_problem(state, chunks[2], buf, mode);
        return;
    }

    render_session_table(state, chunks[2], buf, mode);
    if let Some(sel) = state.selected_session() {
        render_preview_box(state, &sel, chunks[3], buf, mode);
    }
}

fn render_summary_bar(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let c = state.data.counts();
    let mut left = vec![
        Span::styled(
            format!(" {} sessions   ", c.total),
            sty(tokens::color::TEXT, None, mode).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(
                "{} {} need you  ",
                tokens::state::NEEDS_YOU_GLYPH,
                c.needs_you
            ),
            sty(tokens::color::NEEDS_YOU, None, mode),
        ),
        Span::styled(
            format!("{} {} blocked  ", tokens::state::BLOCKED_GLYPH, c.blocked),
            sty(tokens::color::BLOCKED, None, mode),
        ),
        Span::styled(
            format!("{} {} done  ", tokens::state::DONE_GLYPH, c.done),
            sty(tokens::color::DONE, None, mode),
        ),
        Span::styled(
            format!("{} {} idle  ", tokens::state::IDLE_GLYPH, c.idle),
            sty(tokens::color::IDLE, None, mode),
        ),
        Span::styled(
            format!("{} {} working  ", tokens::state::WORKING_GLYPH, c.working),
            sty(tokens::color::WORKING, None, mode),
        ),
        Span::styled(
            format!("{} {} stale ", tokens::state::STALE_GLYPH, c.stale),
            sty(tokens::color::STALE, None, mode),
        ),
    ];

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
    let right_txt = format!("group: {group_word}  filter: {filter_word} ");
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

#[derive(Clone, Copy)]
struct Cols {
    state: usize,
    age: usize,
    folder: usize,
    mission: usize,
    next: usize,
    pings: usize,
    id: usize,
}

fn compute_cols(width: u16) -> Cols {
    let w = usize::from(width.saturating_sub(4));
    let state = 13;
    let age = 7;
    let folder = 16;
    let pings = 27;
    let id = 6;
    let fixed = state + age + folder + pings + id + 6;
    let flex = w.saturating_sub(fixed);
    let mission = (flex * 46 / 100).max(16);
    let next = flex.saturating_sub(mission).max(16);
    Cols {
        state,
        age,
        folder,
        mission,
        next,
        pings,
        id,
    }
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
    let line = format!(
        "  {} {} {} {} {} {} {} ",
        pad_right("STATE", cols.state),
        pad_left("AGE", cols.age),
        pad_right("FOLDER", cols.folder),
        pad_right("MISSION", cols.mission),
        pad_right("NEXT", cols.next),
        pad_right("PINGS", cols.pings),
        pad_left("ID", cols.id),
    );
    let filled = pad_right(&line, usize::from(area.width));
    Paragraph::new(Line::from(Span::styled(filled, style))).render(area, buf);
}

fn format_pings_cell(s: &SessionItem, now: i64, tz: Option<i32>) -> (String, tokens::ColorToken) {
    if s.muted {
        return ("muted".to_string(), tokens::color::TEXT_DIM);
    }
    if !s.ping_steps.is_empty() {
        let mut parts = Vec::new();
        for (idx, st) in s.ping_steps.iter().enumerate() {
            let label = age((st.minutes * 60) as i64);
            if st.sent_at.is_some() {
                parts.push(format!("{}{label}", tokens::glyph::SENT));
            } else if parts.iter().any(|p| p.starts_with(tokens::glyph::SENT)) || idx == 0 {
                parts.push(format!("{label} at {}", format_hhmm(st.due, tz)));
                break;
            }
        }
        if let Some(next_step) = s.ping_steps.iter().find(|st| st.sent_at.is_none()) {
            let has_sent = s.ping_steps.iter().any(|st| st.sent_at.is_some());
            if !has_sent {
                let txt = format!("first at {}", format_hhmm(next_step.due, tz));
                return (txt, tokens::color::TEXT_DIM);
            }
            let sent_count = s
                .ping_steps
                .iter()
                .filter(|st| st.sent_at.is_some())
                .count();
            if s.ping_steps.len() > sent_count {
                return (parts.join(" · "), tokens::color::DONE);
            }
        }
        return (parts.join(" · "), tokens::color::DONE);
    }
    if let Some(due) = s.logbook_due_at {
        if due > now && s.state == StateKind::Idle {
            return (
                format!("logbook at {}", format_hhmm(due, tz)),
                tokens::color::TEXT_DIM,
            );
        }
    }
    ("—".to_string(), tokens::color::TEXT_FAINT)
}

fn render_session_table(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let cols = compute_cols(area.width);
    let groups = state.grouped_watch();

    #[derive(Clone)]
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
    let mut offset = 0usize;
    if selected_flat_pos >= max_rows {
        offset = selected_flat_pos + 1 - max_rows;
    }

    for (dy, row) in flat.iter().skip(offset).take(max_rows).enumerate() {
        let y = area.y + dy as u16;
        let row_rect = Rect {
            x: area.x,
            y,
            width: area.width,
            height: 1,
        };
        match row {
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
            Row::Session(idx, s) => {
                let selected = *idx == state.selected_watch;
                let bg = if selected {
                    Some(tokens::color::SELECTION)
                } else {
                    None
                };
                if selected {
                    let row_bg = match mode {
                        ColorMode::NoColor => Style::default().add_modifier(Modifier::REVERSED),
                        _ => Style::default().bg(tokens::color::SELECTION.to_ratatui(mode)),
                    };
                    super::fill_rect(buf, row_rect, row_bg);
                }

                let marker = if selected {
                    format!("{} ", tokens::glyph::SELECTED)
                } else {
                    "  ".to_string()
                };
                let state_cell = format!("{} {}", s.state.glyph(), s.state.word());
                let raw_age = s.age_text(state.now);
                let age_cell = if s.stale {
                    format!("{}{}", tokens::state::STALE_GLYPH, raw_age)
                } else {
                    raw_age
                };
                let age_col = if s.stale {
                    tokens::color::STALE
                } else {
                    tokens::color::TEXT_DIM
                };

                let mut mission_spans = Vec::new();
                if s.reason == "permission" {
                    let perm_prefix = "permission? ";
                    let prefix_len = perm_prefix.chars().count().min(cols.mission);
                    mission_spans.push(Span::styled(
                        pad_right(perm_prefix, prefix_len),
                        sty(tokens::color::NEEDS_YOU, bg, mode),
                    ));
                    let rem = cols.mission.saturating_sub(prefix_len);
                    mission_spans.push(Span::styled(
                        pad_right(&s.mission, rem),
                        sty(tokens::color::TEXT, bg, mode),
                    ));
                } else {
                    mission_spans.push(Span::styled(
                        pad_right(&s.mission, cols.mission),
                        sty(tokens::color::TEXT, bg, mode),
                    ));
                }

                let next_cell = s.next.as_deref().unwrap_or("—");
                let (pings_txt, pings_col) = format_pings_cell(s, state.now, state.tz_offset_secs);

                let mut spans = vec![
                    Span::styled(
                        marker,
                        sty(tokens::color::ACCENT, bg, mode).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        pad_right(&state_cell, cols.state),
                        sty(s.state.color(), bg, mode),
                    ),
                    Span::raw(" "),
                    Span::styled(pad_left(&age_cell, cols.age), sty(age_col, bg, mode)),
                    Span::raw(" "),
                    Span::styled(
                        pad_right(&s.folder, cols.folder),
                        sty(tokens::color::TEXT, bg, mode).add_modifier(Modifier::BOLD),
                    ),
                    Span::raw(" "),
                ];
                spans.extend(mission_spans);
                spans.push(Span::raw(" "));
                spans.push(Span::styled(
                    pad_right(next_cell, cols.next),
                    sty(tokens::color::TEXT_MUTED, bg, mode),
                ));
                spans.push(Span::raw(" "));
                spans.push(Span::styled(
                    pad_right(&pings_txt, cols.pings),
                    sty(pings_col, bg, mode),
                ));
                spans.push(Span::raw(" "));
                spans.push(Span::styled(
                    pad_left(&s.short_id4(), cols.id),
                    sty(tokens::color::TEXT_DIM, bg, mode),
                ));

                if selected && mode == ColorMode::NoColor {
                    spans = spans
                        .into_iter()
                        .map(|sp| {
                            Span::styled(sp.content, sp.style.add_modifier(Modifier::REVERSED))
                        })
                        .collect();
                }
                Paragraph::new(Line::from(spans)).render(row_rect, buf);
            }
        }
    }
}

fn format_preview_pings(steps: &[PingStepItem], tz: Option<i32>) -> String {
    if steps.is_empty() {
        return "none scheduled".to_string();
    }
    steps
        .iter()
        .map(|st| {
            let dur = age((st.minutes * 60) as i64);
            let hhmm = format_hhmm(st.due, tz);
            if let Some(sent_at) = st.sent_at {
                let chs: Vec<&str> = st
                    .channels
                    .iter()
                    .map(|c| crate::model::channel_word(c))
                    .collect();
                format!(
                    "{} {dur} sent {} {} {}",
                    tokens::glyph::SENT,
                    format_hhmm(sent_at, tz),
                    tokens::glyph::ARROW,
                    chs.join(", ")
                )
            } else {
                format!("{dur} at {hhmm}")
            }
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

fn render_preview_box(
    state: &AppState,
    s: &SessionItem,
    area: Rect,
    buf: &mut Buffer,
    mode: ColorMode,
) {
    let title_left = format!(" {} · {} ", s.folder, truncate_chars(&s.mission, 48));
    let started = s
        .started_at
        .map(|at| format!(" · started {}", format_hhmm(at, state.tz_offset_secs)))
        .unwrap_or_default();
    let term = s
        .terminal_label
        .as_deref()
        .map(|t| format!(" · {t}"))
        .unwrap_or_default();
    let meta = format!(
        " {} · {}{}{} ",
        compact_home_path(&s.cwd, state.home_dir.as_deref()),
        s.short_id8(),
        started,
        term
    );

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

    // Draw right-aligned meta on the top border line if room permits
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

    let wait = s.age_text(state.now);
    let state_desc = match s.reason.as_str() {
        "permission" => format!("wants permission · waiting {wait}"),
        "question" => format!("asked a question {wait} ago"),
        "blocked" => format!("blocked · waiting {wait}"),
        _ => format!("{} ({wait})", s.state.lower_word()),
    };
    let pings_line = if s.muted {
        "pings muted for this session".to_string()
    } else {
        format_preview_pings(&s.ping_steps, state.tz_offset_secs)
    };

    let mut lines = vec![
        Line::from(vec![
            Span::styled(" state  ", sty(tokens::color::TEXT_DIM, None, mode)),
            Span::styled(
                format!("{} {} ", s.state.glyph(), s.state.lower_word()),
                sty(s.state.color(), None, mode),
            ),
            Span::styled(
                format!("· {state_desc}"),
                sty(tokens::color::TEXT_DIM, None, mode),
            ),
        ]),
        Line::from(vec![
            Span::styled(" next   ", sty(tokens::color::TEXT_DIM, None, mode)),
            Span::styled(
                s.next.as_deref().unwrap_or("—"),
                sty(tokens::color::TEXT, None, mode),
            ),
        ]),
        Line::from(vec![
            Span::styled(" pings  ", sty(tokens::color::TEXT_DIM, None, mode)),
            Span::styled(pings_line, sty(tokens::color::TEXT_MUTED, None, mode)),
        ]),
    ];

    if let Some(reply) = &s.last_reply {
        let rule_w = usize::from(inner.width).saturating_sub(16);
        lines.push(Line::from(vec![
            Span::styled(" — last reply ", sty(tokens::color::TEXT_DIM, None, mode)),
            Span::styled(
                tokens::glyph::RULE.repeat(rule_w),
                sty(tokens::color::BORDER, None, mode),
            ),
        ]));
        for l in reply.lines().take(3) {
            lines.push(Line::from(Span::styled(
                format!(" {l}"),
                sty(tokens::color::TEXT_MUTED, None, mode),
            )));
        }
    }

    Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .render(inner, buf);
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
            "   No Claude Code sessions running",
            sty(tokens::color::TEXT, None, mode).add_modifier(Modifier::BOLD),
        )));
        lines.push(Line::from(Span::styled(
            "   Start `claude` in any project folder and Watchkeeper will track it automatically.",
            sty(tokens::color::TEXT_DIM, None, mode),
        )));
    } else {
        lines.push(Line::from(Span::styled(
            format!("   No sessions match filter '{}'", state.watch_filter),
            sty(tokens::color::TEXT_MUTED, None, mode),
        )));
    }
    Paragraph::new(lines).render(area, buf);
}
