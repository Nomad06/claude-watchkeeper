//! Full-width Settings & Doctor screen (`07-settings.png`).

use super::{
    boxed_block, chip, fill_rect, pad_right, sty, truncate_chars, visible_keys, wrap_words,
};
use crate::model::{compact_home_path, format_hhmm};
use crate::state::{AppState, InputMode};
use crate::tokens::{self, ColorMode};
use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Widget},
};

/// The doctor box with the agent down.
const DOCTOR_IN_A_SHELL: &str = "watchkeeper doctor runs the checks in a shell";

pub fn render_full(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    if area.height < 14 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(10)])
        .split(area);

    render_header(state, chunks[0], buf, mode);

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(60), Constraint::Percentage(40)])
        .split(chunks[1]);

    render_settings_list(state, cols[0], buf, mode);
    render_right_panel(state, cols[1], buf, mode);
}

fn render_header(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let path = compact_home_path(&state.config_path, state.home_dir.as_deref());
    let right = "· changed from the default ";
    let left_len = 11 + path.chars().count();
    let gap = usize::from(area.width).saturating_sub(left_len + right.chars().count());
    Paragraph::new(Line::from(vec![
        Span::styled(
            " Settings  ",
            sty(tokens::color::TEXT, None, mode).add_modifier(Modifier::BOLD),
        ),
        Span::styled(path, sty(tokens::color::TEXT_DIM, None, mode)),
        Span::raw(" ".repeat(gap)),
        Span::styled("· ", sty(tokens::color::ACCENT, None, mode)),
        Span::styled(
            "changed from the default ",
            sty(tokens::color::TEXT_DIM, None, mode),
        ),
    ]))
    .render(area, buf);
}

fn render_settings_list(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let outer = Rect {
        x: area.x + 1,
        y: area.y,
        width: area.width.saturating_sub(2),
        height: area.height,
    };
    let block = boxed_block(
        Span::styled(
            format!(" {} settings ", state.settings.len()),
            sty(tokens::color::TEXT, None, mode),
        ),
        tokens::color::BORDER,
        None,
        mode,
    );
    let inner = block.inner(outer);
    block.render(outer, buf);

    if inner.height < 4 {
        return;
    }

    let rows_area = Rect {
        x: inner.x,
        y: inner.y,
        width: inner.width,
        height: inner.height.saturating_sub(1),
    };
    let hint_area = Rect {
        x: inner.x,
        y: inner.y + inner.height.saturating_sub(1),
        width: inner.width,
        height: 1,
    };

    #[derive(Clone, Copy)]
    enum RowKind {
        Group(&'static str),
        Item(usize),
    }

    let mut flat: Vec<RowKind> = Vec::new();
    let mut last_group = "";
    for (idx, s) in state.settings.iter().enumerate() {
        let g = match s.group.as_str() {
            "watch" => "watch",
            "signals" => "signals",
            _ => "logbook",
        };
        if g != last_group {
            flat.push(RowKind::Group(g));
            last_group = g;
        }
        flat.push(RowKind::Item(idx));
    }

    let vis = usize::from(rows_area.height);
    let sel_flat = flat
        .iter()
        .position(|r| matches!(r, RowKind::Item(i) if *i == state.settings_selected))
        .unwrap_or(0);
    let offset = if sel_flat >= vis {
        sel_flat + 1 - vis
    } else {
        0
    };

    let key_w = 22usize;
    let val_w = 18usize;
    let desc_w = usize::from(rows_area.width).saturating_sub(key_w + val_w + 5);

    for (dy, r) in flat.iter().skip(offset).take(vis).enumerate() {
        let y = rows_area.y + dy as u16;
        let row_rect = Rect {
            x: rows_area.x,
            y,
            width: rows_area.width,
            height: 1,
        };
        match *r {
            RowKind::Group(g) => {
                Paragraph::new(Line::from(Span::styled(
                    format!(" {g}"),
                    sty(tokens::color::TEXT_DIM, None, mode).add_modifier(Modifier::ITALIC),
                )))
                .render(row_rect, buf);
            }
            RowKind::Item(idx) => {
                let st = &state.settings[idx];
                let selected = idx == state.settings_selected;
                let editing = selected && state.mode == InputMode::ValueEdit;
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
                    Span::styled(
                        format!("{} ", tokens::glyph::SELECTED),
                        sty(tokens::color::ACCENT, bg, mode),
                    )
                } else if st.changed {
                    Span::styled("· ", sty(tokens::color::ACCENT, bg, mode))
                } else {
                    Span::raw("  ")
                };

                let val_cell = if editing {
                    let draft = format!("{}▌", state.edit_draft);
                    let d_style = match mode {
                        ColorMode::NoColor => {
                            Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
                        }
                        _ => Style::default()
                            .fg(tokens::color::BACKGROUND.to_ratatui(mode))
                            .bg(tokens::color::ACCENT.to_ratatui(mode))
                            .add_modifier(Modifier::BOLD),
                    };
                    Span::styled(pad_right(&draft, val_w), d_style)
                } else {
                    let display = if st.value.is_empty() {
                        "—".to_string()
                    } else {
                        st.value.clone()
                    };
                    Span::styled(
                        pad_right(&display, val_w),
                        sty(
                            if st.changed {
                                tokens::color::ACCENT
                            } else {
                                tokens::color::TEXT
                            },
                            bg,
                            mode,
                        ),
                    )
                };

                let mut spans = vec![
                    marker,
                    Span::styled(
                        pad_right(&st.key, key_w),
                        sty(tokens::color::TEXT, bg, mode),
                    ),
                    Span::raw(" "),
                    val_cell,
                    Span::raw(" "),
                    Span::styled(
                        pad_right(&st.description, desc_w),
                        sty(tokens::color::TEXT_DIM, bg, mode),
                    ),
                ];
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

    let hint_line = if let Some(err) = &state.edit_error {
        Line::from(Span::styled(
            format!(" ! {err}"),
            sty(tokens::color::BLOCKED, None, mode),
        ))
    } else if state.mode == InputMode::ValueEdit {
        if let Some(st) = state.selected_setting() {
            let def = if st.default.is_empty() {
                "empty"
            } else {
                &st.default
            };
            Line::from(Span::styled(
                format!(" editing {} · default {def} · ↵ save · esc cancel", st.key),
                sty(tokens::color::ACCENT, None, mode),
            ))
        } else {
            Line::default()
        }
    } else if let Some(st) = state.selected_setting() {
        let def = if st.default.is_empty() {
            "empty"
        } else {
            &st.default
        };
        Line::from(Span::styled(
            format!(" {} · default {def} · ↵ edit · d default", st.key),
            sty(tokens::color::TEXT_DIM, None, mode),
        ))
    } else {
        Line::default()
    };
    Paragraph::new(hint_line).render(hint_area, buf);
}

fn render_right_panel(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let outer = Rect {
        x: area.x,
        y: area.y,
        width: area.width.saturating_sub(1),
        height: area.height,
    };
    let boxes = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(10),
            Constraint::Length(7),
            Constraint::Length(3),
        ])
        .split(outer);

    let checked_str = state
        .doctor_checked_at
        .map(|at| format!("checked {}", format_hhmm(at, state.tz_offset_secs)))
        .unwrap_or_else(|| "not checked".into());
    let doc_block = boxed_block(
        Span::styled(" doctor ", sty(tokens::color::TEXT, None, mode)),
        tokens::color::BORDER,
        None,
        mode,
    );
    let doc_inner = doc_block.inner(boxes[0]);
    doc_block.render(boxes[0], buf);

    let hint = if state.key_works("r") {
        format!(" {checked_str} · r again ")
    } else if state.doctor_checked_at.is_some() {
        format!(" {checked_str} ")
    } else {
        String::new()
    };
    let hw = hint.chars().count() as u16;
    if boxes[0].width > hw + 14 {
        let hint_rect = Rect {
            x: boxes[0].x + boxes[0].width.saturating_sub(hw + 1),
            y: boxes[0].y,
            width: hw,
            height: 1,
        };
        Paragraph::new(Line::from(Span::styled(
            hint,
            sty(tokens::color::TEXT_DIM, None, mode),
        )))
        .render(hint_rect, buf);
    }

    let mut doc_lines = Vec::new();
    if !state.connected {
        // Information, not a control: the checks need the agent here.
        doc_lines.push(Line::from(vec![
            Span::styled(" ! ", sty(tokens::color::NEEDS_YOU, None, mode)),
            Span::styled(
                wk_core::copy::DOCTOR_AGENT_DOWN_TITLE,
                sty(tokens::color::TEXT, None, mode),
            ),
        ]));
        let width = usize::from(doc_inner.width).saturating_sub(4);
        for l in wrap_words(DOCTOR_IN_A_SHELL, width) {
            doc_lines.push(Line::from(Span::styled(
                format!("   {l}"),
                sty(tokens::color::TEXT_DIM, None, mode),
            )));
        }
    }
    if state.doctor_checks.is_empty() {
        if state.key_works("r") {
            doc_lines.push(Line::from(Span::styled(
                " Press r to run doctor checks",
                sty(tokens::color::TEXT_DIM, None, mode),
            )));
        }
    } else {
        let max_d = usize::from(doc_inner.width).saturating_sub(4);
        for c in state
            .doctor_checks
            .iter()
            .take(usize::from(doc_inner.height))
        {
            let (glyph, col) = if c.ok {
                (tokens::glyph::SENT, tokens::color::DONE)
            } else if c.level == "error" {
                ("!", tokens::color::BLOCKED)
            } else {
                ("!", tokens::color::NEEDS_YOU)
            };
            doc_lines.push(Line::from(vec![
                Span::styled(format!(" {glyph} "), sty(col, None, mode)),
                Span::styled(
                    truncate_chars(&c.title, max_d / 2 + 8),
                    sty(tokens::color::TEXT, None, mode),
                ),
                Span::styled(" ", Style::default()),
                Span::styled(
                    truncate_chars(&c.detail, max_d / 2),
                    sty(tokens::color::TEXT_DIM, None, mode),
                ),
            ]));
        }
    }
    Paragraph::new(doc_lines).render(doc_inner, buf);

    let data_title = if state.is_mac {
        " data on this Mac "
    } else {
        " data on this computer "
    };
    let data_block = boxed_block(
        Span::styled(data_title, sty(tokens::color::TEXT, None, mode)),
        tokens::color::BORDER,
        None,
        mode,
    );
    let data_inner = data_block.inner(boxes[1]);
    data_block.render(boxes[1], buf);

    let sess_files = state
        .data_stats
        .folders
        .iter()
        .find(|f| f.name == "sessions")
        .map(|f| f.files)
        .unwrap_or(0);
    let log_days = state.data_stats.days_logged;

    let data_lines = vec![
        Line::from(vec![
            Span::styled(" sessions  ", sty(tokens::color::TEXT_DIM, None, mode)),
            Span::styled(
                format!("{sess_files} files   "),
                sty(tokens::color::TEXT, None, mode),
            ),
            Span::styled(
                "deleted after 7 days",
                sty(tokens::color::TEXT_DIM, None, mode),
            ),
        ]),
        Line::from(vec![
            Span::styled(" logbook   ", sty(tokens::color::TEXT_DIM, None, mode)),
            Span::styled(
                format!("{log_days} days    "),
                sty(tokens::color::TEXT, None, mode),
            ),
            Span::styled(
                format!("kept {} days", state.logbook_days),
                sty(tokens::color::TEXT_DIM, None, mode),
            ),
        ]),
        Line::from(vec![
            Span::styled(" network   ", sty(tokens::color::TEXT_DIM, None, mode)),
            Span::styled(
                "only Slack and the AI summary",
                sty(tokens::color::TEXT_DIM, None, mode),
            ),
        ]),
    ];
    Paragraph::new(data_lines).render(data_inner, buf);

    let mut chips = vec![Span::raw(" ")];
    for (k, label, accent) in visible_keys(
        state,
        &[
            ("o", "open the config file", false),
            ("r", "run checks again", false),
        ],
    ) {
        chips.extend(chip(k, label, mode, accent));
    }
    Paragraph::new(Line::from(chips)).render(boxes[2], buf);
}
