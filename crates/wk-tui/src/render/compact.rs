//! Compact (`80..120`, matching `08-small-terminals.png`) and narrow (`< 80`) renderers.

use super::{
    bg_style, channels_summary, fill_rect, pad_left, pad_right, render_key_bar, sty, truncate_chars,
};
use crate::model::{format_day_title, format_hhmm, StateKind};
use crate::state::{AppState, Tab};
use crate::tokens::{self, ColorMode};
use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Widget, Wrap},
};
use wk_core::fmt::age;

pub fn render_compact(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(3),
            Constraint::Length(1),
        ])
        .split(area);

    render_compact_header(state, chunks[0], buf, mode);
    Paragraph::new(Line::from(Span::styled(
        tokens::glyph::RULE.repeat(usize::from(chunks[1].width)),
        sty(tokens::color::BORDER, None, mode),
    )))
    .render(chunks[1], buf);

    match state.tab {
        Tab::Watch => {
            if state.open_sid.is_some() {
                super::session::render_full(state, chunks[2], buf, mode);
                super::render_key_bar_with_toast(
                    &super::visible_keys(
                        state,
                        &[
                            ("esc", "back", false),
                            ("^j", "jump", true),
                            ("a", "attach", false),
                            ("l", "logbook", false),
                            ("q", "quit", false),
                        ],
                    ),
                    state.toast.as_ref(),
                    chunks[3],
                    buf,
                    mode,
                );
            } else {
                render_compact_watch(state, chunks[2], buf, mode);
                super::render_key_bar_with_toast(
                    &[
                        ("↵", "jump", true),
                        ("o", "open", false),
                        ("n", "next", false),
                        (":", "cmds", false),
                        ("?", "help", false),
                        ("q", "quit", false),
                    ],
                    state.toast.as_ref(),
                    chunks[3],
                    buf,
                    mode,
                );
            }
        }
        Tab::Logbook => {
            render_compact_logbook(state, chunks[2], buf, mode);
            super::render_key_bar_with_toast(
                &[
                    ("←→", "day", false),
                    ("↑↓", "entry", false),
                    ("↵", "resume", true),
                    ("y", "copy", false),
                    ("1", "watch", false),
                    ("q", "quit", false),
                ],
                state.toast.as_ref(),
                chunks[3],
                buf,
                mode,
            );
        }
        Tab::Signals => {
            super::signals::render_full(state, chunks[2], buf, mode);
            super::render_key_bar_with_toast(
                &super::visible_keys(
                    state,
                    &[
                        ("tab", "box", false),
                        ("p", "pause", false),
                        ("t", "test", false),
                        ("1", "watch", false),
                        ("q", "quit", false),
                    ],
                ),
                state.toast.as_ref(),
                chunks[3],
                buf,
                mode,
            );
        }
        Tab::Settings => {
            super::settings::render_full(state, chunks[2], buf, mode);
            super::render_key_bar_with_toast(
                &[
                    ("↑↓", "row", false),
                    ("↵", "edit", true),
                    ("d", "default", false),
                    ("r", "recheck", false),
                    ("q", "quit", false),
                ],
                state.toast.as_ref(),
                chunks[3],
                buf,
                mode,
            );
        }
    }
}

fn render_compact_header(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    fill_rect(buf, area, bg_style(tokens::color::TAB_BAR, mode));
    let c = state.data.counts();
    let ch = channels_summary(&state.data.signals.channels).replace(" + ", "+");
    let right = format!("{ch}  {} ", format_hhmm(state.now, state.tz_offset_secs));

    let mut left = vec![
        Span::styled(
            " watchkeeper  ",
            sty(tokens::color::ACCENT, Some(tokens::color::TAB_BAR), mode)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("{}{} ", tokens::state::NEEDS_YOU_GLYPH, c.needs_you),
            sty(tokens::color::NEEDS_YOU, Some(tokens::color::TAB_BAR), mode),
        ),
        Span::styled(
            format!("{}{} ", tokens::state::BLOCKED_GLYPH, c.blocked),
            sty(tokens::color::BLOCKED, Some(tokens::color::TAB_BAR), mode),
        ),
        Span::styled(
            format!("{}{} ", tokens::state::DONE_GLYPH, c.done),
            sty(tokens::color::DONE, Some(tokens::color::TAB_BAR), mode),
        ),
        Span::styled(
            format!("{}{} ", tokens::state::IDLE_GLYPH, c.idle),
            sty(tokens::color::IDLE, Some(tokens::color::TAB_BAR), mode),
        ),
        Span::styled(
            format!("{}{} ", tokens::state::WORKING_GLYPH, c.working),
            sty(tokens::color::WORKING, Some(tokens::color::TAB_BAR), mode),
        ),
        Span::styled(
            format!("{}{} ", tokens::state::STALE_GLYPH, c.stale),
            sty(tokens::color::STALE, Some(tokens::color::TAB_BAR), mode),
        ),
    ];

    let used: usize = left.iter().map(|s| s.content.chars().count()).sum();
    let gap = usize::from(area.width).saturating_sub(used + right.chars().count());
    left.push(Span::styled(
        " ".repeat(gap),
        bg_style(tokens::color::TAB_BAR, mode),
    ));
    left.push(Span::styled(
        right,
        sty(tokens::color::TEXT_DIM, Some(tokens::color::TAB_BAR), mode),
    ));
    Paragraph::new(Line::from(left)).render(area, buf);
}

fn render_compact_watch(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let parts = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(4), Constraint::Length(5)])
        .split(area);

    let rows = state.visible_watch_rows();
    if rows.is_empty() {
        Paragraph::new(Line::from(Span::styled(
            " No Claude Code sessions running",
            sty(tokens::color::TEXT_MUTED, None, mode),
        )))
        .render(parts[0], buf);
        return;
    }

    let w = usize::from(parts[0].width);
    let mut y = parts[0].y;
    let max_y = parts[0].y + parts[0].height;
    let folder_w = 14usize;
    let age_w = 7usize;

    for (idx, s) in rows.iter().enumerate() {
        if y >= max_y {
            break;
        }
        let selected = idx == state.selected_watch;
        let row_rect = Rect {
            x: parts[0].x,
            y,
            width: parts[0].width,
            height: 1,
        };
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
            fill_rect(buf, row_rect, row_bg);
        }

        let marker = if selected {
            format!("{} ", tokens::glyph::SELECTED)
        } else {
            "  ".to_string()
        };
        let raw_age = s.age_text(state.now);
        let age_txt = if s.stale {
            format!("{}{raw_age}", tokens::state::STALE_GLYPH)
        } else {
            raw_age
        };
        let mission_w = w.saturating_sub(age_w + folder_w + 8);
        let mut mission_spans = Vec::new();
        if s.reason == "permission" {
            let pref = "permission? ";
            mission_spans.push(Span::styled(pref, sty(tokens::color::NEEDS_YOU, bg, mode)));
            mission_spans.push(Span::styled(
                truncate_chars(&s.mission, mission_w.saturating_sub(pref.len())),
                sty(tokens::color::TEXT, bg, mode),
            ));
        } else {
            mission_spans.push(Span::styled(
                truncate_chars(&s.mission, mission_w),
                sty(tokens::color::TEXT, bg, mode),
            ));
        }

        let mut spans = vec![
            Span::styled(marker, sty(tokens::color::ACCENT, bg, mode)),
            Span::styled(
                format!("{} ", s.state.glyph()),
                sty(s.state.color(), bg, mode),
            ),
            Span::styled(
                pad_left(&age_txt, age_w),
                sty(
                    if s.stale {
                        tokens::color::STALE
                    } else {
                        tokens::color::TEXT_DIM
                    },
                    bg,
                    mode,
                ),
            ),
            Span::raw(" "),
            Span::styled(
                pad_right(&s.folder, folder_w),
                sty(tokens::color::TEXT, bg, mode).add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
        ];
        spans.extend(mission_spans);
        if selected && mode == ColorMode::NoColor {
            spans = spans
                .into_iter()
                .map(|sp| Span::styled(sp.content, sp.style.add_modifier(Modifier::REVERSED)))
                .collect();
        }
        Paragraph::new(Line::from(spans)).render(row_rect, buf);
        y += 1;

        if matches!(s.state, StateKind::NeedsYou | StateKind::Blocked) && y < max_y {
            if let Some(next) = &s.next {
                let next_rect = Rect {
                    x: parts[0].x,
                    y,
                    width: parts[0].width,
                    height: 1,
                };
                if selected {
                    let row_bg = match mode {
                        ColorMode::NoColor => Style::default().add_modifier(Modifier::REVERSED),
                        _ => Style::default().bg(tokens::color::SELECTION.to_ratatui(mode)),
                    };
                    fill_rect(buf, next_rect, row_bg);
                }
                Paragraph::new(Line::from(vec![
                    Span::raw("            "),
                    Span::styled(
                        format!(
                            "{} {}",
                            tokens::glyph::ARROW,
                            truncate_chars(next, w.saturating_sub(15))
                        ),
                        sty(tokens::color::TEXT_MUTED, bg, mode),
                    ),
                ]))
                .render(next_rect, buf);
                y += 1;
            }
        }
    }

    if let Some(sel) = state.selected_session() {
        let preview_w = usize::from(parts[1].width);
        let head = format!("─ {} ", sel.folder);
        let dash = tokens::glyph::RULE.repeat(preview_w.saturating_sub(head.chars().count()));
        let excerpt = sel
            .question
            .as_deref()
            .or(sel.last_reply.as_deref())
            .or(sel.next.as_deref())
            .unwrap_or("—");
        let ping_line = if let Some(first) = sel.ping_steps.first() {
            let dur = age((first.minutes * 60) as i64);
            format!(
                "pings {}{} {dur} · {} scheduled",
                tokens::glyph::SENT,
                sel.ping_steps
                    .iter()
                    .filter(|p| p.sent_at.is_some())
                    .count(),
                sel.ping_steps.len()
            )
        } else {
            "pings —".to_string()
        };
        let lines = vec![
            Line::from(vec![
                Span::styled(head, sty(tokens::color::ACCENT, None, mode)),
                Span::styled(dash, sty(tokens::color::BORDER, None, mode)),
            ]),
            Line::from(Span::styled(
                format!(" {}", truncate_chars(excerpt, preview_w.saturating_sub(2))),
                sty(tokens::color::TEXT, None, mode),
            )),
            Line::from(Span::styled(
                format!(" {ping_line}"),
                sty(tokens::color::TEXT_DIM, None, mode),
            )),
        ];
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .render(parts[1], buf);
    }
}

fn render_compact_logbook(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let entries = state.filtered_logbook();
    let title = format_day_title(&state.logbook_date, &state.today_date);
    let mut lines = vec![Line::from(Span::styled(
        format!(" {title} · {} entries", entries.len()),
        sty(tokens::color::ACCENT, None, mode).add_modifier(Modifier::BOLD),
    ))];
    if entries.is_empty() {
        lines.push(Line::from(Span::styled(
            " No logbook entries for this day",
            sty(tokens::color::TEXT_DIM, None, mode),
        )));
    } else {
        for (idx, e) in entries.iter().enumerate() {
            let mark = if idx == state.logbook_selected {
                tokens::glyph::SELECTED
            } else {
                " "
            };
            let start = e
                .started_at
                .map(|at| format_hhmm(at, state.tz_offset_secs))
                .unwrap_or_else(|| "     ".into());
            lines.push(Line::from(vec![
                Span::styled(
                    format!(" {mark} {start} "),
                    sty(tokens::color::TEXT_DIM, None, mode),
                ),
                Span::styled(
                    format!("{} ", e.state.glyph()),
                    sty(e.state.color(), None, mode),
                ),
                Span::styled(
                    format!("{:<14} ", truncate_chars(&e.folder, 14)),
                    sty(tokens::color::TEXT, None, mode),
                ),
                Span::styled(
                    truncate_chars(&e.mission, usize::from(area.width).saturating_sub(28)),
                    sty(tokens::color::TEXT_MUTED, None, mode),
                ),
            ]));
        }
    }
    Paragraph::new(lines).render(area, buf);
}

pub fn render_narrow(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(2),
            Constraint::Length(1),
        ])
        .split(area);

    let c = state.data.counts();
    let hdr = format!(
        " wk {} {} {} {} {} {}",
        tokens::state::NEEDS_YOU_GLYPH,
        c.needs_you,
        tokens::state::BLOCKED_GLYPH,
        c.blocked,
        tokens::state::DONE_GLYPH,
        c.done
    );
    fill_rect(buf, chunks[0], bg_style(tokens::color::TAB_BAR, mode));
    Paragraph::new(Line::from(Span::styled(
        truncate_chars(&hdr, usize::from(chunks[0].width)),
        sty(tokens::color::ACCENT, Some(tokens::color::TAB_BAR), mode),
    )))
    .render(chunks[0], buf);

    let rows = state.visible_watch_rows();
    let mut lines = Vec::new();
    if rows.is_empty() {
        lines.push(Line::from(Span::styled(
            " No sessions",
            sty(tokens::color::TEXT_DIM, None, mode),
        )));
    } else {
        for (idx, s) in rows.iter().enumerate() {
            let mark = if idx == state.selected_watch {
                tokens::glyph::SELECTED
            } else {
                " "
            };
            let text = format!(
                "{mark}{} {} {} — {}",
                s.state.glyph(),
                s.age_text(state.now),
                s.folder,
                s.mission
            );
            lines.push(Line::from(Span::styled(
                truncate_chars(&text, usize::from(chunks[1].width)),
                sty(s.state.color(), None, mode),
            )));
        }
    }
    Paragraph::new(lines).render(chunks[1], buf);

    render_key_bar(
        &[("o", "open", true), ("q", "quit", false)],
        chunks[2],
        buf,
        mode,
    );
}
