//! Full-width Session Detail screen (`02-session.png`, read-only pre-M9: NO reply box).

use super::{boxed_block, sty, truncate_chars};
use crate::model::{channel_word, compact_home_path, format_hhmm, HistorySegmentItem, SessionItem};
use crate::state::{AppState, InputMode};
use crate::tokens::{self, ColorMode};
use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Direction, Layout, Rect},
    style::Modifier,
    text::{Line, Span},
    widgets::{Paragraph, Widget, Wrap},
};
use wk_core::fmt::age;

pub fn render_full(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let Some(s) = state.selected_session() else {
        return;
    };
    if area.height < 8 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(6)])
        .split(area);

    render_breadcrumb(state, &s, chunks[0], buf, mode);

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(63), Constraint::Percentage(37)])
        .split(chunks[1]);

    if s.can_reply || state.mode == InputMode::Reply {
        let left = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(6), Constraint::Length(5)])
            .split(cols[0]);
        render_transcript(state, &s, left[0], buf, mode);
        render_reply_box(state, &s, left[1], buf, mode);
    } else {
        render_transcript(state, &s, cols[0], buf, mode);
    }
    render_sidebar(state, &s, cols[1], buf, mode);
}

fn render_reply_box(
    state: &AppState,
    s: &SessionItem,
    area: Rect,
    buf: &mut Buffer,
    mode: ColorMode,
) {
    let outer = Rect {
        x: area.x + 1,
        y: area.y,
        width: area.width.saturating_sub(1),
        height: area.height.saturating_sub(1),
    };
    let active = state.mode == InputMode::Reply;
    let border_tok = if active {
        tokens::color::ACCENT
    } else {
        tokens::color::BORDER
    };
    let block = boxed_block(Line::default(), border_tok, None, mode);
    let inner = block.inner(outer);
    block.render(outer, buf);

    let text = if active {
        let last_line = state.reply_draft.lines().last().unwrap_or("");
        format!("{last_line}▌")
    } else {
        "press r to type a reply…".to_string()
    };
    let text_col = if active {
        tokens::color::TEXT
    } else {
        tokens::color::TEXT_DIM
    };
    Paragraph::new(Line::from(vec![
        Span::styled(
            " reply › ",
            sty(tokens::color::ACCENT, None, mode).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            truncate_chars(&text, usize::from(inner.width).saturating_sub(10)),
            sty(text_col, None, mode),
        ),
    ]))
    .render(inner, buf);

    if area.height >= 5 {
        let hint_area = Rect {
            x: outer.x,
            y: outer.y + outer.height,
            width: outer.width,
            height: 1,
        };
        let target = s
            .terminal_label
            .as_deref()
            .or(s.terminal_program.as_deref())
            .unwrap_or("terminal");
        let left = " ↵ send to the session · ⇧↵ new line · esc cancel";
        let right = format!("goes to {target} ");
        let gap = usize::from(hint_area.width)
            .saturating_sub(left.chars().count() + right.chars().count());
        Paragraph::new(Line::from(vec![
            Span::styled(left, sty(tokens::color::TEXT_DIM, None, mode)),
            Span::raw(" ".repeat(gap)),
            Span::styled(right, sty(tokens::color::TEXT_DIM, None, mode)),
        ]))
        .render(hint_area, buf);
    }
}

fn render_breadcrumb(
    state: &AppState,
    s: &SessionItem,
    area: Rect,
    buf: &mut Buffer,
    mode: ColorMode,
) {
    let left_txt = format!(
        " < Watch / {} · {} ",
        s.folder,
        truncate_chars(&s.mission, 56)
    );
    let wait = s.age_text(state.now);
    let reason = match s.reason.as_str() {
        "permission" => format!("wants permission · waiting {wait}"),
        "question" => format!("asked a question {wait} ago"),
        "blocked" => format!("blocked · waiting {wait}"),
        _ => format!("{} {wait}", s.state.lower_word()),
    };
    let right_state = format!("{} {} ", s.state.glyph(), s.state.word());
    let right_rest = format!("· {reason} ");
    let used = left_txt.chars().count() + right_state.chars().count() + right_rest.chars().count();
    let gap = usize::from(area.width).saturating_sub(used);

    Paragraph::new(Line::from(vec![
        Span::styled(" < Watch / ", sty(tokens::color::TEXT_DIM, None, mode)),
        Span::styled(
            format!("{} · {} ", s.folder, truncate_chars(&s.mission, 56)),
            sty(tokens::color::ACCENT, None, mode).add_modifier(Modifier::BOLD),
        ),
        Span::raw(" ".repeat(gap)),
        Span::styled(
            right_state,
            sty(s.state.color(), None, mode).add_modifier(Modifier::BOLD),
        ),
        Span::styled(right_rest, sty(tokens::color::TEXT_DIM, None, mode)),
    ]))
    .render(area, buf);
}

fn render_transcript(
    state: &AppState,
    s: &SessionItem,
    area: Rect,
    buf: &mut Buffer,
    mode: ColorMode,
) {
    let outer = Rect {
        x: area.x + 1,
        y: area.y,
        width: area.width.saturating_sub(1),
        height: area.height,
    };
    let block = boxed_block(
        Line::from(Span::styled(
            " transcript ",
            sty(tokens::color::TEXT, None, mode).add_modifier(Modifier::BOLD),
        )),
        tokens::color::BORDER,
        None,
        mode,
    );
    let inner = block.inner(outer);
    block.render(outer, buf);

    let count_hint = format!(" last {} turns ", state.detail_turns.len());
    let hw = count_hint.chars().count() as u16;
    if outer.width > hw + 18 {
        let hint_rect = Rect {
            x: outer.x + outer.width.saturating_sub(hw + 1),
            y: outer.y,
            width: hw,
            height: 1,
        };
        Paragraph::new(Line::from(Span::styled(
            count_hint,
            sty(tokens::color::TEXT_DIM, None, mode),
        )))
        .render(hint_rect, buf);
    }

    let mut lines: Vec<Line<'static>> = Vec::new();
    if state.detail_turns.is_empty() {
        if let Some(reply) = &s.last_reply {
            lines.push(Line::from(vec![
                Span::styled(
                    format!(
                        "{} ",
                        s.last_reply_at
                            .map(|at| format_hhmm(at, state.tz_offset_secs))
                            .unwrap_or_else(|| "     ".into())
                    ),
                    sty(tokens::color::TEXT_DIM, None, mode),
                ),
                Span::styled("claude  ", sty(tokens::color::WORKING, None, mode)),
            ]));
            for l in reply.lines() {
                lines.push(Line::from(Span::styled(
                    format!("             {l}"),
                    sty(tokens::color::TEXT, None, mode),
                )));
            }
        } else {
            lines.push(Line::from(Span::styled(
                " No transcript turns recorded yet.",
                sty(tokens::color::TEXT_DIM, None, mode),
            )));
        }
    } else {
        if state.detail_scroll > 0 {
            lines.push(Line::from(Span::styled(
                format!(
                    " scrolled {} lines above bottom · ↓/j to return",
                    state.detail_scroll
                ),
                sty(tokens::color::TEXT_DIM, None, mode),
            )));
        } else {
            lines.push(Line::from(Span::styled(
                " ··· k to scroll up",
                sty(tokens::color::TEXT_DIM, None, mode),
            )));
        }
        for turn in &state.detail_turns {
            let tm = turn
                .at
                .map(|at| format_hhmm(at, state.tz_offset_secs))
                .unwrap_or_else(|| "     ".to_string());
            let (role_lbl, role_col) = if turn.role == "user" {
                ("you   ", tokens::color::ACCENT)
            } else {
                ("claude", tokens::color::WORKING)
            };
            let wrap_w = usize::from(inner.width).saturating_sub(17).max(16);
            let mut wrapped: Vec<String> = Vec::new();
            for raw_line in turn.text.lines() {
                let mut cur = String::new();
                for word in raw_line.split_whitespace() {
                    let needed = if cur.is_empty() {
                        word.chars().count()
                    } else {
                        cur.chars().count() + 1 + word.chars().count()
                    };
                    if needed > wrap_w && !cur.is_empty() {
                        wrapped.push(std::mem::take(&mut cur));
                    }
                    if !cur.is_empty() {
                        cur.push(' ');
                    }
                    cur.push_str(word);
                }
                if !cur.is_empty() || wrapped.is_empty() {
                    wrapped.push(cur);
                }
            }
            let mut turn_lines = wrapped.into_iter();
            let first = turn_lines.next().unwrap_or_default();
            lines.push(Line::from(vec![
                Span::styled(format!(" {tm} "), sty(tokens::color::TEXT_DIM, None, mode)),
                Span::styled(format!("{role_lbl}  "), sty(role_col, None, mode)),
                Span::styled(first, sty(tokens::color::TEXT, None, mode)),
            ]));
            for cont in turn_lines {
                lines.push(Line::from(vec![
                    Span::raw("               "),
                    Span::styled(cont, sty(tokens::color::TEXT, None, mode)),
                ]));
            }
        }
    }

    let vis = usize::from(inner.height);
    let total = lines.len();
    let max_scroll = total.saturating_sub(vis);
    let scroll_up = state.detail_scroll.min(max_scroll);
    let start = total.saturating_sub(vis + scroll_up);

    Paragraph::new(lines)
        .scroll((start as u16, 0))
        .wrap(Wrap { trim: false })
        .render(inner, buf);
}

fn render_sidebar(
    state: &AppState,
    s: &SessionItem,
    area: Rect,
    buf: &mut Buffer,
    mode: ColorMode,
) {
    let outer = Rect {
        x: area.x,
        y: area.y,
        width: area.width.saturating_sub(1),
        height: area.height,
    };
    let boxes = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(7),
            Constraint::Length(7),
            Constraint::Length(7),
            Constraint::Min(5),
        ])
        .split(outer);

    render_session_info_box(state, s, boxes[0], buf, mode);
    render_history_box(state, s, boxes[1], buf, mode);
    render_pings_box(state, s, boxes[2], buf, mode);
    render_pickup_box(s, boxes[3], buf, mode);
}

fn render_session_info_box(
    state: &AppState,
    s: &SessionItem,
    area: Rect,
    buf: &mut Buffer,
    mode: ColorMode,
) {
    let block = boxed_block(
        Span::styled(" session ", sty(tokens::color::TEXT, None, mode)),
        tokens::color::BORDER,
        None,
        mode,
    );
    let inner = block.inner(area);
    block.render(area, buf);

    let started = s
        .started_at
        .map(|at| {
            format!(
                "{} · {} ago",
                format_hhmm(at, state.tz_offset_secs),
                age((state.now - at).max(0))
            )
        })
        .unwrap_or_else(|| "—".into());
    let term = s.terminal_label.as_deref().unwrap_or("—");

    let lines = vec![
        Line::from(vec![
            Span::styled(" folder    ", sty(tokens::color::TEXT_DIM, None, mode)),
            Span::styled(
                compact_home_path(&s.cwd, state.home_dir.as_deref()),
                sty(tokens::color::TEXT, None, mode),
            ),
        ]),
        Line::from(vec![
            Span::styled(" session   ", sty(tokens::color::TEXT_DIM, None, mode)),
            Span::styled(s.sid.clone(), sty(tokens::color::TEXT_MUTED, None, mode)),
        ]),
        Line::from(vec![
            Span::styled(" terminal  ", sty(tokens::color::TEXT_DIM, None, mode)),
            Span::styled(term.to_string(), sty(tokens::color::TEXT, None, mode)),
        ]),
        Line::from(vec![
            Span::styled(" started   ", sty(tokens::color::TEXT_DIM, None, mode)),
            Span::styled(started, sty(tokens::color::TEXT_MUTED, None, mode)),
        ]),
    ];
    Paragraph::new(lines).render(inner, buf);
}

fn render_history_box(
    state: &AppState,
    s: &SessionItem,
    area: Rect,
    buf: &mut Buffer,
    mode: ColorMode,
) {
    let block = boxed_block(
        Span::styled(" state history ", sty(tokens::color::TEXT, None, mode)),
        tokens::color::BORDER,
        None,
        mode,
    );
    let inner = block.inner(area);
    block.render(area, buf);

    let segs: Vec<HistorySegmentItem> = if state.detail_history.is_empty() {
        vec![HistorySegmentItem {
            state: s.state,
            from: s.since.unwrap_or(state.now),
            to: None,
        }]
    } else {
        state.detail_history.clone()
    };

    let bar_w = usize::from(inner.width.saturating_sub(2)).max(4);
    let total_span: i64 = segs
        .iter()
        .map(|seg| (seg.to.unwrap_or(state.now) - seg.from).max(1))
        .sum::<i64>()
        .max(1);
    let mut bar_spans = vec![Span::raw(" ")];
    let mut drawn = 0usize;
    for (idx, seg) in segs.iter().enumerate() {
        let seg_secs = (seg.to.unwrap_or(state.now) - seg.from).max(1);
        let cells = if idx + 1 == segs.len() {
            bar_w.saturating_sub(drawn)
        } else {
            ((seg_secs as usize * bar_w) / total_span as usize).max(1)
        };
        drawn += cells;
        bar_spans.push(Span::styled(
            tokens::glyph::METER_FULL.repeat(cells),
            sty(seg.state.color(), None, mode),
        ));
    }

    let mut lines = vec![Line::from(bar_spans)];
    for seg in segs.iter().rev().take(3).rev() {
        let end = seg.to.unwrap_or(state.now);
        let dur = age((end - seg.from).max(0));
        let now_tag = if seg.to.is_none() { " ← now" } else { "" };
        lines.push(Line::from(vec![
            Span::styled(
                format!(" {}  ", format_hhmm(seg.from, state.tz_offset_secs)),
                sty(tokens::color::TEXT_DIM, None, mode),
            ),
            Span::styled(
                format!("{} {}  ", seg.state.glyph(), seg.state.lower_word()),
                sty(seg.state.color(), None, mode),
            ),
            Span::styled(
                format!("{dur}{now_tag}"),
                sty(tokens::color::TEXT_DIM, None, mode),
            ),
        ]));
    }
    Paragraph::new(lines).render(inner, buf);
}

fn render_pings_box(
    state: &AppState,
    s: &SessionItem,
    area: Rect,
    buf: &mut Buffer,
    mode: ColorMode,
) {
    let block = boxed_block(
        Span::styled(" pings ", sty(tokens::color::TEXT, None, mode)),
        tokens::color::BORDER,
        None,
        mode,
    );
    let inner = block.inner(area);
    block.render(area, buf);

    let mut lines = Vec::new();
    if s.ping_steps.is_empty() {
        lines.push(Line::from(Span::styled(
            " No ping steps active",
            sty(tokens::color::TEXT_DIM, None, mode),
        )));
    } else {
        for st in s.ping_steps.iter().take(4) {
            let dur = age((st.minutes * 60) as i64);
            let hhmm = format_hhmm(st.due, state.tz_offset_secs);
            if st.sent_at.is_some() {
                let chs: Vec<&str> = st.channels.iter().map(|c| channel_word(c)).collect();
                lines.push(Line::from(vec![
                    Span::styled(
                        format!(" {} ", tokens::glyph::SENT),
                        sty(tokens::color::DONE, None, mode),
                    ),
                    Span::styled(
                        format!("{dur: <4} {hhmm}  "),
                        sty(tokens::color::TEXT, None, mode),
                    ),
                    Span::styled(
                        format!("sent to {}", chs.join(", ")),
                        sty(tokens::color::TEXT_MUTED, None, mode),
                    ),
                ]));
            } else {
                lines.push(Line::from(vec![
                    Span::styled(" · ", sty(tokens::color::TEXT_DIM, None, mode)),
                    Span::styled(
                        format!("{dur: <4} {hhmm}  "),
                        sty(tokens::color::TEXT_DIM, None, mode),
                    ),
                    Span::styled("reminder", sty(tokens::color::TEXT_DIM, None, mode)),
                ]));
            }
        }
    }
    Paragraph::new(lines).render(inner, buf);
}

fn render_pickup_box(s: &SessionItem, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let block = boxed_block(
        Span::styled(" pick it up later ", sty(tokens::color::TEXT, None, mode)),
        tokens::color::BORDER,
        None,
        mode,
    );
    let inner = block.inner(area);
    block.render(area, buf);

    let lines = vec![
        Line::from(vec![
            Span::styled(" attach   ", sty(tokens::color::TEXT_DIM, None, mode)),
            Span::styled(
                s.attach_cmd.as_deref().unwrap_or("—").to_string(),
                sty(tokens::color::TEXT, None, mode),
            ),
        ]),
        Line::from(vec![
            Span::styled(" resume   ", sty(tokens::color::TEXT_DIM, None, mode)),
            Span::styled(
                truncate_chars(&s.resume_cmd, usize::from(inner.width).saturating_sub(11)),
                sty(tokens::color::TEXT_MUTED, None, mode),
            ),
        ]),
    ];
    Paragraph::new(lines).render(inner, buf);
}
