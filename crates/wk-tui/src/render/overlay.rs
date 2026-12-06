//! Command palette (`04-command-palette.png`) and `?` Help modal overlays.

use super::{boxed_block, fill_rect, pad_right, render_key_bar, sty, truncate_chars};
use crate::model::compact_home_path;
use crate::state::{AppState, InputMode, PendingSend, Tab};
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

pub fn render_palette(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    dim_backdrop(area, buf, mode);
    let modal = centered_modal(area, 102, 26);
    fill_rect(
        buf,
        modal,
        Style::default().bg(tokens::color::SURFACE.to_ratatui(mode)),
    );
    let block = modal_block(mode);
    let inner = block.inner(modal);
    block.render(modal, buf);

    if inner.height < 4 {
        return;
    }

    let entries = state.palette_items();
    let count_txt = format!("{} results ", entries.len());
    let prompt_rect = Rect {
        x: inner.x,
        y: inner.y,
        width: inner.width,
        height: 1,
    };
    let rule_rect = Rect {
        x: inner.x,
        y: inner.y + 1,
        width: inner.width,
        height: 1,
    };
    let list_rect = Rect {
        x: inner.x,
        y: inner.y + 2,
        width: inner.width,
        height: inner.height.saturating_sub(2),
    };

    let q_display = if state.palette_query.is_empty() {
        "▌ type a command or a session".to_string()
    } else {
        format!("{}▌", state.palette_query)
    };
    let q_col = if state.palette_query.is_empty() {
        tokens::color::TEXT_DIM
    } else {
        tokens::color::TEXT
    };
    let gap = usize::from(prompt_rect.width)
        .saturating_sub(3 + q_display.chars().count() + count_txt.chars().count());
    Paragraph::new(Line::from(vec![
        Span::styled(
            " : ",
            sty(tokens::color::ACCENT, Some(tokens::color::SURFACE), mode)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(q_display, sty(q_col, Some(tokens::color::SURFACE), mode)),
        Span::styled(
            " ".repeat(gap),
            Style::default().bg(tokens::color::SURFACE.to_ratatui(mode)),
        ),
        Span::styled(
            count_txt,
            sty(tokens::color::TEXT_DIM, Some(tokens::color::SURFACE), mode),
        ),
    ]))
    .render(prompt_rect, buf);

    Paragraph::new(Line::from(Span::styled(
        tokens::glyph::RULE.repeat(usize::from(rule_rect.width)),
        sty(tokens::color::BORDER, Some(tokens::color::SURFACE), mode),
    )))
    .render(rule_rect, buf);

    enum Row {
        Group(&'static str),
        Item(usize),
    }
    let mut flat = Vec::new();
    let mut last_g = "";
    for (idx, e) in entries.iter().enumerate() {
        if e.group != last_g {
            flat.push(Row::Group(e.group));
            last_g = e.group;
        }
        flat.push(Row::Item(idx));
    }

    let vis = usize::from(list_rect.height);
    let sel_flat = flat
        .iter()
        .position(|r| matches!(r, Row::Item(i) if *i == state.palette_selected))
        .unwrap_or(0);
    let offset = if sel_flat >= vis {
        sel_flat + 1 - vis
    } else {
        0
    };

    let iw = usize::from(list_rect.width);
    for (dy, r) in flat.iter().skip(offset).take(vis).enumerate() {
        let row_rect = Rect {
            x: list_rect.x,
            y: list_rect.y + dy as u16,
            width: list_rect.width,
            height: 1,
        };
        match *r {
            Row::Group(g) => {
                Paragraph::new(Line::from(Span::styled(
                    format!(" {g}"),
                    sty(tokens::color::TEXT_DIM, Some(tokens::color::SURFACE), mode),
                )))
                .render(row_rect, buf);
            }
            Row::Item(idx) => {
                let e = &entries[idx];
                let selected = idx == state.palette_selected;
                let bg = if selected {
                    Some(tokens::color::SELECTION)
                } else {
                    Some(tokens::color::SURFACE)
                };
                if selected {
                    let s = match mode {
                        ColorMode::NoColor => Style::default().add_modifier(Modifier::REVERSED),
                        _ => Style::default().bg(tokens::color::SELECTION.to_ratatui(mode)),
                    };
                    fill_rect(buf, row_rect, s);
                }
                let mark = if selected {
                    format!(" {} ", tokens::glyph::SELECTED)
                } else {
                    "   ".to_string()
                };
                let state_span = match e.state {
                    Some(st) => Span::styled(format!("{} ", st.glyph()), sty(st.color(), bg, mode)),
                    None => Span::styled("  ", sty(tokens::color::TEXT, bg, mode)),
                };
                let right = format!(" {} ", e.right);
                let right_w = right.chars().count();
                let mut left_spans = vec![
                    Span::styled(mark, sty(tokens::color::ACCENT, bg, mode)),
                    state_span,
                ];
                let body_max = iw.saturating_sub(6 + right_w);
                if e.detail.is_empty() {
                    left_spans.push(Span::styled(
                        pad_right(&truncate_chars(&e.label, body_max), body_max),
                        sty(tokens::color::TEXT, bg, mode),
                    ));
                } else {
                    let lw = 16usize.min(body_max / 2);
                    let dw = body_max.saturating_sub(lw + 1);
                    left_spans.push(Span::styled(
                        pad_right(&e.label, lw),
                        sty(tokens::color::TEXT, bg, mode).add_modifier(Modifier::BOLD),
                    ));
                    left_spans.push(Span::raw(" "));
                    left_spans.push(Span::styled(
                        pad_right(&truncate_chars(&e.detail, dw), dw),
                        sty(tokens::color::TEXT_MUTED, bg, mode),
                    ));
                }
                left_spans.push(Span::styled(right, sty(tokens::color::TEXT_DIM, bg, mode)));
                if selected && mode == ColorMode::NoColor {
                    left_spans = left_spans
                        .into_iter()
                        .map(|sp| {
                            Span::styled(sp.content, sp.style.add_modifier(Modifier::REVERSED))
                        })
                        .collect();
                }
                Paragraph::new(Line::from(left_spans)).render(row_rect, buf);
            }
        }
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

    let any_reply = state
        .data
        .sessions
        .iter()
        .any(|s| s.can_reply || s.can_answer);
    for (k, desc) in raw_keys {
        if !any_reply && ((*k == "r" && desc.contains("reply")) || *desc == "send reply") {
            continue;
        }
        lines.push(Line::from(vec![
            Span::styled(
                format!("  {: <10}", *k),
                sty(tokens::color::ACCENT, Some(tokens::color::SURFACE), mode)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                *desc,
                sty(tokens::color::TEXT, Some(tokens::color::SURFACE), mode),
            ),
        ]));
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

pub fn render_permission(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let Some(s) = state.permission_session() else {
        return;
    };
    dim_backdrop(area, buf, mode);
    let modal = centered_modal(area, 82, 22);
    fill_rect(
        buf,
        modal,
        Style::default().bg(tokens::color::SURFACE.to_ratatui(mode)),
    );
    let block = modal_block(mode);
    let inner = block.inner(modal);
    block.render(modal, buf);
    if inner.height < 8 {
        return;
    }

    let term = s
        .terminal_label
        .as_deref()
        .or(s.terminal_program.as_deref())
        .unwrap_or("terminal");
    let head = format!(
        " {} · {}",
        s.folder,
        truncate_chars(&s.mission, usize::from(inner.width).saturating_sub(36))
    );
    let meta = format!("waiting {} · {} ", s.age_text(state.now), term);
    let gap = usize::from(inner.width).saturating_sub(head.chars().count() + meta.chars().count());

    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                head,
                sty(tokens::color::ACCENT, Some(tokens::color::SURFACE), mode)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                " ".repeat(gap),
                sty(tokens::color::TEXT_DIM, Some(tokens::color::SURFACE), mode),
            ),
            Span::styled(
                meta,
                sty(tokens::color::TEXT_DIM, Some(tokens::color::SURFACE), mode),
            ),
        ]),
        Line::from(Span::styled(
            tokens::glyph::RULE.repeat(usize::from(inner.width)),
            sty(tokens::color::BORDER, Some(tokens::color::SURFACE), mode),
        )),
        Line::from(vec![
            Span::styled(
                " ▲ permission prompt ",
                sty(tokens::color::NEEDS_YOU, Some(tokens::color::SURFACE), mode)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "· Claude wants to run a command",
                sty(tokens::color::TEXT_DIM, Some(tokens::color::SURFACE), mode),
            ),
        ]),
    ];

    let tool = s
        .permission
        .as_ref()
        .map(|p| p.tool.as_str())
        .unwrap_or("Tool");
    let cmd = s
        .permission
        .as_ref()
        .map(|p| p.input.as_str())
        .unwrap_or("");
    let rule = s
        .permission
        .as_ref()
        .and_then(|p| p.always_rule.as_deref())
        .unwrap_or("rule");
    let rule_file = s
        .permission
        .as_ref()
        .and_then(|p| p.rule_file.as_deref())
        .unwrap_or(wk_core::reply::RULE_FILE);

    lines.push(Line::default());
    lines.push(Line::from(vec![
        Span::styled(
            format!("  {tool}  "),
            sty(tokens::color::WORKING, Some(tokens::color::SURFACE), mode)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            truncate_chars(cmd, usize::from(inner.width).saturating_sub(12)),
            sty(tokens::color::TEXT, Some(tokens::color::SURFACE), mode),
        ),
    ]));
    lines.push(Line::from(Span::styled(
        format!(
            "  in {}",
            compact_home_path(&s.cwd, state.home_dir.as_deref())
        ),
        sty(tokens::color::TEXT_DIM, Some(tokens::color::SURFACE), mode),
    )));

    if let Some(reply) = &s.last_reply {
        lines.push(Line::default());
        lines.push(Line::from(Span::styled(
            "  from the last reply",
            sty(tokens::color::TEXT_DIM, Some(tokens::color::SURFACE), mode),
        )));
        lines.push(Line::from(Span::styled(
            format!(
                "  {}",
                truncate_chars(reply, usize::from(inner.width).saturating_sub(4))
            ),
            sty(tokens::color::TEXT, Some(tokens::color::SURFACE), mode),
        )));
    }

    lines.push(Line::default());
    if state.mode == InputMode::DenyReason {
        lines.push(Line::from(Span::styled(
            "  Deny and tell Claude why (optional):",
            sty(tokens::color::BLOCKED, Some(tokens::color::SURFACE), mode)
                .add_modifier(Modifier::BOLD),
        )));
        let draft_line = format!("  deny › {}▌", state.deny_draft);
        lines.push(Line::from(Span::styled(
            truncate_chars(&draft_line, usize::from(inner.width).saturating_sub(2)),
            sty(tokens::color::TEXT, Some(tokens::color::SURFACE), mode),
        )));
    } else {
        let choices = [
            ("y", "allow once".to_string()),
            (
                "a",
                format!("always allow {rule} in {} → {rule_file}", s.folder),
            ),
            ("n", "deny, and tell Claude why…".to_string()),
            ("j", format!("jump to {term} instead")),
        ];
        for (idx, (k, label)) in choices.iter().enumerate() {
            let sel = idx == state.permission_selected;
            let bg = if sel {
                tokens::color::SELECTION
            } else {
                tokens::color::SURFACE
            };
            lines.push(Line::from(vec![
                Span::styled(
                    format!("  {: <3}", *k),
                    sty(tokens::color::ACCENT, Some(bg), mode).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    truncate_chars(label, usize::from(inner.width).saturating_sub(7)),
                    sty(tokens::color::TEXT, Some(bg), mode),
                ),
            ]));
        }
    }

    Paragraph::new(lines).render(inner, buf);

    if area.height > 1 {
        let key_bar_area = Rect {
            x: area.x,
            y: area.y + area.height - 1,
            width: area.width,
            height: 1,
        };
        if state.mode == InputMode::DenyReason {
            render_key_bar(
                &[("↵", "preview & send", true), ("esc", "back", false)],
                key_bar_area,
                buf,
                mode,
            );
        } else {
            render_key_bar(
                &[
                    ("↑↓", "choose", false),
                    ("↵", "confirm", true),
                    ("y a n j", "answer directly", false),
                    ("esc", "close, decide later", false),
                ],
                key_bar_area,
                buf,
                mode,
            );
        }
    }
}

pub fn render_confirm_send(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let Some(pending) = &state.pending_send else {
        return;
    };
    dim_backdrop(area, buf, mode);
    let modal = centered_modal(area, 76, 13);
    fill_rect(
        buf,
        modal,
        Style::default().bg(tokens::color::SURFACE.to_ratatui(mode)),
    );
    let block = boxed_block(
        Line::from(Span::styled(
            " confirm send ",
            sty(tokens::color::ACCENT, Some(tokens::color::SURFACE), mode)
                .add_modifier(Modifier::BOLD),
        )),
        tokens::color::ACCENT,
        Some(tokens::color::SURFACE),
        mode,
    );
    let inner = block.inner(modal);
    block.render(modal, buf);

    let lines = match pending {
        PendingSend::Reply { text, target, .. } => vec![
            Line::from(Span::styled(
                format!(" Target: {target}"),
                sty(tokens::color::TEXT_DIM, Some(tokens::color::SURFACE), mode),
            )),
            Line::default(),
            Line::from(Span::styled(
                format!(
                    " \"{}\"",
                    truncate_chars(text, usize::from(inner.width).saturating_sub(4))
                ),
                sty(tokens::color::TEXT, Some(tokens::color::SURFACE), mode),
            )),
            Line::default(),
            Line::from(Span::styled(
                " Press ↵ or y to send to the terminal; esc to edit.",
                sty(
                    tokens::color::TEXT_MUTED,
                    Some(tokens::color::SURFACE),
                    mode,
                ),
            )),
        ],
        PendingSend::Answer {
            label,
            detail,
            target,
            ..
        } => vec![
            Line::from(Span::styled(
                format!(" {label} · Target: {target}"),
                sty(tokens::color::ACCENT, Some(tokens::color::SURFACE), mode)
                    .add_modifier(Modifier::BOLD),
            )),
            Line::default(),
            Line::from(Span::styled(
                format!(
                    " {}",
                    truncate_chars(detail, usize::from(inner.width).saturating_sub(3))
                ),
                sty(tokens::color::TEXT, Some(tokens::color::SURFACE), mode),
            )),
            Line::default(),
            Line::from(Span::styled(
                " Press ↵ or y to send; esc to go back.",
                sty(
                    tokens::color::TEXT_MUTED,
                    Some(tokens::color::SURFACE),
                    mode,
                ),
            )),
        ],
    };
    Paragraph::new(lines).render(inner, buf);

    if area.height > 1 {
        let key_bar_area = Rect {
            x: area.x,
            y: area.y + area.height - 1,
            width: area.width,
            height: 1,
        };
        render_key_bar(
            &[("↵ / y", "send", true), ("esc", "cancel", false)],
            key_bar_area,
            buf,
            mode,
        );
    }
}
