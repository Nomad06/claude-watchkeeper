//! Terminal colors and glyphs from `docs/design/tokens.json`.

use crate::sessions::State;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub hex: &'static str,
    pub ansi256: u8,
}

pub const NEEDS_YOU: Color = Color {
    hex: "#F2B544",
    ansi256: 215,
};
pub const BLOCKED: Color = Color {
    hex: "#F27A6D",
    ansi256: 209,
};
pub const DONE: Color = Color {
    hex: "#95D08E",
    ansi256: 114,
};
pub const IDLE: Color = Color {
    hex: "#A39B88",
    ansi256: 246,
};
pub const WORKING: Color = Color {
    hex: "#6CC6D9",
    ansi256: 80,
};
pub const STALE: Color = Color {
    hex: "#E0884A",
    ansi256: 173,
};
pub const TEXT_DIM: Color = Color {
    hex: "#8F8775",
    ansi256: 102,
};

pub const STALE_GLYPH: &str = "~";
pub const ARROW: &str = "→";

pub fn glyph(s: State) -> &'static str {
    match s {
        State::NeedsYou => "▲",
        State::Blocked => "■",
        State::Done => "✓",
        State::Idle => "○",
        State::Working => "●",
    }
}

/// The color of a state's glyph.
pub fn color(s: State) -> Color {
    match s {
        State::NeedsYou => NEEDS_YOU,
        State::Blocked => BLOCKED,
        State::Done => DONE,
        State::Idle => IDLE,
        State::Working => WORKING,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn style_matches_tokens() {
        let t: Value =
            serde_json::from_str(include_str!("../../../docs/design/tokens.json")).unwrap();
        let c = &t["terminal"]["color"];
        for (name, got) in [
            ("needs_you", NEEDS_YOU),
            ("blocked", BLOCKED),
            ("done", DONE),
            ("idle", IDLE),
            ("working", WORKING),
            ("stale", STALE),
            ("text_dim", TEXT_DIM),
        ] {
            assert_eq!(c[name]["hex"], got.hex, "{name}");
            assert_eq!(c[name]["ansi256"], got.ansi256, "{name}");
        }
        for (name, s, want) in [
            ("needs_you", State::NeedsYou, NEEDS_YOU),
            ("blocked", State::Blocked, BLOCKED),
            ("done", State::Done, DONE),
            ("idle", State::Idle, IDLE),
            ("working", State::Working, WORKING),
        ] {
            assert_eq!(t["states"][name]["glyph"], glyph(s), "{name}");
            assert_eq!(color(s), want, "{name}");
        }
        assert_eq!(t["states"]["stale"]["glyph"], STALE_GLYPH);
        assert_eq!(t["terminal"]["glyph"]["arrow"], ARROW);
    }
}
