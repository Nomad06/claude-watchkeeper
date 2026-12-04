//! Text helpers for terminal output: durations, padding, and cleaning.

/// `12m`, `1h 5m`, `2h`. Under 60 minutes only minutes; negative is `0m`.
pub fn age(secs: i64) -> String {
    let m = secs.max(0) / 60;
    if m < 60 {
        format!("{m}m")
    } else if m % 60 == 0 {
        format!("{}h", m / 60)
    } else {
        format!("{}h {}m", m / 60, m % 60)
    }
}

/// Every control character (C0, DEL, C1) and bidi control becomes a space, so
/// text from a session can't move the cursor, set a title or reorder a line.
pub fn clean(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{0}'..='\u{1f}'
            | '\u{7f}'..='\u{9f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}' => ' ',
            c => c,
        })
        .collect()
}

/// Left-aligned to `width` characters.
pub fn pad(s: &str, width: usize) -> String {
    let n = s.chars().count();
    format!("{s}{}", " ".repeat(width.saturating_sub(n)))
}

/// Right-aligned to `width` characters.
pub fn right(s: &str, width: usize) -> String {
    let n = s.chars().count();
    format!("{}{s}", " ".repeat(width.saturating_sub(n)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn age_words() {
        for (secs, want) in [
            (0, "0m"),
            (59, "0m"),
            (720, "12m"),
            (3900, "1h 5m"),
            (7200, "2h"),
            (90180, "25h 3m"),
            (-5, "0m"),
        ] {
            assert_eq!(age(secs), want, "{secs}");
        }
    }

    #[test]
    fn clean_replaces_controls() {
        assert_eq!(clean("a\u{1b}[31mb\u{7}c\u{202e}d"), "a [31mb c d");
        assert_eq!(clean("x\u{7f}y\u{85}z\u{2066}w\u{2069}"), "x y z w ");
        assert_eq!(clean("plain é"), "plain é");
    }

    #[test]
    fn pad_and_right_count_chars() {
        assert_eq!(pad("é", 3), "é  ");
        assert_eq!(right("é", 3), "  é");
        assert_eq!(pad("long", 2), "long");
        assert_eq!(right("long", 2), "long");
    }
}
