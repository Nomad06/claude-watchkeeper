//! Logbook screen (`tui/05`, `width >= 120`), with the entry's resume, copy
//! and open chips (M7). `/` searches the last `logbook_days` days.

use super::{boxed_block, pad_right, sty, truncate_chars};
use crate::model::{
    compact_home_path, display_dir, display_resume, format_day_title, format_hhmm,
    format_short_day, format_ymd, shift_ymd, LogbookEntryItem,
};
use crate::state::{AppState, InputMode};
use crate::tokens::{self, ColorMode};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Widget},
};
use wk_core::fmt::age;

pub fn render_full(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    if area.height < 12 {
        return;
    }
    let x = area.x + 2;
    let w = area.width.saturating_sub(4);
    let row = |dy: u16, height: u16| Rect {
        x,
        y: area.y + dy,
        width: w,
        height,
    };
    let bottom = area.y + area.height;

    // Day bar, a blank row, the chart (2 rows), a blank row, then the boxes.
    render_day_bar(state, row(0, 1), buf, mode);
    render_chart(state, row(2, 2), buf, mode);

    // The note sits on the last row; the boxes share what is left, one blank
    // row apart, each sized to what it holds.
    let note_y = bottom - 1;
    let top = area.y + 5;
    let room = note_y.saturating_sub(top + 1);
    // The summary's head and 4 rows, or the 4 facts alone; then a blank row
    // and the chips.
    let summary = state
        .selected_logbook_entry()
        .is_some_and(|e| e.summary.is_some());
    let detail_h = (if summary { 9u16 } else { 8 }).min(room / 2);
    let entries = state.filtered_logbook().len().max(1) as u16;
    let list_h = (entries + 2).min(room.saturating_sub(detail_h + 1)).max(3);
    render_entries_box(state, row(5, list_h), buf, mode);
    let detail = Rect {
        y: top + list_h + 1,
        height: detail_h,
        ..row(0, 0)
    };
    if detail.y + detail.height <= note_y {
        render_entry_detail(state, detail, buf, mode);
    }

    let note = format!(
        "An entry is written when a session ends or sits idle for {}. Entries are kept for {} days.",
        age((state.logbook_after * 60) as i64),
        state.logbook_days
    );
    Paragraph::new(Line::from(Span::styled(
        note,
        sty(tokens::color::TEXT_DIM, None, mode),
    )))
    .render(
        Rect {
            y: note_y,
            height: 1,
            ..row(0, 0)
        },
        buf,
    );
}

/// `◀ Thu 3 Dec   Fri 4 Dec · today   ▶` … the day's file.
fn render_day_bar(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let prev = format_short_day(&shift_ymd(&state.logbook_date, -1));
    let cur = format_day_title(&state.logbook_date, &state.today_date);
    // Nothing after today: the arrow fades.
    let next_color = if state.logbook_date < state.today_date {
        tokens::color::TEXT_DIM
    } else {
        tokens::color::TEXT_FAINT
    };
    let path = if state.logbook_path.is_empty() {
        format!("~/.claude/watchkeeper/logbook/{}.md", state.logbook_date)
    } else {
        compact_home_path(&state.logbook_path, state.home_dir.as_deref())
    };
    // The search while it is typed or set; else the hint (`tui/05`).
    let (filter, filter_color) = if state.mode == InputMode::Filter {
        (
            format!("/{}_   ·   ", state.logbook_filter),
            tokens::color::ACCENT,
        )
    } else if !state.logbook_filter.trim().is_empty() {
        (
            format!("/{}   ·   ", state.logbook_filter),
            tokens::color::ACCENT,
        )
    } else {
        (
            format!("/ {}   ·   ", search_words(state)),
            tokens::color::TEXT_DIM,
        )
    };

    let left = vec![
        Span::styled(
            format!("◀ {prev}   "),
            sty(tokens::color::TEXT_DIM, None, mode),
        ),
        Span::styled(
            cur,
            sty(tokens::color::ACCENT, None, mode).add_modifier(Modifier::BOLD),
        ),
        Span::styled("   ▶", sty(next_color, None, mode)),
    ];
    let left_w: usize = left.iter().map(|s| s.content.chars().count()).sum();
    let right_w = path.chars().count() + filter.chars().count();
    let mut spans = left;
    spans.push(Span::raw(
        " ".repeat(usize::from(area.width).saturating_sub(left_w + right_w)),
    ));
    spans.push(Span::styled(filter, sty(filter_color, None, mode)));
    spans.push(Span::styled(path, sty(tokens::color::TEXT_DIM, None, mode)));
    Paragraph::new(Line::from(spans)).render(area, buf);
}

/// `search the last 30 days`, with the configured days.
pub fn search_words(state: &AppState) -> String {
    format!("search the last {} days", state.logbook_days)
}

/// `▁`…`█` by the day's share of the busiest day; `·` for none.
fn spark_glyph(count: usize, max_count: usize) -> char {
    let chars: Vec<char> = tokens::glyph::SPARKLINE.chars().collect();
    if count == 0 || max_count == 0 || chars.is_empty() {
        return '·';
    }
    let level = (count * chars.len())
        .div_ceil(max_count)
        .clamp(1, chars.len());
    chars[level - 1]
}

/// `last 14 days` · one sparkline row over the day numbers (4ch a day) ·
/// `sessions per day`. The shown day is highlighted.
fn render_chart(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let days: Vec<(String, usize)> = if state.logbook_range.is_empty() {
        (0..14)
            .rev()
            .map(|off| (shift_ymd(&state.today_date, -off), 0))
            .collect()
    } else {
        state
            .logbook_range
            .iter()
            .map(|d| (d.date.clone(), d.entries))
            .collect()
    };
    let max_entries = days.iter().map(|(_, n)| *n).max().unwrap_or(0);
    let label = format!("last {} days", days.len());
    let lead = label.chars().count() + 3;

    let mut glyph_row = vec![Span::raw(" ".repeat(lead))];
    let mut num_row = vec![
        Span::styled(label, sty(tokens::color::TEXT_DIM, None, mode)),
        Span::raw("   "),
    ];
    for (d, count) in &days {
        let shown = d == &state.logbook_date;
        let bg = shown.then_some(tokens::color::SELECTION);
        let color = if shown {
            tokens::color::ACCENT
        } else if *count == 0 {
            tokens::color::TEXT_FAINT
        } else {
            tokens::color::TEXT_MUTED
        };
        let day = d.rsplit('-').next().unwrap_or("0").trim_start_matches('0');
        let day = if day.is_empty() { "0" } else { day };
        glyph_row.push(Span::styled(
            format!("  {} ", spark_glyph(*count, max_entries)),
            sty(color, bg, mode),
        ));
        let num_style = if shown {
            sty(tokens::color::ACCENT, bg, mode).add_modifier(Modifier::BOLD)
        } else {
            sty(tokens::color::TEXT_DIM, None, mode)
        };
        num_row.push(Span::styled(
            pad_right(&format!("{}{day}", " ".repeat((5 - day.len()) / 2)), 4),
            num_style,
        ));
    }
    num_row.push(Span::styled(
        "   sessions per day",
        sty(tokens::color::TEXT_DIM, None, mode),
    ));
    Paragraph::new(vec![Line::from(glyph_row), Line::from(num_row)]).render(area, buf);
}

/// The row grid: 2ch 15ch 15ch 1fr 13ch 17ch, 2ch apart.
const MARK_W: usize = 2;
const TIME_W: usize = 15;
const FOLDER_W: usize = 15;
const STATE_W: usize = 13;
const STATUS_W: usize = 17;
const GAP: &str = "  ";

fn render_entries_box(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let entries = state.filtered_logbook();
    let word = if entries.len() == 1 {
        "entry"
    } else {
        "entries"
    };
    let block = boxed_block(
        Span::styled(
            format!(" {} {word} ", entries.len()),
            sty(tokens::color::TEXT, None, mode).add_modifier(Modifier::BOLD),
        ),
        tokens::color::BORDER,
        None,
        mode,
    );
    let inner = block.inner(area);
    block.render(area, buf);
    let content = Rect {
        x: inner.x + 1,
        width: inner.width.saturating_sub(2),
        ..inner
    };

    if entries.is_empty() {
        let words = if state.logbook_found.is_some() {
            format!("Nothing found in the last {} days", state.logbook_days)
        } else {
            "No logbook entries for this day".to_string()
        };
        Paragraph::new(Line::from(Span::styled(
            words,
            sty(tokens::color::TEXT_DIM, None, mode),
        )))
        .render(content, buf);
        return;
    }

    let max_rows = usize::from(inner.height);
    let offset = (state.logbook_selected + 1).saturating_sub(max_rows);
    let w = usize::from(content.width);
    let fixed = MARK_W + TIME_W + FOLDER_W + STATE_W + STATUS_W + GAP.len() * 5;
    let mission_w = w.saturating_sub(fixed);

    for (dy, e) in entries.iter().skip(offset).take(max_rows).enumerate() {
        let selected = offset + dy == state.logbook_selected;
        let y = inner.y + dy as u16;
        let bg = selected.then_some(tokens::color::SELECTION);
        if selected {
            let row_bg = match mode {
                ColorMode::NoColor => Style::default().add_modifier(Modifier::REVERSED),
                _ => Style::default().bg(tokens::color::SELECTION.to_ratatui(mode)),
            };
            super::fill_rect(
                buf,
                Rect {
                    y,
                    height: 1,
                    ..inner
                },
                row_bg,
            );
        }
        let s = |color| sty(color, bg, mode);
        let gap = || Span::styled(GAP, s(tokens::color::TEXT));
        let marker = if selected {
            tokens::glyph::SELECTED
        } else {
            ""
        };
        let mut folder_style = s(tokens::color::TEXT);
        if selected {
            folder_style = folder_style.add_modifier(Modifier::BOLD);
        }
        let (status, status_color) = entry_status(e);
        let mut spans = vec![
            Span::styled(pad_right(marker, MARK_W), s(tokens::color::ACCENT)),
            gap(),
            Span::styled(
                pad_right(&row_times(state, e), TIME_W),
                s(tokens::color::TEXT),
            ),
            gap(),
            Span::styled(
                pad_right(&truncate_chars(&e.folder, FOLDER_W), FOLDER_W),
                folder_style,
            ),
            gap(),
            Span::styled(
                pad_right(&truncate_chars(&e.mission, mission_w), mission_w),
                s(tokens::color::TEXT),
            ),
            gap(),
            Span::styled(
                pad_right(
                    &format!("{} {}", e.state.glyph(), e.state.lower_word()),
                    STATE_W,
                ),
                s(e.state.color()),
            ),
            gap(),
            Span::styled(pad_right(status, STATUS_W), s(status_color)),
        ];
        if selected && mode == ColorMode::NoColor {
            spans = spans
                .into_iter()
                .map(|sp| Span::styled(sp.content, sp.style.add_modifier(Modifier::REVERSED)))
                .collect();
        }
        Paragraph::new(Line::from(spans)).render(
            Rect {
                y,
                height: 1,
                ..content
            },
            buf,
        );
    }
}

/// `09:05 → 10:40`; `→ 10:40` when the start isn't known.
fn entry_times(state: &AppState, e: &LogbookEntryItem) -> String {
    let start = e
        .started_at
        .map(|at| format!("{} ", format_hhmm(at, state.tz_offset_secs)))
        .unwrap_or_default();
    let end = format_hhmm(e.ended_at, state.tz_offset_secs);
    format!("{start}{} {end}", tokens::glyph::ARROW)
}

/// The day of an entry a search found (`Thu 3 Dec`); `None` for the shown
/// day's own entries.
fn found_day(state: &AppState, e: &LogbookEntryItem) -> Option<String> {
    state
        .logbook_found
        .as_ref()
        .map(|_| format_short_day(&format_ymd(e.ended_at, state.tz_offset_secs)))
}

/// The list's time cell: `09:05 → 10:40`, or `3 Dec 09:05` for a search row.
fn row_times(state: &AppState, e: &LogbookEntryItem) -> String {
    match found_day(state, e) {
        Some(day) => {
            let date = day.split_once(' ').map_or(day.as_str(), |(_, d)| d);
            let at = e.started_at.unwrap_or(e.ended_at);
            format!("{date} {}", format_hhmm(at, state.tz_offset_secs))
        }
        None => entry_times(state, e),
    }
}

/// `ended`, or `idle, still open` in the stale color for an entry written
/// while the session sat idle.
fn entry_status(e: &LogbookEntryItem) -> (&str, tokens::ColorToken) {
    if e.reason == "idle" {
        ("idle, still open", tokens::color::STALE)
    } else {
        (e.reason.as_str(), tokens::color::TEXT_DIM)
    }
}

fn render_entry_detail(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let Some(e) = state.selected_logbook_entry() else {
        return;
    };
    let times = match found_day(state, &e) {
        Some(day) => format!("{day} · {}", entry_times(state, &e)),
        None => entry_times(state, &e),
    };
    let title = format!(
        " ## {} · {} — {} ",
        times,
        e.folder,
        truncate_chars(&e.mission, 64)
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
    let content = Rect {
        x: inner.x + 1,
        width: inner.width.saturating_sub(2),
        ..inner
    };

    // The chips on the last row, one blank row under the halves.
    let chips_h = if content.height >= 4 { 2 } else { 0 };
    if chips_h > 0 {
        let file = std::path::Path::new(&state.logbook_path)
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_else(|| format!("{}.md", state.logbook_date));
        let open = format!("open {file}");
        let chips = super::action_chips(
            state,
            &[
                ("↵", "resume in a new tab", true),
                ("y", "copy resume command", false),
                ("o", &open, false),
            ],
            mode,
        );
        Paragraph::new(chips).render(
            Rect {
                y: content.y + content.height - 1,
                height: 1,
                ..content
            },
            buf,
        );
    }
    let content = Rect {
        height: content.height - chips_h,
        ..content
    };

    // Two halves 4ch apart; a rule and 1ch of padding before the summary.
    let half = content.width.saturating_sub(4) / 2;
    let left = Rect {
        width: half + 1,
        ..content
    };
    let rule_x = content.x + half + 3;
    let right = Rect {
        x: rule_x + 2,
        width: (content.x + content.width).saturating_sub(rule_x + 2),
        ..content
    };
    render_detail_left(state, &e, left, buf, mode);
    for dy in 0..content.height.min(5) {
        Paragraph::new(Span::styled(
            tokens::glyph::BOX_V,
            sty(tokens::color::BORDER, None, mode),
        ))
        .render(
            Rect {
                x: rule_x,
                y: content.y + dy,
                width: 1,
                height: 1,
            },
            buf,
        );
    }
    render_detail_right(&e, right, buf, mode);
}

/// `state` `next` `folder` `resume`: the label 7ch, then 1ch apart.
fn render_detail_left(
    state: &AppState,
    e: &LogbookEntryItem,
    area: Rect,
    buf: &mut Buffer,
    mode: ColorMode,
) {
    let max_v = usize::from(area.width).saturating_sub(8);
    let home = state.home_dir.as_deref();
    let row = |label: &str, value: Span<'static>| {
        Line::from(vec![
            Span::styled(
                format!("{} ", pad_right(label, 7)),
                sty(tokens::color::TEXT_DIM, None, mode),
            ),
            value,
        ])
    };
    let text = |t: &str| {
        Span::styled(
            truncate_chars(t, max_v),
            sty(tokens::color::TEXT, None, mode),
        )
    };
    let lines = vec![
        row(
            "state",
            Span::styled(
                format!("{} {}", e.state.glyph(), e.state.lower_word()),
                sty(e.state.color(), None, mode),
            ),
        ),
        row("next", text(e.next.as_deref().unwrap_or("—"))),
        row("folder", text(&display_dir(&e.cwd, home))),
        row("resume", text(&display_resume(&e.cwd, &e.sid, home))),
    ];
    Paragraph::new(lines).render(area, buf);
}

/// The summary, when one was written: Goal, Done, Next, Blocked (8ch labels).
fn render_detail_right(e: &LogbookEntryItem, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let max_v = usize::from(area.width).saturating_sub(9);
    let row = |label: &str, value: &str, color| {
        Line::from(vec![
            Span::styled(
                format!("{} ", pad_right(label, 8)),
                sty(tokens::color::TEXT_MUTED, None, mode),
            ),
            Span::styled(truncate_chars(value, max_v), sty(color, None, mode)),
        ])
    };
    let mut lines = Vec::new();
    if let Some(sum) = &e.summary {
        let head = match e.summary_model.as_deref() {
            Some(m) => format!("summary · written by {m}"),
            None => "summary".to_string(),
        };
        lines.push(Line::from(Span::styled(
            head,
            sty(tokens::color::TEXT_DIM, None, mode),
        )));
        lines.push(row("Goal", &sum.goal, tokens::color::TEXT));
        lines.push(row("Done", &sum.done, tokens::color::TEXT));
        lines.push(row("Next", &sum.next, tokens::color::TEXT));
        // Dim only when nothing blocks; a real blocker reads like the rest.
        let nothing = sum.blocked.trim().eq_ignore_ascii_case("nothing");
        let blocked_color = if nothing {
            tokens::color::TEXT_DIM
        } else {
            tokens::color::TEXT
        };
        lines.push(row("Blocked", &sum.blocked, blocked_color));
    } else {
        // `logbook_summary=basic`: Goal is the mission, Next the next step.
        lines.push(Line::from(Span::styled(
            "summary",
            sty(tokens::color::TEXT_DIM, None, mode),
        )));
        lines.push(row("Goal", &e.mission, tokens::color::TEXT));
        if let Some(next) = &e.next {
            lines.push(row("Next", next, tokens::color::TEXT));
        }
    }
    Paragraph::new(lines).render(area, buf);
}
