//! Status footer parsing: ports the `clip` and `field` jq helpers and the
//! state parse from the bash hook.

/// Collapse whitespace runs to one space, trim, and cut to `n` chars
/// (ending in an ellipsis when cut). Counts chars, not bytes.
pub fn clip(s: &str, n: usize) -> String {
    let mut out = String::new();
    let mut in_ws = false;
    for c in s.chars() {
        if c.is_whitespace() {
            in_ws = true;
        } else {
            if in_ws && !out.is_empty() {
                out.push(' ');
            }
            in_ws = false;
            out.push(c);
        }
    }
    if out.chars().count() > n {
        let mut cut: String = out.chars().take(n.saturating_sub(1)).collect();
        cut.push('…');
        cut
    } else {
        out
    }
}

/// The last `⟦key: …⟧` in `msg`, clipped to 80 chars.
pub fn field(msg: &str, key: &str) -> Option<String> {
    let open = format!("⟦{key}:");
    let mut pos = 0;
    let mut last = None;
    while let Some(i) = msg[pos..].find(&open) {
        let start = pos + i;
        let body_start = start + open.len();
        match msg[body_start..].find('⟧') {
            Some(j) => {
                last = Some(&msg[body_start..body_start + j]);
                pos = body_start + j + '⟧'.len_utf8();
            }
            // No closing bracket anywhere after: no later match can exist.
            None => break,
        }
    }
    last.map(|raw| clip(raw, 80))
}

/// Normalized state from the last `⟦state: …⟧`; `None` when there is none.
pub fn state_of(msg: &str) -> Option<&'static str> {
    let s = field(msg, "state")?.to_ascii_lowercase();
    for known in ["done", "needs-you", "blocked", "working"] {
        if s.starts_with(known) {
            return Some(known);
        }
    }
    Some("unknown")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_collapses_and_cuts() {
        assert_eq!(
            clip("Fix the   login\nredirect bug", 60),
            "Fix the login redirect bug"
        );
        assert_eq!(clip(&"é".repeat(61), 60), format!("{}…", "é".repeat(59))); // counts chars, not bytes
    }

    #[test]
    fn last_footer_wins() {
        let m = "Done.\n\nExample in text: ⟦state: done⟧\n⟦mission: fix login redirect⟧ ⟦state: Needs-you (pick one)⟧ ⟦next: choose option A or B⟧";
        assert_eq!(state_of(m), Some("needs-you"));
        assert_eq!(field(m, "mission").as_deref(), Some("fix login redirect"));
        assert_eq!(field(m, "next").as_deref(), Some("choose option A or B"));
        assert_eq!(state_of("ok"), None);
        assert_eq!(state_of("⟦state: maybe⟧"), Some("unknown"));
    }

    #[test]
    fn empty_capture_is_some_empty() {
        assert_eq!(field("⟦state:⟧", "state").as_deref(), Some(""));
        assert_eq!(field("⟦mission: ⟧", "mission").as_deref(), Some(""));
        assert_eq!(state_of("⟦state:⟧"), Some("unknown"));
    }

    #[test]
    fn no_space_and_literal_key() {
        assert_eq!(state_of("⟦state:Done⟧"), Some("done"));
        assert_eq!(field("⟦ mission: x⟧", "mission"), None);
        assert_eq!(field("⟦mission: unclosed", "mission"), None);
    }

    #[test]
    fn unicode_whitespace_like_jq() {
        assert_eq!(state_of("⟦state:\u{a0}Done⟧"), Some("done"));
        assert_eq!(
            field("⟦mission: \u{a0} a \u{2003} b \u{3000}⟧", "mission").as_deref(),
            Some("a b")
        );
    }
}
