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
        render_active_overlay(state, area, buf, mode);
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
                let can_reply = state
                    .selected_session()
                    .is_some_and(|s| s.can_reply || s.can_answer);
                if can_reply {
                    &[
                        ("esc", "back", false),
                        ("↑↓", "scroll", false),
                        ("r", "reply", true),
                        ("^j", "jump", false),
                        ("a", "attach", false),
                        ("y", "resume", false),
                        ("m", "mute", false),
                        ("l", "logbook", false),
                        ("?", "help", false),
                        ("q", "quit", false),
                    ]
                } else {
                    &[
                        ("esc", "back", false),
                        ("↑↓", "scroll", false),
                        ("^j", "jump", true),
                        ("a", "attach", false),
                        ("y", "resume", false),
                        ("m", "mute", false),
                        ("l", "logbook", false),
                        ("?", "help", false),
                        ("q", "quit", false),
                    ]
                }
            } else {
                watch::render_full(state, chunks[1], buf, mode);
                &[
                    ("↑↓", "move", false),
                    ("↵", "jump", true),
                    ("o", "open", false),
                    ("n", "next", false),
                    ("/", "filter", false),
                    ("g", "group", false),
                    ("p", "pause", false),
                    ("m", "mute", false),
                    (":", "cmds", false),
                    ("?", "help", false),
                    ("q", "quit", false),
                ]
            }
        }
        Tab::Logbook => {
            logbook::render_full(state, chunks[1], buf, mode);
            &[
                ("←→", "day", false),
                ("↑↓", "entry", false),
                ("↵", "resume", true),
                ("y", "copy", false),
                ("o", "open file", false),
                ("/", "search", false),
                (":", "cmds", false),
                ("q", "quit", false),
            ]
        }
        Tab::Signals => {
            signals::render_full(state, chunks[1], buf, mode);
            &[
                ("tab", "next box", false),
                ("space", "toggle", false),
                ("p", "pause 1h", false),
                ("t", "test", false),
                ("d", "when done", false),
                ("s", "Slack setup", false),
                ("4", "settings", false),
                ("q", "quit", false),
            ]
        }
        Tab::Settings => {
            settings::render_full(state, chunks[1], buf, mode);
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
    render_key_bar_with_toast(key_items, state.toast.as_ref(), chunks[2], buf, mode);
    render_active_overlay(state, area, buf, mode);
}

fn render_active_overlay(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    match state.mode {
        InputMode::Palette => overlay::render_palette(state, area, buf, mode),
        InputMode::Permission | InputMode::DenyReason => {
            overlay::render_permission(state, area, buf, mode)
        }
        InputMode::ConfirmSend => overlay::render_confirm_send(state, area, buf, mode),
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

pub fn render_key_bar_with_toast(
    items: &[(&str, &str, bool)],
    toast: Option<&(String, bool)>,
    area: Rect,
    buf: &mut Buffer,
    mode: ColorMode,
) {
    fill_rect(buf, area, bg_style(tokens::color::BAR, mode));
    let mut spans = vec![Span::styled(" ", bg_style(tokens::color::BAR, mode))];
    for (k, label, accent) in items {
        spans.extend(chip(k, label, mode, *accent));
    }
    if let Some((msg, is_err)) = toast {
        let used: usize = spans.iter().map(|s| s.content.chars().count()).sum();
        let avail = usize::from(area.width).saturating_sub(used + 2);
        if avail >= 6 {
            let txt = truncate_chars(msg, avail);
            let gap = usize::from(area.width).saturating_sub(used + txt.chars().count() + 1);
            spans.push(Span::styled(
                " ".repeat(gap),
                bg_style(tokens::color::BAR, mode),
            ));
            let col = if *is_err {
                tokens::color::BLOCKED
            } else {
                tokens::color::ACCENT
            };
            spans.push(Span::styled(
                format!("{txt} "),
                sty(col, Some(tokens::color::BAR), mode),
            ));
        }
    }
    Paragraph::new(Line::from(spans)).render(area, buf);
}
