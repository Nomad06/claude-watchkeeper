//! Compact (`80..120`, matching `08-small-terminals.png`) and narrow (`< 80`) renderers.

use super::{bg_style, channels_summary, fill_rect, pad_right, sty, truncate_chars};
use crate::model::{format_day_title, format_hhmm, StateKind};
use crate::state::{AppState, Tab};
use crate::tokens::{self, ColorMode};
use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Widget},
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
                // tui/02's keys in words that fit 80 columns; `↑↓` still
                // scrolls, as the transcript's hint says.
                super::render_key_bar_with_toast(
                    &super::visible_keys(
                        state,
                        &[
                            ("esc", "back", false),
                            ("^j", "jump", false),
                            ("a", "copy attach", false),
                            ("y", "copy resume", false),
                            ("m", "mute", false),
                            ("l", "logbook", false),
                        ],
                    ),
                    state.toast.as_ref(),
                    chunks[3],
                    buf,
                    mode,
                );
            } else {
                render_compact_watch(state, chunks[2], buf, mode);
                // `tui/08`'s chip row; `r reply` waits for M9.
                render_chip_row(
                    &super::visible_keys(
                        state,
                        &[
                            ("↵", "jump", true),
                            ("o", "open", false),
                            ("n", "next", false),
                            (":", "cmds", false),
                            ("q", "quit", false),
                        ],
                    ),
                    state.toast.as_ref(),
                    chunks[3],
                    buf,
                    mode,
                );
            }
        }
        Tab::Logbook => {
            render_compact_logbook(state, chunks[2], buf, mode);
            // tui/05's keys that fit 80 columns.
            super::render_key_bar_with_toast(
                &super::visible_keys(
                    state,
                    &[
                        ("←→", "day", false),
                        ("↑↓", "entry", false),
                        ("↵", "resume", false),
                        ("y", "copy resume", false),
                        ("o", "open file", false),
                        ("q", "quit", false),
                    ],
                ),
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
                &super::visible_keys(
                    state,
                    &[
                        ("↑↓", "row", false),
                        ("↵", "edit", true),
                        ("d", "default", false),
                        ("r", "recheck", false),
                        ("q", "quit", false),
                    ],
                ),
                state.toast.as_ref(),
                chunks[3],
                buf,
                mode,
            );
        }
    }
}

/// `watchkeeper  ▲2 ■1 ✓2 ○1 ●2 ~4             Mac+Slack  14:32`, as `tui/08`
/// draws it: plain background, the signals 13 columns after the counts.
fn render_compact_header(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let c = state.data.counts();
    let ch = channels_summary(&state.data.signals.channels).replace(" + ", "+");
    let count =
        |glyph: &str, n: usize, color| Span::styled(format!("{glyph}{n}"), sty(color, None, mode));
    let line = Line::from(vec![
        Span::styled(
            "watchkeeper",
            sty(tokens::color::ACCENT, None, mode).add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        count(
            tokens::state::NEEDS_YOU_GLYPH,
            c.needs_you,
            tokens::color::NEEDS_YOU,
        ),
        Span::raw(" "),
        count(
            tokens::state::BLOCKED_GLYPH,
            c.blocked,
            tokens::color::BLOCKED,
        ),
        Span::raw(" "),
        count(tokens::state::DONE_GLYPH, c.done, tokens::color::DONE),
        Span::raw(" "),
        count(tokens::state::IDLE_GLYPH, c.idle, tokens::color::IDLE),
        Span::raw(" "),
        count(
            tokens::state::WORKING_GLYPH,
            c.working,
            tokens::color::WORKING,
        ),
        Span::raw(" "),
        count(tokens::state::STALE_GLYPH, c.stale, tokens::color::STALE),
        Span::raw(" ".repeat(13)),
        Span::styled(
            format!("{ch}  {}", format_hhmm(state.now, state.tz_offset_secs)),
            sty(tokens::color::TEXT_DIM, None, mode),
        ),
    ]);
    Paragraph::new(line).render(area, buf);
}

/// `o  open   q  quit`: inverse chips on the plain background (`tui/08`).
/// `tui/08`'s chips: plain background, the primary key in the accent; a
/// toast, when there is one, at the right.
fn render_chip_row(
    items: &[(&str, &str, bool)],
    toast: Option<&(String, bool)>,
    area: Rect,
    buf: &mut Buffer,
    mode: ColorMode,
) {
    let mut spans = Vec::new();
    for (k, label, accent) in items {
        spans.push(Span::styled(
            format!(" {k} "),
            super::inverse_chip_style(tokens::color::TEXT, mode, *accent),
        ));
        spans.push(Span::styled(
            format!(" {label}  "),
            sty(tokens::color::TEXT, None, mode),
        ));
    }
    super::push_toast(&mut spans, toast, area.width, None, mode);
    Paragraph::new(Line::from(spans)).render(area, buf);
}

fn selection_fill(buf: &mut Buffer, r: Rect, mode: ColorMode) {
    let row_bg = match mode {
        ColorMode::NoColor => Style::default().add_modifier(Modifier::REVERSED),
        _ => Style::default().bg(tokens::color::SELECTION.to_ratatui(mode)),
    };
    fill_rect(buf, r, row_bg);
}

/// One line per session, the next step under the ones that wait (`tui/08`):
/// `▶▲ 12m   docs           update API reference`.
fn render_compact_watch(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let rows = state.visible_watch_rows();
    let inner = area;
    if rows.is_empty() {
        Paragraph::new(Line::from(Span::styled(
            "No Claude Code sessions running",
            sty(tokens::color::TEXT_MUTED, None, mode),
        )))
        .render(inner, buf);
        return;
    }

    let w = usize::from(inner.width);
    let ages: Vec<String> = rows
        .iter()
        .map(|s| {
            let a = s.age_text(state.now);
            if s.stale {
                format!("{}{a}", tokens::state::STALE_GLYPH)
            } else {
                a
            }
        })
        .collect();
    // 6 columns as drawn; wider when an age needs it, so one space stays.
    let age_w = ages
        .iter()
        .map(|a| a.chars().count() + 1)
        .max()
        .unwrap_or(0)
        .max(6);
    let indent = 3 + age_w;
    // The mission column stays at the template's column 24: a wider age
    // column takes its room from the folder column (15 as drawn).
    let folder_w = 24usize.saturating_sub(indent).max(8);

    // Lines: (session index, is the next-step line).
    let mut lines: Vec<(usize, bool)> = Vec::new();
    for (idx, s) in rows.iter().enumerate() {
        lines.push((idx, false));
        if matches!(s.state, StateKind::NeedsYou | StateKind::Blocked) && s.next.is_some() {
            lines.push((idx, true));
        }
    }
    let sel = state.selected_session();
    let preview_h = if sel.is_some() { 4u16 } else { 0 };
    let list_h = usize::from(inner.height.saturating_sub(preview_h)).max(1);
    let sel_line = lines
        .iter()
        .position(|(i, _)| *i == state.selected_watch)
        .unwrap_or(0);
    let offset = (sel_line + 2).saturating_sub(list_h);

    let mut y = inner.y;
    for &(idx, is_next) in lines.iter().skip(offset).take(list_h) {
        let s = &rows[idx];
        let selected = idx == state.selected_watch;
        let r = Rect {
            y,
            height: 1,
            ..inner
        };
        let bg = selected.then_some(tokens::color::SELECTION);
        if selected {
            selection_fill(buf, r, mode);
        }
        let mut spans = if is_next {
            vec![
                Span::styled(" ".repeat(indent), sty(tokens::color::TEXT, bg, mode)),
                Span::styled(
                    truncate_chars(
                        &format!(
                            "{} {}",
                            tokens::glyph::ARROW,
                            s.next.as_deref().unwrap_or("")
                        ),
                        w.saturating_sub(indent),
                    ),
                    sty(tokens::color::TEXT_MUTED, bg, mode),
                ),
            ]
        } else {
            let marker = if selected {
                tokens::glyph::SELECTED
            } else {
                " "
            };
            let age_col = if s.stale {
                tokens::color::STALE
            } else if s.state == StateKind::Working {
                tokens::color::TEXT_DIM
            } else {
                tokens::color::TEXT
            };
            let mut folder_style = sty(tokens::color::TEXT, bg, mode);
            if selected {
                folder_style = folder_style.add_modifier(Modifier::BOLD);
            }
            let mut v = vec![
                Span::styled(marker, sty(tokens::color::ACCENT, bg, mode)),
                Span::styled(s.state.glyph(), sty(s.state.color(), bg, mode)),
                Span::styled(" ", sty(tokens::color::TEXT, bg, mode)),
                Span::styled(pad_right(&ages[idx], age_w), sty(age_col, bg, mode)),
                Span::styled(
                    pad_right(&truncate_chars(&s.folder, folder_w - 1), folder_w),
                    folder_style,
                ),
            ];
            let mut room = w.saturating_sub(indent + folder_w);
            if s.reason == "permission" {
                let pref = truncate_chars("permission? ", room);
                room = room.saturating_sub(pref.chars().count());
                v.push(Span::styled(pref, sty(tokens::color::NEEDS_YOU, bg, mode)));
            }
            v.push(Span::styled(
                truncate_chars(&s.mission, room),
                sty(tokens::color::TEXT, bg, mode),
            ));
            v
        };
        if selected && mode == ColorMode::NoColor {
            spans = spans
                .into_iter()
                .map(|sp| Span::styled(sp.content, sp.style.add_modifier(Modifier::REVERSED)))
                .collect();
        }
        Paragraph::new(Line::from(spans)).render(r, buf);
        y += 1;
    }

    let Some(sel) = sel else {
        return;
    };
    // A blank row, then `─ docs ───`, the question, and the pings.
    let top = y + 1;
    if top + 3 > inner.y + inner.height {
        return;
    }
    let head = format!("{} ", tokens::glyph::RULE);
    let dash = tokens::glyph::RULE
        .repeat(w.saturating_sub(head.chars().count() + sel.folder.chars().count() + 1));
    let excerpt = sel
        .question
        .as_deref()
        .or(sel.last_reply.as_deref().and_then(|r| r.lines().last()))
        .unwrap_or("—");
    let mut pings = vec![Span::styled(
        "pings",
        sty(tokens::color::TEXT_DIM, None, mode),
    )];
    if sel.muted {
        pings.push(Span::styled(
            " muted",
            sty(tokens::color::TEXT_DIM, None, mode),
        ));
    } else if sel.ping_steps.is_empty() {
        pings.push(Span::styled(
            " —",
            sty(tokens::color::TEXT_FAINT, None, mode),
        ));
    } else {
        let sent: Vec<String> = sel
            .ping_steps
            .iter()
            .filter(|st| st.sent_at.is_some())
            .map(|st| format!("{}{}", tokens::glyph::SENT, age((st.minutes * 60) as i64)))
            .collect();
        let mut rest = String::new();
        for st in sel.ping_steps.iter().filter(|st| st.sent_at.is_none()) {
            if !sent.is_empty() || !rest.is_empty() {
                rest.push_str(" ·");
            }
            rest.push_str(&format!(
                " {} at {}",
                age((st.minutes * 60) as i64),
                format_hhmm(st.due, state.tz_offset_secs)
            ));
        }
        if !sent.is_empty() {
            pings.push(Span::raw(" "));
            pings.push(Span::styled(
                sent.join(" "),
                sty(tokens::color::DONE, None, mode),
            ));
        }
        pings.push(Span::styled(rest, sty(tokens::color::TEXT_DIM, None, mode)));
    }
    let lines = vec![
        Line::from(vec![
            Span::styled(head, sty(tokens::color::BORDER, None, mode)),
            Span::styled(sel.folder.clone(), sty(tokens::color::ACCENT, None, mode)),
            Span::styled(format!(" {dash}"), sty(tokens::color::BORDER, None, mode)),
        ]),
        Line::from(Span::styled(
            truncate_chars(excerpt, w),
            sty(tokens::color::TEXT, None, mode),
        )),
        Line::from(pings),
    ];
    let r = Rect {
        y: top,
        height: 3,
        ..inner
    };
    Paragraph::new(lines).render(r, buf);
}

fn render_compact_logbook(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let entries = state.filtered_logbook();
    // The search while it is typed or set, else the day.
    let title = if state.mode == crate::state::InputMode::Filter {
        format!("/{}_", state.logbook_filter)
    } else if state.logbook_found.is_some() {
        format!("/{}", state.logbook_filter)
    } else {
        format_day_title(&state.logbook_date, &state.today_date)
    };
    let mut lines = vec![Line::from(Span::styled(
        format!(" {title} · {} entries", entries.len()),
        sty(tokens::color::ACCENT, None, mode).add_modifier(Modifier::BOLD),
    ))];
    let empty = if state.logbook_found.is_some() {
        format!(" Nothing found in the last {} days", state.logbook_days)
    } else {
        " No logbook entries for this day".to_string()
    };
    if entries.is_empty() {
        lines.push(Line::from(Span::styled(
            empty,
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

    // Only the Watch list fits here, so no `o open` (rule 3), and `↵ jump`
    // only when `↵` would jump: Watch tab, no session open, a session that
    // can jump.
    let keys: &[(&str, &str, bool)] = if state.narrow_can_jump() {
        &[("↵", "jump", true), ("q", "quit", false)]
    } else {
        &[("q", "quit", false)]
    };
    super::render_key_bar_with_toast(keys, state.toast.as_ref(), chunks[2], buf, mode);
}
