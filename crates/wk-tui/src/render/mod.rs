//! Ratatui renderers styled exclusively from `crate::tokens`.

pub mod compact;
pub mod logbook;
pub mod overlay;
pub mod session;
pub mod settings;
pub mod signals;
pub mod watch;

use crate::model::{format_hhmmss, ChannelItem};
use crate::state::{AppState, InputMode, Tab};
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

/// `s` broken at spaces into lines of at most `width` characters; a word
/// longer than `width` is cut.
pub fn wrap_words(s: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in s.split_whitespace() {
        let len = cur.chars().count();
        if len > 0 && len + 1 + word.chars().count() > width {
            lines.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
        .into_iter()
        .map(|l| truncate_chars(&l, width))
        .collect()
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

    // Only the Watch list fits: no overlay, as no key below 80 columns
    // works one (`AppState::handle_narrow_key`).
    if area.width < tokens::layout::COMPACT_MIN_COLS {
        compact::render_narrow(state, area, buf, mode);
        return;
    }

    if area.width < tokens::layout::FULL_TABLE_MIN_COLS {
        compact::render_compact(state, area, buf, mode);
        render_active_overlay(state, area, buf, mode);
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

    let key_items: &[(&str, &str, bool)] = match state.tab {
        Tab::Watch => {
            if state.open_sid.is_some() {
                session::render_full(state, chunks[1], buf, mode);
                // tui/02's key bar; `↵ send reply` waits for M9.
                &[
                    ("esc", "back", false),
                    ("↑↓", "scroll", false),
                    ("^j", "jump to terminal", false),
                    ("a", "copy attach", false),
                    ("y", "copy resume", false),
                    ("m", "mute pings", false),
                    ("l", "logbook", false),
                ]
            } else {
                watch::render_full(state, chunks[1], buf, mode);
                // tui/01's key bar; `r reply` waits for M9.
                &[
                    ("↑↓", "move", false),
                    ("↵", "jump", false),
                    ("o", "open", false),
                    ("n", "next waiting", false),
                    ("/", "filter", false),
                    ("g", "group", false),
                    ("p", "pause pings", false),
                    (":", "commands", false),
                    ("?", "help", false),
                    ("q", "quit", false),
                ]
            }
        }
        Tab::Logbook => {
            logbook::render_full(state, chunks[1], buf, mode);
            // tui/05's key bar.
            &[
                ("←→", "day", false),
                ("↑↓", "entry", false),
                ("↵", "resume", false),
                ("y", "copy resume", false),
                ("o", "open file", false),
                ("/", "search", false),
                (":", "commands", false),
                ("q", "quit", false),
            ]
        }
        Tab::Signals => {
            signals::render_full(state, chunks[1], buf, mode);
            // tui/06's key bar.
            &[
                ("tab", "next box", false),
                ("space", "toggle", false),
                ("p", "pause 1h", false),
                ("t", "test", false),
                ("d", "ping when done", false),
                ("s", "Slack setup", false),
                ("4", "all settings", false),
                ("q", "quit", false),
            ]
        }
        Tab::Settings => {
            settings::render_full(state, chunks[1], buf, mode);
            // tui/07's key bar.
            &[
                ("↑↓", "setting", false),
                ("↵", "edit / save", true),
                ("esc", "cancel", false),
                ("d", "default", false),
                ("o", "open file", false),
                ("r", "recheck", false),
                ("q", "quit", false),
            ]
        }
    };
    render_key_bar_with_toast(
        &bar_keys(state, key_items),
        state.toast.as_ref(),
        chunks[2],
        buf,
        mode,
    );
    render_active_overlay(state, area, buf, mode);
}

/// Boxes of `heights` from the top of `area`, a blank row apart when that
/// fits; a box that doesn't fit is left out with the ones after it.
pub(crate) fn stack(area: Rect, heights: &[u16]) -> Vec<Rect> {
    let n = heights.len() as u16;
    let total: u16 = heights.iter().sum();
    let gap = u16::from(total + n.saturating_sub(1) <= area.height);
    let mut y = area.y;
    let mut out = Vec::new();
    for h in heights {
        if y + h > area.y + area.height {
            break;
        }
        out.push(Rect {
            y,
            height: *h,
            ..area
        });
        y += h + gap;
    }
    out
}

/// A box with a bold title; its rows 1 column in from the border.
pub(crate) fn titled_box(
    title: String,
    lines: Vec<Line<'static>>,
    selected: Option<usize>,
    area: Rect,
    buf: &mut Buffer,
    mode: ColorMode,
) {
    let block = boxed_block(
        Span::styled(
            format!(" {title} "),
            sty(tokens::color::TEXT, None, mode).add_modifier(Modifier::BOLD),
        ),
        tokens::color::BORDER,
        None,
        mode,
    );
    let inner = block.inner(area);
    block.render(area, buf);
    if let Some(row) = selected.filter(|r| (*r as u16) < inner.height) {
        let fill = match mode {
            ColorMode::NoColor => ratatui::style::Style::default().add_modifier(Modifier::REVERSED),
            _ => ratatui::style::Style::default().bg(tokens::color::SELECTION.to_ratatui(mode)),
        };
        fill_rect(
            buf,
            Rect {
                y: inner.y + row as u16,
                height: 1,
                ..inner
            },
            fill,
        );
    }
    let content = Rect {
        x: inner.x + 1,
        width: inner.width.saturating_sub(2),
        ..inner
    };
    for (i, line) in lines
        .into_iter()
        .enumerate()
        .take(usize::from(content.height))
    {
        let row = Rect {
            y: content.y + i as u16,
            height: 1,
            ..content
        };
        // Write over the selection fill without clearing its background; a
        // long row ends in `…` instead of a word cut off.
        let line = fit_line(line, usize::from(row.width));
        buf.set_line(row.x, row.y, &line, row.width);
    }
}

/// `rows` lines of `items`, the last one "··· N more" when they don't fit.
pub(crate) fn fit_rows(
    mut lines: Vec<Line<'static>>,
    rows: usize,
    mode: ColorMode,
) -> Vec<Line<'static>> {
    if lines.len() > rows && rows > 0 {
        let more = lines.len() - rows + 1;
        lines.truncate(rows - 1);
        lines.push(Line::from(Span::styled(
            format!("··· {more} more"),
            sty(tokens::color::TEXT_FAINT, None, mode),
        )));
    }
    lines
}

/// A key bar: the screen's keys that work, or, while a text field takes
/// the keys, what `↵` and `esc` do in it.
pub(crate) fn bar_keys<'a>(
    state: &AppState,
    items: &[(&'a str, &'a str, bool)],
) -> Vec<(&'a str, &'a str, bool)> {
    match (state.mode, state.tab) {
        (InputMode::ValueEdit, _) => vec![("↵", "save", true), ("esc", "cancel", false)],
        (InputMode::Filter, Tab::Logbook) => {
            vec![("↵", "search", false), ("esc", "cancel", false)]
        }
        (InputMode::Filter, _) => vec![("↵", "keep filter", false), ("esc", "clear filter", false)],
        _ => visible_keys(state, items),
    }
}

/// Keys that cannot work right now are left out (rule 3); see
/// `AppState::key_works`. On a muted session, `m` says it unmutes; while
/// pings are paused, `p` says it resumes them.
pub(crate) fn visible_keys<'a>(
    state: &AppState,
    items: &[(&'a str, &'a str, bool)],
) -> Vec<(&'a str, &'a str, bool)> {
    let muted = state.tab == Tab::Watch && state.selected_session().is_some_and(|s| s.muted);
    let paused = state.data.signals.paused_until.is_some();
    items
        .iter()
        .copied()
        .filter(|(k, _, _)| state.key_works(k))
        .map(|(k, label, accent)| match (k, label) {
            ("m", "mute pings") if muted => (k, "unmute pings", accent),
            ("m", "mute") if muted => (k, "unmute", accent),
            ("m", "mute pings for this session") if muted => {
                (k, "unmute pings for this session", accent)
            }
            ("p", "pause pings" | "pause for 1 hour") if paused => (k, "resume pings", accent),
            ("p", "pause 1h" | "pause") if paused => (k, "resume", accent),
            _ => (k, label, accent),
        })
        .collect()
}

/// A screen's action chips (`tui/01` and `tui/05` boxes): the keys that work
/// now, labels in the text colour, the primary key in the accent.
pub(crate) fn action_chips(
    state: &AppState,
    items: &[(&str, &str, bool)],
    mode: ColorMode,
) -> Line<'static> {
    let mut spans = Vec::new();
    for (k, label, accent) in visible_keys(state, items) {
        let mut c = chip(k, label, mode, accent);
        if let Some(last) = c.last_mut() {
            *last = Span::styled(format!(" {label}  "), sty(tokens::color::TEXT, None, mode));
        }
        spans.extend(c);
    }
    if let Some(last) = spans.last_mut() {
        let trimmed = last.content.trim_end().to_string();
        last.content = trimmed.into();
    }
    Line::from(spans)
}

fn render_active_overlay(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    match state.mode {
        InputMode::Palette => overlay::render_palette(state, area, buf, mode),
        InputMode::Help => overlay::render_help(state, area, buf, mode),
        _ => {}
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
    render_key_bar_with_toast(items, None, area, buf, mode);
}

/// The key bar: whole chips only (one that doesn't fit is left out, with
/// the ones after it), then a toast at the right when there is room.
pub fn render_key_bar_with_toast(
    items: &[(&str, &str, bool)],
    toast: Option<&(String, bool)>,
    area: Rect,
    buf: &mut Buffer,
    mode: ColorMode,
) {
    fill_rect(buf, area, bg_style(tokens::color::BAR, mode));
    let mut spans = vec![Span::styled(" ", bg_style(tokens::color::BAR, mode))];
    let mut used = 1;
    for (k, label, accent) in items {
        let chip = chip(k, label, mode, *accent);
        let w: usize = chip.iter().map(|s| s.content.chars().count()).sum();
        // The last chip's two trailing spaces may run past the edge.
        if used + w - 2 > usize::from(area.width) {
            break;
        }
        used += w;
        spans.extend(chip);
    }
    push_toast(
        &mut spans,
        toast,
        area.width,
        Some(tokens::color::BAR),
        mode,
    );
    Paragraph::new(Line::from(spans)).render(area, buf);
}

/// A toast at the right end of a row of chips, when 6 columns or more are left.
pub(crate) fn push_toast(
    spans: &mut Vec<Span<'static>>,
    toast: Option<&(String, bool)>,
    width: u16,
    bg: Option<tokens::ColorToken>,
    mode: ColorMode,
) {
    let Some((msg, is_err)) = toast else {
        return;
    };
    let used: usize = spans.iter().map(|s| s.content.chars().count()).sum();
    let avail = usize::from(width).saturating_sub(used + 2);
    if avail < 6 {
        return;
    }
    let txt = truncate_chars(msg, avail);
    let gap = usize::from(width).saturating_sub(used + txt.chars().count() + 1);
    let fill = match bg {
        Some(b) => bg_style(b, mode),
        None => Style::default(),
    };
    spans.push(Span::styled(" ".repeat(gap), fill));
    let col = if *is_err {
        tokens::color::BLOCKED
    } else {
        tokens::color::ACCENT
    };
    spans.push(Span::styled(format!("{txt} "), sty(col, bg, mode)));
}
