//! Full-width Logbook screen (`05-logbook.png`, `width >= 120`).

use super::{boxed_block, pad_right, sty, truncate_chars};
use crate::model::{
    compact_home_path, format_day_title, format_hhmm, format_short_day, shift_ymd, LogbookEntryItem,
};
use crate::state::{AppState, InputMode};
use crate::tokens::{self, ColorMode};
use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Widget},
};

pub fn render_full(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    if area.height < 12 {
        return;
    }
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(3),
            Constraint::Min(6),
            Constraint::Length(9),
            Constraint::Length(1),
        ])
        .split(area);

    render_day_bar(state, chunks[0], buf, mode);
    render_chart(state, chunks[1], buf, mode);
    render_entries_box(state, chunks[2], buf, mode);
    render_entry_detail(state, chunks[3], buf, mode);

    let note = format!(
        " An entry is written when a session ends or sits idle for {}m. Entries are kept for {} days.",
        state.logbook_after, state.logbook_days
    );
    Paragraph::new(Line::from(Span::styled(
        note,
        sty(tokens::color::TEXT_DIM, None, mode),
    )))
    .render(chunks[4], buf);
}

fn render_day_bar(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let prev = format_short_day(&shift_ymd(&state.logbook_date, -1));
    let cur = format_day_title(&state.logbook_date, &state.today_date);
    let next_arrow = if state.logbook_date < state.today_date {
        "  ▶"
    } else {
        "  ▸"
    };
    let right_path = if state.logbook_path.is_empty() {
        format!("~/.claude/watchkeeper/logbook/{}.md", state.logbook_date)
    } else {
        compact_home_path(&state.logbook_path, state.home_dir.as_deref())
    };
    let search_txt = if state.mode == InputMode::Filter {
        format!("/{} _ · {right_path} ", state.logbook_filter)
    } else if state.logbook_filter.trim().is_empty() {
        format!(
            "/ search the last {} days · {right_path} ",
            state.logbook_days
        )
    } else {
        format!("/{} · {right_path} ", state.logbook_filter)
    };

    let left_txt = format!(" ◀ {prev}   {cur}{next_arrow}");
    let gap = usize::from(area.width)
        .saturating_sub(left_txt.chars().count() + search_txt.chars().count());

    let spans = vec![
        Span::styled(
            format!(" ◀ {prev}   "),
            sty(tokens::color::TEXT_DIM, None, mode),
        ),
        Span::styled(
            cur,
            sty(tokens::color::ACCENT, None, mode).add_modifier(Modifier::BOLD),
        ),
        Span::styled(next_arrow, sty(tokens::color::TEXT_DIM, None, mode)),
        Span::raw(" ".repeat(gap)),
        Span::styled(
            search_txt,
            if state.mode == InputMode::Filter {
                sty(tokens::color::ACCENT, None, mode)
            } else {
                sty(tokens::color::TEXT_DIM, None, mode)
            },
        ),
    ];
    Paragraph::new(Line::from(spans)).render(area, buf);
}

fn spark_glyph(count: usize, max_count: usize) -> char {
    let chars: Vec<char> = tokens::glyph::SPARKLINE.chars().collect();
    if chars.is_empty() {
        return ' ';
    }
    if count == 0 || max_count == 0 {
        return '·';
    }
    let idx = ((count * (chars.len() - 1)) + max_count / 2) / max_count;
    chars[idx.min(chars.len() - 1)]
}

fn render_chart(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let days = if state.logbook_range.is_empty() {
        (0..14)
            .rev()
            .map(|off| shift_ymd(&state.today_date, -off))
            .map(|d| (d, 0usize))
            .collect::<Vec<_>>()
    } else {
        state
            .logbook_range
            .iter()
            .map(|d| (d.date.clone(), d.entries))
            .collect::<Vec<_>>()
    };

    let max_entries = days.iter().map(|(_, n)| *n).max().unwrap_or(0);
    let mut top_spans = vec![Span::styled("                ", Style::default())];
    let mut mid_spans = vec![Span::styled(
        " last 14 days   ",
        sty(tokens::color::TEXT_DIM, None, mode),
    )];
    let mut lbl_spans = vec![Span::styled("                ", Style::default())];

    for (d, count) in &days {
        let active = d == &state.logbook_date;
        let col = if active {
            tokens::color::ACCENT
        } else if *count == 0 {
            tokens::color::TEXT_FAINT
        } else {
            tokens::color::TEXT_MUTED
        };
        let top_ch = if *count > 0 && (*count * 2 > max_entries) {
            spark_glyph(*count, max_entries.max(1))
        } else {
            ' '
        };
        let mid_ch = if *count == 0 {
            ' '
        } else {
            spark_glyph(*count, max_entries.max(1))
        };
        let day_num = d.rsplit('-').next().unwrap_or("0").trim_start_matches('0');
        let day_lbl = if day_num.is_empty() { "0" } else { day_num };

        top_spans.push(Span::styled(format!(" {top_ch}  "), sty(col, None, mode)));
        mid_spans.push(Span::styled(format!(" {mid_ch}  "), sty(col, None, mode)));
        lbl_spans.push(Span::styled(
            format!("{day_lbl:^3} "),
            if active {
                sty(tokens::color::ACCENT, None, mode).add_modifier(Modifier::BOLD)
            } else {
                sty(tokens::color::TEXT_DIM, None, mode)
            },
        ));
    }
    mid_spans.push(Span::styled(
        "  sessions per day",
        sty(tokens::color::TEXT_DIM, None, mode),
    ));

    let lines = vec![
        Line::from(top_spans),
        Line::from(mid_spans),
        Line::from(lbl_spans),
    ];
    Paragraph::new(lines).render(area, buf);
}

fn render_entries_box(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let entries = state.filtered_logbook();
    let title = format!(" {} entries ", entries.len());
    let block = boxed_block(
        Span::styled(title, sty(tokens::color::TEXT, None, mode)),
        tokens::color::BORDER,
        None,
        mode,
    );
    let inner = block.inner(area);
    block.render(area, buf);

    if entries.is_empty() {
        Paragraph::new(Line::from(Span::styled(
            " No logbook entries for this day",
            sty(tokens::color::TEXT_DIM, None, mode),
        )))
        .render(inner, buf);
        return;
    }

    let max_rows = usize::from(inner.height);
    let mut offset = 0usize;
    if state.logbook_selected >= max_rows {
        offset = state.logbook_selected + 1 - max_rows;
    }

    let w = usize::from(inner.width);
    let folder_w = 16;
    let state_w = 13;
    let reason_w = 18;
    let time_w = 14;
    let mission_w = w.saturating_sub(time_w + folder_w + state_w + reason_w + 8);

    for (dy, e) in entries.iter().skip(offset).take(max_rows).enumerate() {
        let idx = offset + dy;
        let selected = idx == state.logbook_selected;
        let row_rect = Rect {
            x: inner.x,
            y: inner.y + dy as u16,
            width: inner.width,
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
            super::fill_rect(buf, row_rect, row_bg);
        }

        let marker = if selected {
            format!(" {} ", tokens::glyph::SELECTED)
        } else {
            "   ".to_string()
        };
        let start_s = e
            .started_at
            .map(|at| format_hhmm(at, state.tz_offset_secs))
            .unwrap_or_else(|| "     ".into());
        let end_s = format_hhmm(e.ended_at, state.tz_offset_secs);
        let time_cell = format!("{start_s} {} {end_s}", tokens::glyph::ARROW);
        let state_cell = format!("{} {}", e.state.glyph(), e.state.lower_word());
        let reason_cell = if e.reason == "idle" {
            "idle, still open"
        } else {
            e.reason.as_str()
        };

        let mut spans = vec![
            Span::styled(marker, sty(tokens::color::ACCENT, bg, mode)),
            Span::styled(
                pad_right(&time_cell, time_w),
                sty(tokens::color::TEXT_DIM, bg, mode),
            ),
            Span::raw(" "),
            Span::styled(
                pad_right(&e.folder, folder_w),
                sty(tokens::color::TEXT, bg, mode).add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
            Span::styled(
                pad_right(&e.mission, mission_w),
                sty(tokens::color::TEXT, bg, mode),
            ),
            Span::raw(" "),
            Span::styled(
                pad_right(&state_cell, state_w),
                sty(e.state.color(), bg, mode),
            ),
            Span::raw(" "),
            Span::styled(
                pad_right(reason_cell, reason_w),
                sty(tokens::color::TEXT_DIM, bg, mode),
            ),
        ];
        if selected && mode == ColorMode::NoColor {
            spans = spans
                .into_iter()
                .map(|sp| Span::styled(sp.content, sp.style.add_modifier(Modifier::REVERSED)))
                .collect();
        }
        Paragraph::new(Line::from(spans)).render(row_rect, buf);
    }
}

fn render_entry_detail(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let Some(e) = state.selected_logbook_entry() else {
        let block = boxed_block(
            Span::styled(" logbook ", sty(tokens::color::TEXT_DIM, None, mode)),
            tokens::color::BORDER,
            None,
            mode,
        );
        block.render(area, buf);
        return;
    };

    let start_s = e
        .started_at
        .map(|at| format_hhmm(at, state.tz_offset_secs))
        .unwrap_or_else(|| "??:??".into());
    let end_s = format_hhmm(e.ended_at, state.tz_offset_secs);
    let title = format!(
        " ## {start_s} {} {end_s} · {} - {} ",
        tokens::glyph::ARROW,
        e.folder,
        truncate_chars(&e.mission, 48)
    );
    let block = boxed_block(
        Span::styled(
            title,
            sty(tokens::color::ACCENT, None, mode).add_modifier(Modifier::BOLD),
        ),
        tokens::color::BORDER,
        None,
        mode,
    );
    let inner = block.inner(area);
    block.render(area, buf);

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(48), Constraint::Percentage(52)])
        .split(inner);

    render_detail_left(state, &e, cols[0], buf, mode);
    render_detail_right(&e, cols[1], buf, mode);
}

fn render_detail_left(
    state: &AppState,
    e: &LogbookEntryItem,
    area: Rect,
    buf: &mut Buffer,
    mode: ColorMode,
) {
    let next = e.next.as_deref().unwrap_or("—");
    let max_v = usize::from(area.width).saturating_sub(11);
    let lines = vec![
        Line::from(vec![
            Span::styled(" state    ", sty(tokens::color::TEXT_DIM, None, mode)),
            Span::styled(
                format!("{} {}", e.state.glyph(), e.state.lower_word()),
                sty(e.state.color(), None, mode),
            ),
        ]),
        Line::from(vec![
            Span::styled(" next     ", sty(tokens::color::TEXT_DIM, None, mode)),
            Span::styled(
                truncate_chars(next, max_v),
                sty(tokens::color::TEXT, None, mode),
            ),
        ]),
        Line::from(vec![
            Span::styled(" folder   ", sty(tokens::color::TEXT_DIM, None, mode)),
            Span::styled(
                truncate_chars(&compact_home_path(&e.cwd, state.home_dir.as_deref()), max_v),
                sty(tokens::color::TEXT_MUTED, None, mode),
            ),
        ]),
        Line::from(vec![
            Span::styled(" resume   ", sty(tokens::color::TEXT_DIM, None, mode)),
            Span::styled(
                truncate_chars(&e.resume_cmd, max_v),
                sty(tokens::color::TEXT_MUTED, None, mode),
            ),
        ]),
    ];
    Paragraph::new(lines).render(area, buf);
}

fn render_detail_right(e: &LogbookEntryItem, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let max_v = usize::from(area.width).saturating_sub(11);
    let mut lines = Vec::new();
    if let Some(sum) = &e.summary {
        let model_tag = e.summary_model.as_deref().unwrap_or("Haiku");
        lines.push(Line::from(Span::styled(
            format!("summary · written by {model_tag}"),
            sty(tokens::color::TEXT_DIM, None, mode),
        )));
        lines.push(Line::from(vec![
            Span::styled("Goal     ", sty(tokens::color::TEXT_DIM, None, mode)),
            Span::styled(
                truncate_chars(&sum.goal, max_v),
                sty(tokens::color::TEXT, None, mode),
            ),
        ]));
        lines.push(Line::from(vec![
            Span::styled("Done     ", sty(tokens::color::TEXT_DIM, None, mode)),
            Span::styled(
                truncate_chars(&sum.done, max_v),
                sty(tokens::color::TEXT_MUTED, None, mode),
            ),
        ]));
        lines.push(Line::from(vec![
            Span::styled("Next     ", sty(tokens::color::TEXT_DIM, None, mode)),
            Span::styled(
                truncate_chars(&sum.next, max_v),
                sty(tokens::color::TEXT, None, mode),
            ),
        ]));
        lines.push(Line::from(vec![
            Span::styled("Blocked  ", sty(tokens::color::TEXT_DIM, None, mode)),
            Span::styled(
                truncate_chars(&sum.blocked, max_v),
                sty(tokens::color::TEXT_DIM, None, mode),
            ),
        ]));
    } else {
        lines.push(Line::from(Span::styled(
            "summary",
            sty(tokens::color::TEXT_DIM, None, mode),
        )));
        lines.push(Line::from(vec![
            Span::styled("Goal     ", sty(tokens::color::TEXT_DIM, None, mode)),
            Span::styled(
                truncate_chars(&e.mission, max_v),
                sty(tokens::color::TEXT, None, mode),
            ),
        ]));
        if let Some(next) = &e.next {
            lines.push(Line::from(vec![
                Span::styled("Next     ", sty(tokens::color::TEXT_DIM, None, mode)),
                Span::styled(
                    truncate_chars(next, max_v),
                    sty(tokens::color::TEXT_MUTED, None, mode),
                ),
            ]));
        }
    }
    Paragraph::new(lines).render(area, buf);
}
