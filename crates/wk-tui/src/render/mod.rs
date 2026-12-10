//! Ratatui renderers styled exclusively from `crate::tokens`.

pub mod compact;
pub mod logbook;
pub mod session;
pub mod watch;

use crate::model::{format_hhmmss, ChannelItem};
use crate::state::{AppState, Tab};
use crate::tokens::{self, ColorMode};
use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Paragraph, Widget},
};

pub fn sty(fg: tokens::ColorToken, bg: Option<tokens::ColorToken>, mode: ColorMode) -> Style {
    let mut s = Style::default().fg(fg.to_ratatui(mode));
    if let Some(b) = bg {
        s = s.bg(b.to_ratatui(mode));
    }
    s
}

pub fn bg_style(bg: tokens::ColorToken, mode: ColorMode) -> Style {
    Style::default().bg(bg.to_ratatui(mode))
}

pub fn inverse_chip_style(fg_color: tokens::ColorToken, mode: ColorMode, accent: bool) -> Style {
    match mode {
        ColorMode::NoColor => Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD),
        _ => {
            let bg = if accent {
                tokens::color::ACCENT
            } else {
                fg_color
            };
            Style::default()
                .fg(tokens::color::BACKGROUND.to_ratatui(mode))
                .bg(bg.to_ratatui(mode))
                .add_modifier(Modifier::BOLD)
        }
    }
}

pub fn chip(key: &str, label: &str, mode: ColorMode, accent: bool) -> Vec<Span<'static>> {
    vec![
        Span::styled(
            format!(" {key} "),
            inverse_chip_style(tokens::color::TEXT, mode, accent),
        ),
        Span::styled(
            format!(" {label}  "),
            sty(tokens::color::TEXT_MUTED, None, mode),
        ),
    ]
}

pub fn truncate_chars(s: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    let count = s.chars().count();
    if count <= max {
        return s.to_string();
    }
    if max == 1 {
        return "…".to_string();
    }
    let mut out: String = s.chars().take(max - 1).collect();
    out.push('…');
    out
}

/// Fit a line into `w` columns. A line that is too long ends in `…`, cut at
/// the last space of the span being cut when it has one, so no word is
/// clipped halfway.
pub fn fit_line(line: Line<'static>, w: usize) -> Line<'static> {
    let total: usize = line.spans.iter().map(|s| s.content.chars().count()).sum();
    if total <= w {
        return line;
    }
    let Line {
        spans,
        style,
        alignment,
    } = line;
    let mut room = w.saturating_sub(1);
    let mut out: Vec<Span<'static>> = Vec::new();
    let mut tail_style = Style::default();
    for span in spans {
        let n = span.content.chars().count();
        if n <= room {
            room -= n;
            out.push(span);
            continue;
        }
        tail_style = span.style;
        let chars: Vec<char> = span.content.chars().collect();
        let mut keep = room;
        let mid_word = keep > 0 && !chars[keep].is_whitespace() && !chars[keep - 1].is_whitespace();
        if mid_word {
            if let Some(sp) = chars[..keep].iter().rposition(|c| c.is_whitespace()) {
                if sp > 0 {
                    keep = sp;
                }
            }
        }
        let kept: String = chars[..keep].iter().collect();
        let kept = kept.trim_end().to_string();
        if !kept.is_empty() {
            out.push(Span::styled(kept, span.style));
        }
        break;
    }
    if w > 0 {
        out.push(Span::styled("…", tail_style));
    }
    Line {
        spans: out,
        style,
        alignment,
    }
}

pub fn pad_right(s: &str, width: usize) -> String {
    let clipped = truncate_chars(s, width);
    let len = clipped.chars().count();
    if len >= width {
        clipped
    } else {
        format!("{clipped}{}", " ".repeat(width - len))
    }
}

pub fn pad_left(s: &str, width: usize) -> String {
    let clipped = truncate_chars(s, width);
    let len = clipped.chars().count();
    if len >= width {
        clipped
    } else {
        format!("{}{clipped}", " ".repeat(width - len))
    }
}

pub fn channels_summary(chs: &[ChannelItem]) -> String {
    let active: Vec<&str> = chs
        .iter()
        .filter(|c| c.on)
        .map(|c| c.label.as_str())
        .collect();
    if active.is_empty() {
        "off".to_string()
    } else {
        active.join(" + ")
    }
}

pub fn fill_rect(buf: &mut Buffer, area: Rect, style: Style) {
    for y in area.y..area.y.saturating_add(area.height) {
        for x in area.x..area.x.saturating_add(area.width) {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.set_char(' ').set_style(style);
            }
        }
    }
}

pub fn boxed_block<'a>(
    title: impl Into<Line<'a>>,
    border: tokens::ColorToken,
    surface: Option<tokens::ColorToken>,
    mode: ColorMode,
) -> Block<'a> {
    let border_set = ratatui::symbols::border::Set {
        top_left: tokens::glyph::BOX_TL,
        top_right: tokens::glyph::BOX_TR,
        bottom_left: tokens::glyph::BOX_BL,
        bottom_right: tokens::glyph::BOX_BR,
        horizontal_top: tokens::glyph::BOX_H,
        horizontal_bottom: tokens::glyph::BOX_H,
        vertical_left: tokens::glyph::BOX_V,
        vertical_right: tokens::glyph::BOX_V,
    };
    let mut b = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Plain)
        .border_set(border_set)
        .border_style(sty(border, surface, mode))
        .title(title);
    if let Some(bg) = surface {
        b = b.style(bg_style(bg, mode));
    }
    b
}

pub fn render(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    fill_rect(buf, area, bg_style(tokens::color::BACKGROUND, mode));
    if area.width == 0 || area.height == 0 {
        return;
    }

    if area.width < tokens::layout::COMPACT_MIN_COLS {
        compact::render_narrow(state, area, buf, mode);
        return;
    }

    if area.width < tokens::layout::FULL_TABLE_MIN_COLS {
        compact::render_compact(state, area, buf, mode);
        return;
    }

    // Full >= 120 cols layout: tab bar (1 row), body, key bar (1 row)
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(3),
            Constraint::Length(1),
        ])
        .split(area);

    render_tab_bar(state, chunks[0], buf, mode);

    match state.tab {
        Tab::Watch => {
            if state.open_sid.is_some() {
                session::render_full(state, chunks[1], buf, mode);
                // tui/02's key bar, less what needs M7 or M9.
                render_key_bar(
                    &[
                        ("esc", "back", false),
                        ("↑↓", "scroll", false),
                        ("l", "logbook", false),
                    ],
                    chunks[2],
                    buf,
                    mode,
                );
            } else {
                watch::render_full(state, chunks[1], buf, mode);
                // tui/01's key bar, less what needs M7 or M9.
                render_key_bar(
                    &[
                        ("↑↓", "move", false),
                        ("o", "open", true),
                        ("/", "filter", false),
                        ("g", "group", false),
                        ("q", "quit", false),
                    ],
                    chunks[2],
                    buf,
                    mode,
                );
            }
        }
        Tab::Logbook => {
            logbook::render_full(state, chunks[1], buf, mode);
            // tui/05's key bar, less what needs M7 (resume, copy, open file,
            // commands) and the 30-day search `/` stands for there.
            render_key_bar(
                &[
                    ("←→", "day", false),
                    ("↑↓", "entry", false),
                    ("q", "quit", false),
                ],
                chunks[2],
                buf,
                mode,
            );
        }
        Tab::Signals | Tab::Settings => {
            render_readonly_tab(state, chunks[1], buf, mode);
            render_key_bar(
                &[
                    ("1", "watch", false),
                    ("2", "logbook", false),
                    ("3", "signals", false),
                    ("4", "settings", false),
                    ("q", "quit", false),
                ],
                chunks[2],
                buf,
                mode,
            );
        }
    }
}

pub fn render_tab_bar(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    fill_rect(buf, area, bg_style(tokens::color::TAB_BAR, mode));

    let tabs = [
        (Tab::Watch, "1 Watch"),
        (Tab::Logbook, "2 Logbook"),
        (Tab::Signals, "3 Signals"),
        (Tab::Settings, "4 Settings"),
    ];

    let mut left = vec![Span::styled(
        " watchkeeper  ",
        sty(tokens::color::ACCENT, Some(tokens::color::TAB_BAR), mode).add_modifier(Modifier::BOLD),
    )];

    for (tab, label) in tabs {
        let active = state.tab == tab;
        let st = if active {
            inverse_chip_style(tokens::color::ACCENT, mode, true)
        } else {
            sty(
                tokens::color::TEXT_MUTED,
                Some(tokens::color::TAB_BAR),
                mode,
            )
        };
        left.push(Span::styled(format!(" {label} "), st));
        left.push(Span::styled(" ", bg_style(tokens::color::TAB_BAR, mode)));
    }

    let sig = &state.data.signals;
    let status_note = if let Some(until) = sig.paused_until {
        format!(
            "paused until {}",
            crate::model::format_hhmm(until, state.tz_offset_secs)
        )
    } else if let Some(until) = sig.quiet_until {
        format!(
            "quiet until {}",
            crate::model::format_hhmm(until, state.tz_offset_secs)
        )
    } else {
        channels_summary(&sig.channels)
    };
    let right_txt = format!(
        "signals {status_note} · {}/{} today  {} ",
        sig.sent_today,
        sig.daily_max,
        format_hhmmss(state.now, state.tz_offset_secs)
    );
    let left_len: usize = left.iter().map(|s| s.content.chars().count()).sum();
    let right_len = right_txt.chars().count();
    let gap = usize::from(area.width).saturating_sub(left_len + right_len);
    left.push(Span::styled(
        " ".repeat(gap),
        bg_style(tokens::color::TAB_BAR, mode),
    ));
    left.push(Span::styled(
        right_txt,
        sty(tokens::color::TEXT_DIM, Some(tokens::color::TAB_BAR), mode),
    ));

    Paragraph::new(Line::from(left)).render(area, buf);
}

pub fn render_key_bar(items: &[(&str, &str, bool)], area: Rect, buf: &mut Buffer, mode: ColorMode) {
    fill_rect(buf, area, bg_style(tokens::color::BAR, mode));
    let mut spans = vec![Span::styled(" ", bg_style(tokens::color::BAR, mode))];
    for (k, label, accent) in items {
        spans.extend(chip(k, label, mode, *accent));
    }
    Paragraph::new(Line::from(spans)).render(area, buf);
}

fn render_readonly_tab(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let inner = Rect {
        x: area.x + 2,
        y: area.y + 1,
        width: area.width.saturating_sub(4),
        height: area.height.saturating_sub(2),
    };
    let title = match state.tab {
        Tab::Signals => " Signals (actions arrive in M7) ",
        Tab::Settings => " Settings & Doctor (actions arrive in M7) ",
        _ => "",
    };
    let block = boxed_block(
        Span::styled(title, sty(tokens::color::ACCENT, None, mode)),
        tokens::color::BORDER,
        Some(tokens::color::SURFACE),
        mode,
    );
    let content_area = block.inner(inner);
    block.render(inner, buf);

    let sig = &state.data.signals;
    let mut lines = Vec::new();
    match state.tab {
        Tab::Signals => {
            lines.push(Line::from(vec![
                Span::styled("channels   ", sty(tokens::color::TEXT_DIM, None, mode)),
                Span::styled(
                    channels_summary(&sig.channels),
                    sty(tokens::color::TEXT, None, mode),
                ),
            ]));
            lines.push(Line::from(vec![
                Span::styled("quota      ", sty(tokens::color::TEXT_DIM, None, mode)),
                Span::styled(
                    format!("{}/{} sent today", sig.sent_today, sig.daily_max),
                    sty(tokens::color::TEXT, None, mode),
                ),
            ]));
            if !state.data.problems.is_empty() {
                lines.push(Line::default());
                for p in &state.data.problems {
                    lines.push(Line::from(vec![
                        Span::styled("! ", sty(tokens::color::BLOCKED, None, mode)),
                        Span::styled(p.title.clone(), sty(tokens::color::TEXT, None, mode)),
                    ]));
                }
            }
        }
        Tab::Settings => {
            lines.push(Line::from(Span::styled(
                "Interactive settings editor and doctor checks arrive in M7.",
                sty(tokens::color::TEXT_MUTED, None, mode),
            )));
            lines.push(Line::from(Span::styled(
                "Run `watchkeeper config list` or `watchkeeper doctor` from your shell today.",
                sty(tokens::color::TEXT_DIM, None, mode),
            )));
        }
        _ => {}
    }
    Paragraph::new(lines).render(content_area, buf);
}
