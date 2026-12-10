//! Session screen (`tui/02`). No reply box before M9, so the transcript box
//! takes its height; the jump, copy and mute keys work (M7).

use super::{boxed_block, fit_line, pad_right, sty, truncate_chars};
use crate::model::{
    channel_word, display_dir, display_resume, format_hhmm, HistorySegmentItem, SessionItem,
    ToolCallItem, TranscriptTurnItem, DETAIL_TURNS,
};
use crate::state::AppState;
use crate::tokens::{self, ColorMode};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Widget},
};
use wk_core::fmt::age;

/// Time 6ch and role 7ch, 1ch apart: a turn's text starts 15 columns in.
const TEXT_COL: usize = 15;

pub fn render_full(state: &AppState, area: Rect, buf: &mut Buffer, mode: ColorMode) {
    let Some(s) = state.selected_session() else {
        return;
    };
    if area.height < 8 {
        return;
    }
    let wide = area.width >= tokens::layout::FULL_TABLE_MIN_COLS;
    let (margin, gap) = if wide { (2u16, 2u16) } else { (0, 1) };
    let x = area.x + margin;
    let w = area.width.saturating_sub(margin * 2);

    let crumb = Rect {
        x,
        y: area.y,
        width: w,
        height: 1,
    };
    render_breadcrumb(state, &s, crumb, buf, mode);

    // One blank row, then the transcript and the sidebar (1.7 : 1, 2ch apart).
    let top = area.y + 2;
    let h = area.height.saturating_sub(2);
    let avail = w.saturating_sub(gap);
    let side_w = avail * 57 / 158;
    let main_w = avail - side_w;
    let main = Rect {
        x,
        y: top,
        width: main_w,
        height: h,
    };
    let side = Rect {
        x: x + main_w + gap,
        y: top,
        width: side_w,
        height: h,
    };
    render_transcript(state, &s, main, buf, mode);
    render_sidebar(state, &s, side, buf, mode);
}

fn bold(color: tokens::ColorToken, mode: ColorMode) -> Style {
    sty(color, None, mode).add_modifier(Modifier::BOLD)
}

/// `‹ Watch  /  docs · update API reference` … `▲ NEEDS YOU · asked a question 12m ago`.
fn render_breadcrumb(
    state: &AppState,
    s: &SessionItem,
    area: Rect,
    buf: &mut Buffer,
    mode: ColorMode,
) {
    let wait = s.age_text(state.now);
    let reason = match s.reason.as_str() {
        "permission" => format!("wants permission · waiting {wait}"),
        "question" => format!("asked a question {wait} ago"),
        "blocked" => format!("blocked · waiting {wait}"),
        _ => format!("{} {wait}", s.state.lower_word()),
    };
    let right_state = format!("{} {}", s.state.glyph(), s.state.word());
    let right_rest = format!(" · {reason}");
    let right_w = right_state.chars().count() + right_rest.chars().count();
    let lead = "‹ Watch";
    let sep = "  /  ";
    let width = usize::from(area.width);
    let room = width.saturating_sub(right_w + 2 + lead.chars().count() + sep.chars().count());
    let title = truncate_chars(&format!("{} · {}", s.folder, s.mission), room);
    let used = lead.chars().count() + sep.chars().count() + title.chars().count() + right_w;

    Paragraph::new(Line::from(vec![
        Span::styled(lead, sty(tokens::color::TEXT_DIM, None, mode)),
        Span::styled(sep, sty(tokens::color::TEXT_FAINT, None, mode)),
        Span::styled(title, bold(tokens::color::ACCENT, mode)),
        Span::raw(" ".repeat(width.saturating_sub(used))),
        Span::styled(right_state, bold(s.state.color(), mode)),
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
    let block = boxed_block(
        Line::from(Span::styled(
            " transcript ",
            bold(tokens::color::TEXT, mode),
        )),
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
    let w = usize::from(content.width);
    let h = usize::from(content.height);
    if h == 0 || w == 0 {
        return;
    }

    // Before the transcript is read, the last reply the session list carries.
    let fallback;
    let own = own_turns(state, s);
    let turns: &[TranscriptTurnItem] = if !own.is_empty() {
        own
    } else if let Some(reply) = &s.last_reply {
        fallback = [TranscriptTurnItem {
            role: "assistant".into(),
            text: reply.clone(),
            at: s.last_reply_at,
            ..TranscriptTurnItem::default()
        }];
        &fallback
    } else {
        Paragraph::new(Line::from(Span::styled(
            "No transcript turns recorded yet.",
            sty(tokens::color::TEXT_DIM, None, mode),
        )))
        .render(content, buf);
        return;
    };

    let (lines, starts) = transcript_lines(state, s, turns, w, mode);
    let n = turns.len();
    // The app reads at most DETAIL_TURNS turns: at the cap, older ones may
    // exist, so no total is claimed.
    let capped = !own.is_empty() && n >= DETAIL_TURNS;
    let hint = |first: usize| first > 0 || capped;
    // Show the current exchange: from the latest prompt, or later if the
    // rest doesn't fit. `k` scrolls up one turn at a time.
    let fits = |first: usize| {
        let room = if hint(first) { h.saturating_sub(2) } else { h };
        lines.len() - starts[first] <= room
    };
    let mut first = turns.iter().rposition(|t| t.role == "user").unwrap_or(0);
    while first + 1 < n && !fits(first) {
        first += 1;
    }
    let scrolled = state.detail_scroll > 0;
    let first = first.saturating_sub(state.detail_scroll);

    let mut out: Vec<Line<'static>> = Vec::new();
    if hint(first) {
        let text = if first == 0 {
            "··· older turns not shown".to_string()
        } else {
            let turns_word = if first == 1 { "turn" } else { "turns" };
            format!("··· {first} earlier {turns_word} · k to scroll up")
        };
        out.push(Line::from(Span::styled(
            text,
            sty(tokens::color::TEXT_FAINT, None, mode),
        )));
        out.push(Line::default());
    }
    let room = h.saturating_sub(out.len());
    let from = starts[first];
    // When even the last turn doesn't fit, keep its end in view.
    let skip = if !scrolled {
        (lines.len() - from).saturating_sub(room)
    } else {
        0
    };
    let shown_to = (from + skip + room).min(lines.len());
    out.extend(lines[from + skip..shown_to].iter().cloned());
    Paragraph::new(out).render(content, buf);

    let of = if capped {
        format!("the last {n}")
    } else {
        n.to_string()
    };
    let label = if scrolled {
        let last = starts.iter().filter(|st| **st < shown_to).count();
        format!(" turns {}–{last} of {of} ", first + 1)
    } else if capped {
        format!(" last {} turns ", n - first)
    } else if first == 0 {
        let word = if n == 1 { "turn" } else { "turns" };
        format!(" {n} {word} ")
    } else {
        format!(" last {} turns of {n} ", n - first)
    };
    let lw = label.chars().count() as u16;
    if area.width > lw + 16 {
        let r = Rect {
            x: area.x + area.width - lw - 1,
            y: area.y,
            width: lw,
            height: 1,
        };
        Paragraph::new(Line::from(Span::styled(
            label,
            sty(tokens::color::TEXT_DIM, None, mode),
        )))
        .render(r, buf);
    }
}

/// The loaded turns when they are this session's; a late answer for another
/// session never shows under this one.
fn own_turns<'a>(state: &'a AppState, s: &SessionItem) -> &'a [TranscriptTurnItem] {
    if state.detail_sid == s.sid {
        &state.detail_turns
    } else {
        &[]
    }
}

/// Every line of the turns (time 6ch, role 7ch, then the text, tool rows and
/// footer), and the first line of each turn.
fn transcript_lines(
    state: &AppState,
    s: &SessionItem,
    turns: &[TranscriptTurnItem],
    w: usize,
    mode: ColorMode,
) -> (Vec<Line<'static>>, Vec<usize>) {
    let text_w = w.saturating_sub(TEXT_COL).max(16);
    let home = state.home_dir.as_deref();
    // Results line up after the longest input, so leave them room.
    let input_w = turns
        .iter()
        .flat_map(|t| &t.tools)
        .map(|c| tool_input(c, &s.cwd, home).chars().count())
        .max()
        .unwrap_or(0)
        .min(text_w.saturating_sub(2 + 6 + 2 + 16));

    let mut lines = Vec::new();
    let mut starts = Vec::with_capacity(turns.len());
    let mut prev: Option<(&str, Option<String>)> = None;
    for t in turns {
        starts.push(lines.len());
        let user = t.role == "user";
        let has_text = !t.text.trim().is_empty();
        let tm = t.at.map(|at| format_hhmm(at, state.tz_offset_secs));
        // The role starts each prompt and reply; tool-only turns of the same
        // role run on under it. The time shows when it changes.
        let show_role = match &prev {
            None => true,
            Some((role, _)) => *role != t.role || has_text,
        };
        let show_time = show_role || prev.as_ref().map(|p| &p.1) != Some(&tm);

        let mut rows: Vec<Vec<Span<'static>>> = Vec::new();
        if has_text {
            for l in wrap(&t.text, text_w) {
                rows.push(vec![Span::styled(l, sty(tokens::color::TEXT, None, mode))]);
            }
        }
        for c in &t.tools {
            rows.push(tool_spans(c, &s.cwd, home, input_w, text_w, mode));
        }
        if let Some(f) = &t.footer {
            for l in wrap(f, text_w) {
                rows.push(vec![Span::styled(
                    l,
                    sty(tokens::color::TEXT_DIM, None, mode),
                )]);
            }
        }
        if rows.is_empty() {
            rows.push(Vec::new());
        }

        for (j, row) in rows.into_iter().enumerate() {
            let mut spans = if j == 0 {
                let time = if show_time {
                    tm.clone().unwrap_or_default()
                } else {
                    String::new()
                };
                let (role, color) = if user {
                    ("you", tokens::color::ACCENT)
                } else {
                    ("claude", tokens::color::WORKING)
                };
                let role = if show_role { role } else { "" };
                vec![
                    Span::styled(
                        format!("{} ", pad_right(&time, 6)),
                        sty(tokens::color::TEXT_DIM, None, mode),
                    ),
                    Span::styled(format!("{} ", pad_right(role, 7)), sty(color, None, mode)),
                ]
            } else {
                vec![Span::raw(" ".repeat(TEXT_COL))]
            };
            spans.extend(row);
            lines.push(Line::from(spans));
        }
        prev = Some((t.role.as_str(), tm));
    }
    (lines, starts)
}

/// Word wrap at `width` columns; a blank line stays one line.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let mut cur = String::new();
        for word in raw.split_whitespace() {
            let need = if cur.is_empty() {
                word.chars().count()
            } else {
                cur.chars().count() + 1 + word.chars().count()
            };
            if need > width && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(word);
        }
        out.push(cur);
    }
    out
}

/// What a tool call worked on, relative to the session folder:
/// `openapi.yaml`, `"/v2/" in docs/`, `npm run docs:build`.
fn tool_input(c: &ToolCallItem, cwd: &str, home: Option<&str>) -> String {
    let base = cwd.trim_end_matches('/');
    let rel = |p: &str| -> String {
        match p.strip_prefix(base) {
            Some("") => ".".into(),
            Some(r) if r.starts_with('/') && !base.is_empty() => r[1..].to_string(),
            // Rule 10: `~/…` under the home folder, else `…/name`.
            _ if p.starts_with('/') => display_dir(p, home),
            // Already relative (`src/lib`, `.`): as written.
            _ => p.to_string(),
        }
    };
    match c.name.as_str() {
        "Grep" => {
            let pat = format!("\"{}\"", c.input);
            match &c.path {
                Some(p) => format!("{pat} in {}", rel(p)),
                None => pat,
            }
        }
        "Glob" => match &c.path {
            Some(p) => format!("{} in {}", c.input, rel(p)),
            None => c.input.clone(),
        },
        "Bash" => c.input.clone(),
        _ if c.input.starts_with('/') => rel(&c.input),
        _ => c.input.clone(),
    }
}

/// `● Edit  docs/reference/billing.md  +84 −31`.
fn tool_spans(
    c: &ToolCallItem,
    cwd: &str,
    home: Option<&str>,
    input_w: usize,
    text_w: usize,
    mode: ColorMode,
) -> Vec<Span<'static>> {
    let name_w = c.name.chars().count().max(4) + 2;
    let mut v = vec![
        Span::styled(
            format!("{} ", tokens::state::WORKING_GLYPH),
            sty(tokens::color::WORKING, None, mode),
        ),
        Span::styled(
            pad_right(&c.name, name_w),
            sty(tokens::color::TEXT, None, mode),
        ),
    ];
    let input = tool_input(c, cwd, home);
    let result = tool_result(c, mode);
    let room = text_w.saturating_sub(2 + name_w);
    if result.is_empty() {
        v.push(Span::styled(
            truncate_chars(&input, room),
            sty(tokens::color::TEXT, None, mode),
        ));
    } else {
        let iw = input_w.min(room);
        v.push(Span::styled(
            format!("{}  ", pad_right(&truncate_chars(&input, iw), iw)),
            sty(tokens::color::TEXT, None, mode),
        ));
        v.extend(result);
    }
    v
}

/// What the result says: `23 matches`, `+84 −31`, `✓ built in 9.2s`.
fn tool_result(c: &ToolCallItem, mode: ColorMode) -> Vec<Span<'static>> {
    let dim = sty(tokens::color::TEXT_DIM, None, mode);
    if c.error {
        return vec![Span::styled(
            "failed",
            sty(tokens::color::BLOCKED, None, mode),
        )];
    }
    let plural = |n: u64, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    if let Some(n) = c.matches {
        return vec![Span::styled(plural(n, "match", "matches"), dim)];
    }
    if let Some(n) = c.files {
        return vec![Span::styled(plural(n, "file", "files"), dim)];
    }
    if c.added.is_some() || c.removed.is_some() {
        return vec![
            Span::styled(
                format!("+{}", c.added.unwrap_or(0)),
                sty(tokens::color::DONE, None, mode),
            ),
            Span::raw(" "),
            Span::styled(
                format!("−{}", c.removed.unwrap_or(0)),
                sty(tokens::color::BLOCKED, None, mode),
            ),
        ];
    }
    if let Some(note) = &c.note {
        return vec![Span::styled(
            format!("{} {note}", tokens::glyph::SENT),
            sty(tokens::color::DONE, None, mode),
        )];
    }
    Vec::new()
}

/// The four boxes, each sized to what it holds, one blank row apart. A short
/// panel drops the gaps, then state history, then pings, so "pick it up
/// later" stays on screen. Rows too long for the panel end in `…`.
fn render_sidebar(
    state: &AppState,
    s: &SessionItem,
    area: Rect,
    buf: &mut Buffer,
    mode: ColorMode,
) {
    // Inside: the border and one column of padding on each side.
    let cw = usize::from(area.width.saturating_sub(4));
    let fit = |lines: Vec<Line<'static>>| -> Vec<Line<'static>> {
        lines.into_iter().map(|l| fit_line(l, cw)).collect()
    };
    let session = fit(session_lines(state, s, cw, mode));
    let history = fit(history_lines(state, s, cw, mode));
    let pings = fit(ping_lines(state, s, mode));
    let pickup = fit(pickup_lines(state, s, cw, true, mode));
    let labels_only = fit(pickup_lines(state, s, cw, false, mode));
    let boxes = sidebar_boxes(
        &[session.len(), history.len(), pings.len()],
        [pickup.len(), labels_only.len()],
        area.height,
    );
    let pickup = if boxes.commands { pickup } else { labels_only };
    let all = [
        ("session", session),
        ("state history", history),
        ("pings", pings),
        ("pick it up later", pickup),
    ];
    let bottom = area.y + area.height;
    let mut y = area.y;
    for (i, (title, lines)) in all.into_iter().enumerate() {
        if !boxes.show[i] {
            continue;
        }
        if y + 3 > bottom {
            break;
        }
        let hgt = (lines.len() as u16 + 2).min(bottom - y);
        let r = Rect {
            x: area.x,
            y,
            width: area.width,
            height: hgt,
        };
        let block = boxed_block(
            Span::styled(format!(" {title} "), bold(tokens::color::TEXT, mode)),
            tokens::color::BORDER,
            None,
            mode,
        );
        let inner = block.inner(r);
        block.render(r, buf);
        let content = Rect {
            x: inner.x + 1,
            width: inner.width.saturating_sub(2),
            ..inner
        };
        Paragraph::new(lines).render(content, buf);
        y += hgt + boxes.gap;
    }
}

struct SidebarBoxes {
    /// session, state history, pings, pick it up later
    show: [bool; 4],
    gap: u16,
    /// Pick it up later with its commands (else labels only).
    commands: bool,
}

/// The first layout, in order of preference, whose boxes fit in `height`
/// rows. `rows` is the content rows of session, state history and pings;
/// `pickup` of pick it up later with its commands, then with labels only.
/// The commands win over pings and history; labels only come last.
fn sidebar_boxes(rows: &[usize; 3], pickup: [usize; 2], height: u16) -> SidebarBoxes {
    const TRIES: [([bool; 4], u16); 6] = [
        ([true, true, true, true], 1),
        ([true, true, true, true], 0),
        ([true, false, true, true], 1),
        ([true, false, true, true], 0),
        ([true, false, false, true], 1),
        ([true, false, false, true], 0),
    ];
    for commands in [true, false] {
        let p = pickup[usize::from(!commands)];
        let rows = [rows[0], rows[1], rows[2], p];
        for (show, gap) in TRIES {
            let n = show.iter().filter(|v| **v).count();
            let need: usize = rows
                .iter()
                .zip(show)
                .filter(|(_, v)| *v)
                .map(|(r, _)| r + 2)
                .sum::<usize>()
                + usize::from(gap) * n.saturating_sub(1);
            if need <= usize::from(height) {
                return SidebarBoxes {
                    show,
                    gap,
                    commands,
                };
            }
        }
    }
    let (show, gap) = TRIES[TRIES.len() - 1];
    SidebarBoxes {
        show,
        gap,
        commands: false,
    }
}

/// A `label     value` row: the label 9ch, then 1ch apart.
fn fact(label: &str, value: Vec<Span<'static>>, mode: ColorMode) -> Line<'static> {
    let mut v = vec![Span::styled(
        format!("{} ", pad_right(label, 9)),
        sty(tokens::color::TEXT_DIM, None, mode),
    )];
    v.extend(value);
    Line::from(v)
}

fn session_lines(
    state: &AppState,
    s: &SessionItem,
    cw: usize,
    mode: ColorMode,
) -> Vec<Line<'static>> {
    let text = |t: String| vec![Span::styled(t, sty(tokens::color::TEXT, None, mode))];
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
    let mut lines = vec![
        fact(
            "folder",
            text(display_dir(&s.cwd, state.home_dir.as_deref())),
            mode,
        ),
        fact(
            "session",
            text(truncate_chars(&s.sid, cw.saturating_sub(10))),
            mode,
        ),
        fact(
            "terminal",
            text(s.terminal_label.clone().unwrap_or_else(|| "—".into())),
            mode,
        ),
        fact("started", text(started), mode),
    ];
    // Over the replies read so far; hidden until there is one, and while the
    // newest one read isn't the session's last reply (a reload is on its way).
    let replies: Vec<&TranscriptTurnItem> = own_turns(state, s)
        .iter()
        .filter(|t| t.role != "user" && !t.text.trim().is_empty())
        .collect();
    let current = replies
        .last()
        .is_some_and(|t| t.at.is_some() && t.at == s.last_reply_at);
    if current {
        let with = replies.iter().filter(|t| t.footer.is_some()).count();
        let r = replies.len();
        // At the read cap, older replies weren't seen: say which ones count.
        let capped = own_turns(state, s).len() >= DETAIL_TURNS;
        let value = match (with == r, capped) {
            (true, false) => vec![
                Span::styled(tokens::glyph::SENT, sty(tokens::color::DONE, None, mode)),
                Span::styled(
                    " in every reply so far",
                    sty(tokens::color::TEXT, None, mode),
                ),
            ],
            (true, true) => vec![
                Span::styled(tokens::glyph::SENT, sty(tokens::color::DONE, None, mode)),
                Span::styled(
                    format!(" in the last {r} replies"),
                    sty(tokens::color::TEXT, None, mode),
                ),
            ],
            (false, false) => vec![Span::styled(
                format!("in {with} of {r} replies so far"),
                sty(tokens::color::TEXT_MUTED, None, mode),
            )],
            (false, true) => vec![Span::styled(
                format!("in {with} of the last {r} replies"),
                sty(tokens::color::TEXT_MUTED, None, mode),
            )],
        };
        lines.push(fact("footer", value, mode));
    }
    lines
}

/// The bar (one cell a minute, scaled down to fit) and the last 3 states.
fn history_lines(
    state: &AppState,
    s: &SessionItem,
    cw: usize,
    mode: ColorMode,
) -> Vec<Line<'static>> {
    let segs: Vec<HistorySegmentItem> =
        if state.detail_sid != s.sid || state.detail_history.is_empty() {
            vec![HistorySegmentItem {
                state: s.state,
                from: s.since.unwrap_or(state.now),
                to: None,
            }]
        } else {
            state.detail_history.clone()
        };
    let mins: Vec<usize> = segs
        .iter()
        .map(|seg| (((seg.to.unwrap_or(state.now) - seg.from).max(0) / 60) as usize).max(1))
        .collect();
    let total: usize = mins.iter().sum();
    let bar_w = cw.max(1);
    let mut bar = Vec::new();
    let mut drawn = 0usize;
    for (i, (seg, m)) in segs.iter().zip(&mins).enumerate() {
        let cells = if total <= bar_w {
            *m
        } else if i + 1 == segs.len() {
            bar_w.saturating_sub(drawn)
        } else {
            (m * bar_w / total).max(1)
        };
        drawn += cells;
        bar.push(Span::styled(
            tokens::glyph::METER_FULL.repeat(cells),
            sty(seg.state.color(), None, mode),
        ));
    }

    let mut lines = vec![Line::from(bar)];
    for seg in segs.iter().rev().take(3).rev() {
        let end = seg.to.unwrap_or(state.now);
        let mut row = vec![
            Span::styled(
                format!(
                    "{} ",
                    pad_right(&format_hhmm(seg.from, state.tz_offset_secs), 6)
                ),
                sty(tokens::color::TEXT_DIM, None, mode),
            ),
            Span::styled(
                format!(
                    "{} ",
                    pad_right(
                        &format!("{} {}", seg.state.glyph(), seg.state.lower_word()),
                        13
                    )
                ),
                sty(seg.state.color(), None, mode),
            ),
            Span::styled(
                age((end - seg.from).max(0)),
                sty(tokens::color::TEXT, None, mode),
            ),
        ];
        if seg.to.is_none() {
            row.push(Span::styled(
                " ← now",
                sty(tokens::color::TEXT_DIM, None, mode),
            ));
        }
        lines.push(Line::from(row));
    }
    lines
}

/// `✓  10m    14:30  sent to Mac, Slack`, then `·` rows for the reminders.
fn ping_lines(state: &AppState, s: &SessionItem, mode: ColorMode) -> Vec<Line<'static>> {
    if s.ping_steps.is_empty() {
        return vec![Line::from(Span::styled(
            "No ping steps active",
            sty(tokens::color::TEXT_DIM, None, mode),
        ))];
    }
    let durs: Vec<String> = s
        .ping_steps
        .iter()
        .map(|st| age((st.minutes * 60) as i64))
        .collect();
    let dur_w = durs
        .iter()
        .map(|d| d.chars().count())
        .max()
        .unwrap_or(0)
        .max(5);
    let mut lines = Vec::new();
    for (st, dur) in s.ping_steps.iter().zip(&durs) {
        let sent = st.sent_at.is_some();
        let (mark, mark_color) = if sent {
            (tokens::glyph::SENT, tokens::color::DONE)
        } else {
            ("·", tokens::color::TEXT_DIM)
        };
        let what = if sent {
            let chs: Vec<&str> = st
                .channels
                .iter()
                .map(|c| channel_word(c, state.is_mac))
                .collect();
            Span::styled(
                format!("sent to {}", chs.join(", ")),
                sty(tokens::color::TEXT, None, mode),
            )
        } else {
            Span::styled("reminder", sty(tokens::color::TEXT_MUTED, None, mode))
        };
        lines.push(Line::from(vec![
            Span::styled(
                format!("{} ", pad_right(mark, 2)),
                sty(mark_color, None, mode),
            ),
            Span::styled(
                format!("{} ", pad_right(dur, dur_w)),
                sty(tokens::color::TEXT, None, mode),
            ),
            Span::styled(
                format!(
                    "{} ",
                    pad_right(&format_hhmm(st.due, state.tz_offset_secs), 6)
                ),
                sty(tokens::color::TEXT_DIM, None, mode),
            ),
            what,
        ]));
    }
    // Replying in the session cancels the rest; `m` mutes them.
    if s.ping_steps.iter().any(|st| st.sent_at.is_none()) {
        let hint = if state.key_works("m") {
            "replying cancels the rest · m mutes this session"
        } else {
            "replying cancels the rest"
        };
        lines.push(Line::from(Span::styled(
            hint,
            sty(tokens::color::TEXT_DIM, None, mode),
        )));
    }
    lines
}

/// `s` in rows of at most `w` columns, broken at spaces; a word wider than a
/// row is split across rows. Empty when `w` is 0.
fn wrap_words(s: &str, w: usize) -> Vec<String> {
    if w == 0 {
        return Vec::new();
    }
    let mut rows: Vec<String> = Vec::new();
    let mut row = String::new();
    for word in s.split_whitespace() {
        let mut word: Vec<char> = word.chars().collect();
        let used = row.chars().count();
        if used > 0 && used + 1 + word.len() <= w {
            row.push(' ');
            row.extend(&word);
            continue;
        }
        if used > 0 {
            rows.push(std::mem::take(&mut row));
        }
        while word.len() > w {
            rows.push(word.drain(..w).collect());
        }
        row = word.into_iter().collect();
    }
    if !row.is_empty() {
        rows.push(row);
    }
    rows
}

/// attach, resume (the folder form, rule 10) and when the logbook entry comes.
/// A copy key (`a copy`, `y copy`) ends the command's first row, in the last
/// 7 columns (`tui/02`'s grid: 8ch label, value, 6ch key, 1ch apart). The key
/// copies the full command, never the shortened form shown here.
fn pickup_lines(
    state: &AppState,
    s: &SessionItem,
    cw: usize,
    commands: bool,
    mode: ColorMode,
) -> Vec<Line<'static>> {
    let label = |l: &str| {
        Span::styled(
            format!("{} ", pad_right(l, 8)),
            sty(tokens::color::TEXT_DIM, None, mode),
        )
    };
    let val_w = cw.saturating_sub(9 + 7);
    let mut lines = Vec::new();
    // A command shows whole, wrapped under its label when it is too long for
    // one row; without `commands`, only the label (never a command cut short)
    // and its copy key, which needs no command on screen.
    let mut command = |name: &str, cmd: &str, key: &str| {
        let rows = if commands {
            wrap_words(cmd, val_w)
        } else {
            Vec::new()
        };
        let copy = state.key_works(key).then(|| {
            Span::styled(
                format!(" {key} copy"),
                sty(tokens::color::TEXT_MUTED, None, mode),
            )
        });
        if rows.is_empty() {
            let mut spans = vec![label(name)];
            if let Some(copy) = copy.clone() {
                spans.push(Span::raw(" ".repeat(val_w)));
                spans.push(copy);
            }
            lines.push(Line::from(spans));
        }
        for (i, row) in rows.into_iter().enumerate() {
            let first = i == 0;
            let head = if first {
                label(name)
            } else {
                Span::raw(" ".repeat(9))
            };
            let mut spans = vec![head];
            match copy.clone().filter(|_| first) {
                Some(copy) => {
                    spans.push(Span::styled(
                        pad_right(&row, val_w),
                        sty(tokens::color::TEXT, None, mode),
                    ));
                    spans.push(copy);
                }
                None => spans.push(Span::styled(row, sty(tokens::color::TEXT, None, mode))),
            }
            lines.push(Line::from(spans));
        }
    };
    if let Some(cmd) = &s.attach_cmd {
        command("attach", cmd, "a");
    }
    let resume = display_resume(&s.cwd, &s.sid, state.home_dir.as_deref());
    command("resume", &resume, "y");
    lines.push(Line::from(vec![
        label("logbook"),
        Span::styled(
            format!(
                "entry when it ends or sits idle {}",
                age((state.logbook_after * 60) as i64)
            ),
            sty(tokens::color::TEXT_MUTED, None, mode),
        ),
    ]));
    lines
}
