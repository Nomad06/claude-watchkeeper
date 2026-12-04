//! Text output of `status` and `next`: the shell pane of `tui/08`.

use wk_core::copy;
use wk_core::fmt;
use wk_core::sessions::{List, Session};
use wk_core::style::{self, Color};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Paint {
    Plain,
    Ansi256,
    TrueColor,
}

/// `NO_COLOR` (non-empty) wins; then `CLICOLOR_FORCE=1` or a tty; else plain.
pub fn paint(env: &dyn Fn(&str) -> Option<String>, stdout_is_tty: bool) -> Paint {
    if env("NO_COLOR").is_some_and(|v| !v.is_empty()) {
        return Paint::Plain;
    }
    if env("CLICOLOR_FORCE").as_deref() == Some("1") || stdout_is_tty {
        return match env("COLORTERM").as_deref() {
            Some("truecolor" | "24bit") => Paint::TrueColor,
            _ => Paint::Ansi256,
        };
    }
    Paint::Plain
}

fn color(p: Paint, c: Color, text: &str) -> String {
    let start = match p {
        Paint::Plain => return text.to_string(),
        Paint::Ansi256 => format!("\x1b[38;5;{}m", c.ansi256),
        Paint::TrueColor => {
            let n = |i: usize| u8::from_str_radix(&c.hex[i..i + 2], 16).unwrap_or(0);
            format!("\x1b[38;2;{};{};{}m", n(1), n(3), n(5))
        }
    };
    format!("{start}{text}\x1b[39m")
}

fn bold(p: Paint, text: &str) -> String {
    match p {
        Paint::Plain => text.to_string(),
        _ => format!("\x1b[1m{text}\x1b[22m"),
    }
}

/// `text` padded to `width` with the color around the text only.
fn cell(p: Paint, c: Option<Color>, text: &str, width: usize) -> String {
    let padded = fmt::pad(text, width);
    let core = padded.trim();
    match c {
        Some(c) if !core.is_empty() => {
            let lead = padded.len() - padded.trim_start().len();
            let tail = padded.len() - padded.trim_end().len();
            format!(
                "{}{}{}",
                &padded[..lead],
                color(p, c, core),
                &padded[padded.len() - tail..]
            )
        }
        _ => padded,
    }
}

fn folder(s: &Session) -> String {
    let f = fmt::clean(&s.folder);
    if f.chars().count() > 20 {
        let head: String = f.chars().take(19).collect();
        format!("{head}…")
    } else {
        f
    }
}

fn age_cell(s: &Session, now: i64) -> String {
    match s.since {
        None => String::new(),
        Some(t) => {
            let a = fmt::right(&fmt::age(now - t), 3);
            if s.stale {
                format!("{}{a}", style::STALE_GLYPH)
            } else {
                a
            }
        }
    }
}

pub fn status_lines(list: &List, now: i64, all: bool, p: Paint) -> Vec<String> {
    use wk_core::problems::Severity;
    let mut out: Vec<String> = Vec::new();
    for pr in list
        .problems
        .iter()
        .filter(|x| x.severity == Severity::Error)
    {
        let tail = pr.fix_command.as_deref().unwrap_or(&pr.detail);
        out.push(format!(
            "{} {} · {}",
            color(p, style::BLOCKED, "!"),
            fmt::clean(&pr.title),
            fmt::clean(tail)
        ));
    }
    let total = list.sessions.len();
    let shown = if all {
        total
    } else {
        let g1 = list
            .sessions
            .iter()
            .filter(|s| s.state.group() == 1)
            .count();
        g1.max(4).min(total)
    };
    let rows = &list.sessions[..shown];
    let cells: Vec<String> = rows.iter().map(|s| age_cell(s, now)).collect();
    let folders: Vec<String> = rows.iter().map(folder).collect();
    let w = cells
        .iter()
        .map(|c| c.chars().count())
        .max()
        .unwrap_or(0)
        .max(4);
    let f = folders.iter().map(|c| c.chars().count()).max().unwrap_or(0);
    for ((s, ac), fo) in rows.iter().zip(&cells).zip(&folders) {
        let age_color = if s.stale {
            Some(style::STALE)
        } else if s.state == wk_core::sessions::State::Working {
            Some(style::TEXT_DIM)
        } else {
            None
        };
        let perm = if s.reason == "permission" {
            format!("{} ", color(p, style::NEEDS_YOU, "permission?"))
        } else {
            String::new()
        };
        let line = format!(
            "{} {} {}  {}{}",
            color(p, style::color(s.state), style::glyph(s.state)),
            cell(p, age_color, ac, w),
            fmt::pad(fo, f),
            perm,
            fmt::clean(&s.mission)
        );
        out.push(line.trim_end().to_string());
    }
    if shown < total {
        let more = format!("… {} more · {}", total - shown, copy::STATUS_ALL_COMMAND);
        out.push(format!("  {}", color(p, style::TEXT_DIM, &more)));
    }
    if out.is_empty() {
        out.push(copy::NO_SESSIONS.to_string());
    }
    out
}

pub fn next_line(s: Option<&Session>, now: i64, p: Paint) -> String {
    let Some(s) = s else {
        return copy::NOTHING_NEEDS_YOU.to_string();
    };
    let mut line = format!("{} {}", style::ARROW, bold(p, &folder(s)));
    let mission = fmt::clean(&s.mission);
    if !mission.is_empty() {
        line.push_str(&format!(" · {mission}"));
    }
    if let Some(t) = s.since {
        let waited = format!("— waited {}", fmt::age(now - t));
        line.push(' ');
        line.push_str(&color(p, style::TEXT_DIM, &waited));
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |k| {
            pairs
                .iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v.to_string())
        }
    }

    #[test]
    fn paint_rules() {
        assert_eq!(paint(&env(&[]), false), Paint::Plain);
        assert_eq!(paint(&env(&[]), true), Paint::Ansi256);
        assert_eq!(paint(&env(&[("NO_COLOR", "1")]), true), Paint::Plain);
        assert_eq!(
            paint(&env(&[("NO_COLOR", ""), ("CLICOLOR_FORCE", "1")]), false),
            Paint::Ansi256
        );
        assert_eq!(
            paint(
                &env(&[("CLICOLOR_FORCE", "1"), ("COLORTERM", "truecolor")]),
                false
            ),
            Paint::TrueColor
        );
        assert_eq!(
            paint(&env(&[("COLORTERM", "24bit")]), true),
            Paint::TrueColor
        );
        assert_eq!(paint(&env(&[("CLICOLOR_FORCE", "0")]), false), Paint::Plain);
    }

    #[test]
    fn colors_wrap_only_the_text() {
        assert_eq!(
            color(Paint::TrueColor, style::BLOCKED, "x"),
            "\x1b[38;2;242;122;109mx\x1b[39m"
        );
        assert_eq!(
            cell(Paint::Ansi256, Some(style::STALE), "~41m", 6),
            "\x1b[38;5;173m~41m\x1b[39m  "
        );
        assert_eq!(
            cell(Paint::Ansi256, Some(style::TEXT_DIM), " 6m", 4),
            " \x1b[38;5;102m6m\x1b[39m "
        );
        assert_eq!(cell(Paint::Ansi256, Some(style::STALE), "", 4), "    ");
    }
}
