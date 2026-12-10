//! Command palette (`04-command-palette.png`) and `?` Help modal overlays.

use super::{fill_rect, pad_left, pad_right, render_key_bar, sty, truncate_chars};
use crate::state::{AppState, Tab};
use crate::tokens::{self, ColorMode};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Paragraph, Widget},
};

fn dim_backdrop(area: Rect, buf: &mut Buffer, mode: ColorMode) {
    for y in area.y..area.y.saturating_add(area.height) {
        for x in area.x..area.x.saturating_add(area.width) {
            if let Some(cell) = buf.cell_mut((x, y)) {
                if mode == ColorMode::NoColor {
                    cell.set_style(Style::default());
                } else {
                    cell.set_style(
                        Style::default()
                            .fg(tokens::color::TEXT_FAINT.to_ratatui(mode))
                            .bg(tokens::color::SCRIM.to_ratatui(mode)),
                    );
                }
            }
        }
    }
}

fn centered_modal(area: Rect, max_w: u16, max_h: u16) -> Rect {
    let w = area
        .width
        .saturating_sub(6)
        .min(max_w)
        .max(36.min(area.width));
    let h = area
        .height
        .saturating_sub(4)
        .min(max_h)
        .max(10.min(area.height));
    let x = area.x + area.width.saturating_sub(w) / 2;
    let y = area.y + area.height.saturating_sub(h) / 2;
    Rect {
        x,
        y,
        width: w,
        height: h,
    }
}

fn modal_block(mode: ColorMode) -> Block<'static> {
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
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Plain)
        .border_set(border_set)
        .border_style(sty(
            tokens::color::PALETTE_BORDER,
            Some(tokens::color::SURFACE),
            mode,
        ))
        .style(Style::default().bg(tokens::color::SURFACE.to_ratatui(mode)))
}

/// Rows of the palette list, in screen order.
enum PaletteRow {
    Group(&'static str),
    Item(usize),
    More(usize),
    Gap,
}

fn palette_rows(entries: &[crate::state::PaletteEntry], more_sessions: usize) -> Vec<PaletteRow> {
    let mut flat = Vec::new();
    let mut last_g = "";
    for (idx, e) in entries.iter().enumerate() {
        if e.group != last_g {
            if !last_g.is_empty() {
                if last_g == "sessions · jump" && more_sessions > 0 {
                    flat.push(PaletteRow::More(more_sessions));
                }
                flat.push(PaletteRow::Gap);
            }
            flat.push(PaletteRow::Group(e.group));
            last_g = e.group;
        }
        flat.push(PaletteRow::Item(idx));
    }
    if last_g == "sessions · jump" && more_sessions > 0 {
        flat.push(PaletteRow::More(more_sessions));
    }
    flat
}

/// `04-command-palette`: 102 columns wide, under the stats row, as tall as
/// its rows. Sessions use the grid 2ch ▶ · 2ch state · 14ch folder · mission ·
/// 6ch age · 2ch ↵; actions 2ch · label · 6ch key; closed rows 2ch · 14ch
/// folder · mission · 15ch times. One column of padding inside the border.
pub fn render_palette(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    dim_backdrop(area, buf, mode);
    let entries = state.palette_items();
    let flat = palette_rows(&entries, state.palette_more_sessions());

    // Border, prompt and rule, then the list.
    let want = u16::try_from(flat.len() + 4).unwrap_or(u16::MAX);
    let avail = area.height.saturating_sub(1);
    let h = want.min(avail);
    let w = area
        .width
        .saturating_sub(6)
        .min(102)
        .max(36.min(area.width));
    let modal = Rect {
        x: area.x + area.width.saturating_sub(w) / 2,
        y: area.y + 2.min(avail.saturating_sub(h)),
        width: w,
        height: h,
    };
    fill_rect(
        buf,
        modal,
        Style::default().bg(tokens::color::SURFACE.to_ratatui(mode)),
    );
    let block = modal_block(mode);
    let inner = block.inner(modal);
    block.render(modal, buf);

    if inner.height >= 3 {
        render_palette_body(state, &entries, &flat, inner, buf, mode);
    }

    if area.height > 1 {
        let key_bar_area = Rect {
            x: area.x,
            y: area.y + area.height - 1,
            width: area.width,
            height: 1,
        };
        render_key_bar(
            &[
                ("type", "filter by folder, mission or action", false),
                ("↑↓", "choose", false),
                ("↵", "run", true),
                ("esc", "close", false),
            ],
            key_bar_area,
            buf,
            mode,
        );
    }
}

fn render_palette_body(
    state: &AppState,
    entries: &[crate::state::PaletteEntry],
    flat: &[PaletteRow],
    inner: Rect,
    buf: &mut Buffer,
    mode: ColorMode,
) {
    use crate::state::PaletteKind;
    let surface = Some(tokens::color::SURFACE);
    let row_at = |dy: u16| Rect {
        x: inner.x,
        y: inner.y + dy,
        width: inner.width,
        height: 1,
    };

    // Prompt: ":", the accent input bar, the query or its placeholder, the count.
    let count_txt = format!("{} results ", state.palette_result_count());
    let (q_text, q_col) = if state.palette_query.is_empty() {
        (
            "type a command or a session".to_string(),
            tokens::color::TEXT_DIM,
        )
    } else {
        (state.palette_query.clone(), tokens::color::TEXT)
    };
    let gap = usize::from(inner.width)
        .saturating_sub(4 + q_text.chars().count() + count_txt.chars().count());
    Paragraph::new(Line::from(vec![
        Span::styled(
            " : ",
            sty(tokens::color::ACCENT, surface, mode).add_modifier(Modifier::BOLD),
        ),
        Span::styled("▌", sty(tokens::color::ACCENT, surface, mode)),
        Span::styled(q_text, sty(q_col, surface, mode)),
        Span::styled(" ".repeat(gap), sty(tokens::color::TEXT, surface, mode)),
        Span::styled(count_txt, sty(tokens::color::TEXT_DIM, surface, mode)),
    ]))
    .render(row_at(0), buf);

    Paragraph::new(Line::from(Span::styled(
        tokens::glyph::RULE.repeat(usize::from(inner.width)),
        sty(tokens::color::BORDER, surface, mode),
    )))
    .render(row_at(1), buf);

    let vis = usize::from(inner.height.saturating_sub(2));
    let sel_flat = flat
        .iter()
        .position(|r| matches!(r, PaletteRow::Item(i) if *i == state.palette_selected))
        .unwrap_or(0);
    let offset = (sel_flat + 1).saturating_sub(vis);

    let iw = usize::from(inner.width);
    for (dy, r) in flat.iter().skip(offset).take(vis).enumerate() {
        let row_rect = row_at(2 + dy as u16);
        match *r {
            PaletteRow::Gap => {}
            PaletteRow::More(n) => {
                Paragraph::new(Line::from(Span::styled(
                    format!(" ··· {n} more sessions"),
                    sty(tokens::color::TEXT_FAINT, surface, mode),
                )))
                .render(row_rect, buf);
            }
            PaletteRow::Group(g) => {
                Paragraph::new(Line::from(Span::styled(
                    format!(" {g}"),
                    sty(tokens::color::TEXT_DIM, surface, mode),
                )))
                .render(row_rect, buf);
            }
            PaletteRow::Item(idx) => {
                let e = &entries[idx];
                let selected = idx == state.palette_selected;
                let bg = Some(if selected {
                    tokens::color::SELECTION
                } else {
                    tokens::color::SURFACE
                });
                if selected {
                    let fill = match mode {
                        ColorMode::NoColor => Style::default().add_modifier(Modifier::REVERSED),
                        _ => sty(tokens::color::TEXT, bg, mode),
                    };
                    fill_rect(buf, row_rect, fill);
                }
                let plain = |s: String, c: tokens::ColorToken| Span::styled(s, sty(c, bg, mode));
                let mark = if selected {
                    format!("{} ", tokens::glyph::SELECTED)
                } else {
                    "  ".to_string()
                };
                let mut spans = vec![
                    plain(" ".into(), tokens::color::TEXT),
                    plain(mark, tokens::color::ACCENT),
                    plain(" ".into(), tokens::color::TEXT),
                ];
                let folder = |s: &str| {
                    let st = sty(tokens::color::TEXT, bg, mode);
                    let st = if selected {
                        st.add_modifier(Modifier::BOLD)
                    } else {
                        st
                    };
                    Span::styled(pad_right(s, 14), st)
                };
                match e.kind {
                    PaletteKind::SessionJump(_) => {
                        let mission_w = iw.saturating_sub(33);
                        let (glyph, gcol) = e
                            .state
                            .map(|k| (k.glyph(), k.color()))
                            .unwrap_or((" ", tokens::color::TEXT));
                        spans.push(plain(pad_right(glyph, 2), gcol));
                        spans.push(plain(" ".into(), tokens::color::TEXT));
                        spans.push(folder(&e.label));
                        spans.push(plain(" ".into(), tokens::color::TEXT));
                        let prefix = if e.permission { "permission? " } else { "" };
                        let pre = truncate_chars(prefix, mission_w);
                        let rest = mission_w.saturating_sub(pre.chars().count());
                        spans.push(plain(pre, tokens::color::NEEDS_YOU));
                        spans.push(plain(pad_right(&e.detail, rest), tokens::color::TEXT));
                        spans.push(plain(" ".into(), tokens::color::TEXT));
                        let age_col = if e.stale {
                            tokens::color::STALE
                        } else {
                            tokens::color::TEXT_MUTED
                        };
                        spans.push(plain(pad_right(&e.right, 6), age_col));
                        spans.push(plain(" ".into(), tokens::color::TEXT));
                        let enter = if selected { "↵" } else { "" };
                        spans.push(plain(pad_right(enter, 2), tokens::color::ACCENT));
                    }
                    PaletteKind::CopyResume(_) => {
                        let mission_w = iw.saturating_sub(36);
                        spans.push(folder(&e.label));
                        spans.push(plain(" ".into(), tokens::color::TEXT));
                        spans.push(plain(pad_right(&e.detail, mission_w), tokens::color::TEXT));
                        spans.push(plain(" ".into(), tokens::color::TEXT));
                        spans.push(plain(pad_left(&e.right, 15), tokens::color::TEXT_DIM));
                    }
                    _ => {
                        let label_w = iw.saturating_sub(12);
                        let label = truncate_chars(&e.label, label_w);
                        let used = label.chars().count();
                        spans.push(plain(label, tokens::color::TEXT));
                        let detail = if e.detail.is_empty() || used + 1 >= label_w {
                            String::new()
                        } else {
                            truncate_chars(&format!(" {}", e.detail), label_w - used)
                        };
                        let used = used + detail.chars().count();
                        spans.push(plain(detail, tokens::color::TEXT_DIM));
                        spans.push(plain(
                            " ".repeat(label_w.saturating_sub(used)),
                            tokens::color::TEXT,
                        ));
                        spans.push(plain(" ".into(), tokens::color::TEXT));
                        spans.push(plain(pad_left(&e.right, 6), tokens::color::TEXT_MUTED));
                    }
                }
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

pub fn render_help(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    dim_backdrop(area, buf, mode);
    let modal = centered_modal(area, 86, 24);
    fill_rect(
        buf,
        modal,
        Style::default().bg(tokens::color::SURFACE.to_ratatui(mode)),
    );
    let block = modal_block(mode);
    let inner = block.inner(modal);
    block.render(modal, buf);

    let (title, raw_keys): (&str, &[(&str, &str)]) = match (state.tab, state.open_sid.is_some()) {
        (Tab::Watch, false) => ("Watch keys", tokens::keys::WATCH),
        (Tab::Watch, true) => ("Session keys", tokens::keys::SESSION),
        (Tab::Logbook, _) => ("Logbook keys", tokens::keys::LOGBOOK),
        (Tab::Signals, _) => ("Signals keys", tokens::keys::SIGNALS),
        (Tab::Settings, _) => ("Settings keys", tokens::keys::SETTINGS),
    };

    let mut lines = vec![
        Line::from(Span::styled(
            format!(" ? Keyboard shortcuts — {title}"),
            sty(tokens::color::ACCENT, Some(tokens::color::SURFACE), mode)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(
            tokens::glyph::RULE.repeat(usize::from(inner.width)),
            sty(tokens::color::BORDER, Some(tokens::color::SURFACE), mode),
        )),
    ];

    // Pre-M9: no reply keys. Then only the keys that work now (rule 3),
    // with the words they do (`p` resumes while paused, `m` unmutes).
    let items: Vec<(&str, &str, bool)> = raw_keys
        .iter()
        .filter(|(k, desc)| !(*k == "r" && desc.contains("reply")) && *desc != "send reply")
        .map(|(k, desc)| (*k, *desc, false))
        .collect();
    for (k, desc, _) in super::visible_keys(state, &items) {
        lines.push(Line::from(vec![
            Span::styled(
                format!("  {: <10}", k),
                sty(tokens::color::ACCENT, Some(tokens::color::SURFACE), mode)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                // The keys table names the setting; Help shows its number.
                desc.replace("logbook_days", &state.logbook_days.to_string()),
                sty(tokens::color::TEXT, Some(tokens::color::SURFACE), mode),
            ),
        ]));
    }

    let muted = sty(
        tokens::color::TEXT_MUTED,
        Some(tokens::color::SURFACE),
        mode,
    );
    // The global keys a row each when they fit; else as many rows of
    // `key desc` pairs as the width needs.
    if lines.len() + 2 + tokens::keys::GLOBAL.len() > usize::from(inner.height) {
        let width = usize::from(inner.width).saturating_sub(2);
        let mut rows: Vec<Line<'static>> = Vec::new();
        let mut row: Vec<Span<'static>> = vec![Span::styled("  ", muted)];
        let mut used = 0usize;
        for (k, desc) in tokens::keys::GLOBAL {
            let n = k.chars().count() + 1 + desc.chars().count() + 3;
            if used > 0 && used + n > width {
                rows.push(Line::from(std::mem::replace(
                    &mut row,
                    vec![Span::styled("  ", muted)],
                )));
                used = 0;
            }
            row.push(Span::styled(
                k.to_string(),
                muted.add_modifier(Modifier::BOLD),
            ));
            row.push(Span::styled(format!(" {desc}   "), muted));
            used += n;
        }
        rows.push(Line::from(row));
        if lines.len() + 2 + rows.len() <= usize::from(inner.height) {
            lines.push(Line::default());
        }
        lines.push(Line::from(Span::styled(
            "  Global keys",
            sty(tokens::color::TEXT_DIM, Some(tokens::color::SURFACE), mode),
        )));
        lines.extend(rows);
        Paragraph::new(lines).render(inner, buf);
        render_help_bar(area, buf, mode);
        return;
    }
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(
        "  Global keys",
        sty(tokens::color::TEXT_DIM, Some(tokens::color::SURFACE), mode),
    )));
    for (k, desc) in tokens::keys::GLOBAL {
        lines.push(Line::from(vec![
            Span::styled(
                format!("  {: <10}", *k),
                sty(
                    tokens::color::TEXT_MUTED,
                    Some(tokens::color::SURFACE),
                    mode,
                )
                .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                *desc,
                sty(
                    tokens::color::TEXT_MUTED,
                    Some(tokens::color::SURFACE),
                    mode,
                ),
            ),
        ]));
    }

    Paragraph::new(lines).render(inner, buf);
    render_help_bar(area, buf, mode);
}

/// Help's own key bar on the screen's last row.
fn render_help_bar(area: Rect, buf: &mut Buffer, mode: ColorMode) {
    if area.height > 1 {
        let key_bar_area = Rect {
            x: area.x,
            y: area.y + area.height - 1,
            width: area.width,
            height: 1,
        };
        render_key_bar(
            &[("?", "toggle", false), ("esc", "close", true)],
            key_bar_area,
            buf,
            mode,
        );
    }
}
