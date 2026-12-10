//! Full-width Settings & Doctor screen (`07-settings.png`).

use super::{
    boxed_block, chip, fill_rect, fit_line, fit_rows, pad_right, stack, sty, titled_box,
    truncate_chars, visible_keys, wrap_words,
};
use crate::model::{compact_home_path, format_hhmm};
use crate::state::{AppState, InputMode};
use crate::tokens::{self, ColorMode};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Widget},
};

/// The doctor box with the agent down.
const DOCTOR_IN_A_SHELL: &str = "watchkeeper doctor runs the checks in a shell";

pub fn render_full(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    if area.height < 6 || area.width < 40 {
        return;
    }
    // The header and two boxes 2 in from the edges, 2 apart, 1.55 : 1
    // (`tui/07`).
    render_header(
        state,
        Rect {
            x: area.x + 2,
            width: area.width - 4,
            height: 1,
            ..area
        },
        buf,
        mode,
    );
    let body = Rect {
        x: area.x + 2,
        y: area.y + 1,
        width: area.width - 4,
        height: area.height - 1,
    };
    let left_w = body.width.saturating_sub(2) * 155 / 255;
    render_settings_list(
        state,
        Rect {
            width: left_w,
            ..body
        },
        buf,
        mode,
    );
    render_right_panel(
        state,
        Rect {
            x: body.x + left_w + 2,
            width: body.width - left_w - 2,
            ..body
        },
        buf,
        mode,
    );
}

/// `Settings   ~/…/config` and, on the right, what `•` means.
fn render_header(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let path = compact_home_path(&state.config_path, state.home_dir.as_deref());
    let right = " changed from the default";
    let mut spans = vec![
        Span::styled(
            "Settings",
            sty(tokens::color::TEXT, None, mode).add_modifier(Modifier::BOLD),
        ),
        // `gap: 0 3ch` in the template.
        Span::raw("   "),
        Span::styled(path, sty(tokens::color::TEXT_DIM, None, mode)),
    ];
    let used: usize = spans.iter().map(|s| s.content.chars().count()).sum();
    let note = 1 + right.chars().count();
    if used + 1 + note <= usize::from(area.width) {
        spans.push(Span::raw(" ".repeat(usize::from(area.width) - used - note)));
        spans.push(Span::styled(
            CHANGED,
            sty(tokens::color::ACCENT, None, mode),
        ));
        spans.push(Span::styled(
            right,
            sty(tokens::color::TEXT_DIM, None, mode),
        ));
    }
    Paragraph::new(Line::from(spans)).render(area, buf);
}

/// The marker of a setting that differs from its default.
const CHANGED: &str = "•";

/// The settings box: groups and rows on the 2/18/15/1fr grid, a blank row
/// before each group after the first when they all fit, then a dashed rule
/// and the hint at the bottom.
fn render_settings_list(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let block = boxed_block(
        Span::styled(
            format!(" {} settings ", state.settings.len()),
            sty(tokens::color::TEXT, None, mode).add_modifier(Modifier::BOLD),
        ),
        tokens::color::BORDER,
        None,
        mode,
    );
    let inner = block.inner(area);
    block.render(area, buf);
    if inner.height < 3 || inner.width < 8 {
        return;
    }
    let content_x = inner.x + 1;
    let content_w = inner.width - 2;
    let rows_h = usize::from(inner.height - 2);

    #[derive(Clone, Copy)]
    enum Row {
        Blank,
        Group(&'static str),
        Item(usize),
    }
    let rows_for = |gaps: bool| {
        let mut flat: Vec<Row> = Vec::new();
        let mut last = "";
        for (idx, s) in state.settings.iter().enumerate() {
            let g = match s.group.as_str() {
                "watch" => "watch",
                "signals" => "signals",
                _ => "logbook",
            };
            if g != last {
                if gaps && !flat.is_empty() {
                    flat.push(Row::Blank);
                }
                flat.push(Row::Group(g));
                last = g;
            }
            flat.push(Row::Item(idx));
        }
        flat
    };
    let mut flat = rows_for(true);
    if flat.len() > rows_h {
        flat = rows_for(false);
    }
    let sel = flat
        .iter()
        .position(|r| matches!(r, Row::Item(i) if *i == state.settings_selected))
        .unwrap_or(0);
    let offset = (sel + 1).saturating_sub(rows_h);

    let s = |c, bg| sty(c, bg, mode);
    for (dy, r) in flat.iter().skip(offset).take(rows_h).enumerate() {
        let y = inner.y + dy as u16;
        let line = match *r {
            Row::Blank => continue,
            Row::Group(g) => Line::from(Span::styled(g, s(tokens::color::TEXT_DIM, None))),
            Row::Item(idx) => {
                let st = &state.settings[idx];
                let selected = idx == state.settings_selected;
                let editing = selected && state.mode == InputMode::ValueEdit;
                let bg = selected.then_some(tokens::color::SELECTION);
                if selected {
                    let fill = match mode {
                        ColorMode::NoColor => Style::default().add_modifier(Modifier::REVERSED),
                        _ => Style::default().bg(tokens::color::SELECTION.to_ratatui(mode)),
                    };
                    fill_rect(
                        buf,
                        Rect {
                            x: inner.x,
                            y,
                            width: inner.width,
                            height: 1,
                        },
                        fill,
                    );
                }
                let marker = if selected {
                    Span::styled(
                        pad_right(tokens::glyph::SELECTED, 3),
                        s(tokens::color::ACCENT, bg),
                    )
                } else if st.changed {
                    Span::styled(pad_right(CHANGED, 3), s(tokens::color::ACCENT, bg))
                } else {
                    Span::raw("   ")
                };
                let mut key = s(tokens::color::TEXT, bg);
                if selected {
                    key = key.add_modifier(Modifier::BOLD);
                }
                let mut spans = vec![
                    marker,
                    Span::styled(pad_right(&truncate_chars(&st.key, 18), 19), key),
                ];
                if editing {
                    // The template's outlined field: the draft's end and
                    // the cursor between two accent bars.
                    let room = 12usize;
                    let n = state.edit_draft.chars().count();
                    let shown: String = state
                        .edit_draft
                        .chars()
                        .skip(n.saturating_sub(room))
                        .collect();
                    spans.push(Span::styled(
                        tokens::glyph::BOX_V,
                        s(tokens::color::ACCENT, bg),
                    ));
                    spans.push(Span::styled(shown.clone(), s(tokens::color::TEXT, bg)));
                    spans.push(Span::styled(CURSOR, s(tokens::color::ACCENT, bg)));
                    spans.push(Span::styled(
                        tokens::glyph::BOX_V,
                        s(tokens::color::ACCENT, bg),
                    ));
                    let used = shown.chars().count() + 3;
                    spans.push(Span::raw(" ".repeat(16usize.saturating_sub(used))));
                } else {
                    let display = if st.value.is_empty() {
                        "—".to_string()
                    } else {
                        truncate_chars(&st.value, 15)
                    };
                    spans.push(Span::styled(
                        pad_right(&display, 16),
                        s(tokens::color::TEXT, bg),
                    ));
                }
                // Too narrow for a useful description (compact): none.
                if usize::from(content_w) >= 3 + 19 + 16 + 12 {
                    spans.push(Span::styled(
                        st.description.clone(),
                        s(tokens::color::TEXT_DIM, bg),
                    ));
                }
                let mut line = Line::from(spans);
                if selected && mode == ColorMode::NoColor {
                    line = Line::from(
                        line.spans
                            .into_iter()
                            .map(|sp| {
                                Span::styled(sp.content, sp.style.add_modifier(Modifier::REVERSED))
                            })
                            .collect::<Vec<_>>(),
                    );
                }
                line
            }
        };
        let line = fit_line(line, usize::from(content_w));
        buf.set_line(content_x, y, &line, content_w);
    }

    // The dashed rule over the hint, both at the bottom of the box.
    let rule_y = inner.y + inner.height - 2;
    Paragraph::new(Line::from(Span::styled(
        tokens::glyph::DASHED_RULE.repeat(usize::from(inner.width)),
        sty(tokens::color::BORDER, None, mode),
    )))
    .render(
        Rect {
            y: rule_y,
            height: 1,
            ..inner
        },
        buf,
    );
    let dim = |t: String| Span::styled(t, sty(tokens::color::TEXT_DIM, None, mode));
    let key = |t: &'static str| Span::styled(t, sty(tokens::color::TEXT_MUTED, None, mode));
    let hint = if let Some(err) = &state.edit_error {
        Line::from(Span::styled(
            format!("! {err}"),
            sty(tokens::color::BLOCKED, None, mode),
        ))
    } else if let Some(st) = state.selected_setting() {
        let def = if st.default.is_empty() {
            "empty"
        } else {
            &st.default
        };
        if state.mode == InputMode::ValueEdit {
            // No `d back to default` here: the field takes `d`.
            Line::from(vec![
                dim(format!("editing {} · default {def} · ", st.key)),
                key("↵"),
                dim(" save · ".into()),
                key("esc"),
                dim(" cancel".into()),
            ])
        } else {
            Line::from(vec![
                dim(format!("{} · default {def} · ", st.key)),
                key("↵"),
                dim(" edit · ".into()),
                key("d"),
                dim(" back to default".into()),
            ])
        }
    } else {
        Line::default()
    };
    let hint = fit_line(hint, usize::from(content_w));
    buf.set_line(content_x, rule_y + 1, &hint, content_w);
}

/// The edit field's cursor (`tui/07`: a 1ch block in the accent).
const CURSOR: &str = "█";

/// The doctor box and the data box, each as tall as its rows, a blank row
/// apart, then the chips a blank row under them.
fn render_right_panel(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let cw = usize::from(area.width.saturating_sub(4));
    let s = |c| sty(c, None, mode);
    // One group of rows per check, so a long list gives way whole checks.
    let mut groups: Vec<(bool, Vec<Line<'static>>)> = Vec::new();
    let title_w = cw.saturating_sub(3);
    if !state.connected {
        // Information, not a control: the checks need the agent here.
        let mut g = vec![Line::from(vec![
            Span::styled(
                "!  ",
                s(tokens::color::NEEDS_YOU).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                wk_core::copy::DOCTOR_AGENT_DOWN_TITLE,
                s(tokens::color::TEXT),
            ),
        ])];
        for l in wrap_words(DOCTOR_IN_A_SHELL, title_w) {
            g.push(Line::from(Span::styled(
                format!("   {l}"),
                s(tokens::color::TEXT_DIM),
            )));
        }
        groups.push((true, g));
    }
    if state.doctor_checks.is_empty() {
        if state.key_works("r") {
            groups.push((
                false,
                vec![Line::from(Span::styled(
                    "Press r to run doctor checks",
                    s(tokens::color::TEXT_DIM),
                ))],
            ));
        }
    } else {
        for c in &state.doctor_checks {
            if c.ok {
                // `✓ title detail`, the detail dim on the same row while
                // it fits whole.
                let mut spans = vec![
                    Span::styled(pad_right(tokens::glyph::SENT, 3), s(tokens::color::DONE)),
                    Span::styled(c.title.clone(), s(tokens::color::TEXT)),
                ];
                let n = c.title.chars().count() + 1 + c.detail.chars().count();
                if n <= title_w || c.title.chars().count() >= title_w {
                    spans.push(Span::styled(
                        format!(" {}", c.detail),
                        s(tokens::color::TEXT_DIM),
                    ));
                }
                groups.push((false, vec![Line::from(spans)]));
                continue;
            }
            // `! title` in the level's colour, the detail wrapped below.
            let col = if c.level == "error" {
                tokens::color::BLOCKED
            } else {
                tokens::color::NEEDS_YOU
            };
            let mut g = vec![Line::from(vec![
                Span::styled("!  ", s(col).add_modifier(Modifier::BOLD)),
                Span::styled(c.title.clone(), s(col)),
            ])];
            if !c.detail.is_empty() {
                for l in wrap_words(&c.detail, title_w) {
                    g.push(Line::from(Span::styled(
                        format!("   {l}"),
                        s(tokens::color::TEXT_DIM),
                    )));
                }
            }
            groups.push((true, g));
        }
    }
    if groups.is_empty() {
        groups.push((false, vec![Line::default()]));
    }

    let sess_files = state
        .data_stats
        .folders
        .iter()
        .find(|f| f.name == "sessions")
        .map(|f| f.files)
        .unwrap_or(0);
    let plural = |n: u64, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let label = |t: &str| Span::styled(pad_right(t, 11), s(tokens::color::TEXT_DIM));
    // A note needs room for more than a letter, or it goes.
    let note_room = cw.saturating_sub(11 + 13) >= 8;
    let note = |t: String| {
        Span::styled(
            if note_room { t } else { String::new() },
            s(tokens::color::TEXT_MUTED),
        )
    };
    let data_lines = vec![
        Line::from(vec![
            label("sessions"),
            Span::styled(
                pad_right(&plural(sess_files, "file", "files"), 13),
                s(tokens::color::TEXT),
            ),
            note(format!(
                "deleted after {}",
                plural(wk_core::sessions::SESSION_FILE_DAYS, "day", "days")
            )),
        ]),
        Line::from(vec![
            label("logbook"),
            Span::styled(
                pad_right(&plural(state.data_stats.days_logged, "day", "days"), 13),
                s(tokens::color::TEXT),
            ),
            note(format!(
                "kept {}",
                plural(state.logbook_days, "day", "days")
            )),
        ]),
        Line::from(vec![
            label("network"),
            Span::styled(
                "only Slack and the AI summary",
                s(tokens::color::TEXT_MUTED),
            ),
        ]),
    ];

    // The doctor's rows shrink first ("··· N more") so the data box and
    // the chips keep their place.
    let data_h = data_lines.len() as u16 + 2;
    let room = usize::from(area.height.saturating_sub(data_h + 1 + 2 + 2)).max(1);
    let total: usize = groups.iter().map(|g| g.1.len()).sum();
    let doc_lines: Vec<Line<'static>> = if total <= room {
        groups.into_iter().flat_map(|g| g.1).collect()
    } else {
        // Problems first, then whole checks while they fit under a
        // "··· N more" row.
        let mut groups: Vec<Vec<Line<'static>>> = groups
            .iter()
            .filter(|g| g.0)
            .chain(groups.iter().filter(|g| !g.0))
            .map(|g| g.1.clone())
            .collect();
        let mut out = Vec::new();
        let mut shown = 0;
        for g in &groups {
            if out.len() + g.len() + 1 > room {
                break;
            }
            out.extend(g.iter().cloned());
            shown += 1;
        }
        if shown == 0 {
            fit_rows(std::mem::take(&mut groups).concat(), room, mode)
        } else {
            out.push(Line::from(Span::styled(
                format!("··· {} more", groups.len() - shown),
                s(tokens::color::TEXT_FAINT),
            )));
            out
        }
    };
    let doc_rows = doc_lines.len();
    let rects = stack(
        Rect {
            height: area.height.saturating_sub(2),
            ..area
        },
        &[doc_rows as u16 + 2, data_h],
    );
    let mut bottom = area.y;
    if let Some(r) = rects.first() {
        titled_box("doctor".into(), doc_lines, None, *r, buf, mode);
        // `checked 14:31 · r again` on the top border, 2 in from the corner.
        let checked = state
            .doctor_checked_at
            .map(|at| format!("checked {}", format_hhmm(at, state.tz_offset_secs)));
        let hint = match (checked, state.key_works("r")) {
            (Some(c), true) => format!(" {c} · r again "),
            (None, true) => " not checked · r again ".to_string(),
            (Some(c), false) => format!(" {c} "),
            (None, false) => String::new(),
        };
        let hw = hint.chars().count() as u16;
        if !hint.is_empty() && r.width > hw + 14 {
            Paragraph::new(Line::from(Span::styled(hint, s(tokens::color::TEXT_DIM)))).render(
                Rect {
                    x: r.x + r.width - hw - 2,
                    y: r.y,
                    width: hw,
                    height: 1,
                },
                buf,
            );
        }
        bottom = r.y + r.height;
    }
    if let Some(r) = rects.get(1) {
        let title = if state.is_mac {
            "data on this Mac"
        } else {
            "data on this computer"
        };
        titled_box(title.into(), data_lines, None, *r, buf, mode);
        bottom = r.y + r.height;
    }
    if bottom + 1 < area.y + area.height {
        let mut chips = Vec::new();
        let mut used = 0usize;
        for (k, label, accent) in visible_keys(
            state,
            &[
                ("o", "open the config file", false),
                ("r", "run checks again", false),
            ],
        ) {
            let c = chip(k, label, mode, accent);
            let n: usize = c.iter().map(|s| s.content.chars().count()).sum();
            if used + n.saturating_sub(2) > usize::from(area.width) {
                break;
            }
            used += n;
            chips.extend(c);
        }
        Paragraph::new(Line::from(chips)).render(
            Rect {
                y: bottom + 1,
                height: 1,
                ..area
            },
            buf,
        );
    }
}
