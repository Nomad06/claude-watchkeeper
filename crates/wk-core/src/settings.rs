//! The twelve settings: defaults, what each accepts, how a value reads, and
//! how a `set` edits the config text in place. The scripts read the same
//! file, so a value is only ever written in a form they read the same way.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    Minutes,
    MinutesList,
    Bool,
    Count,
    Days,
    OneOf(&'static [&'static str]),
    Channels,
    QuietHours,
}

#[derive(Debug, Clone, Copy)]
pub struct Setting {
    pub key: &'static str,
    pub default: &'static str,
    pub group: &'static str,
    pub rule: Rule,
}

const fn s(key: &'static str, default: &'static str, group: &'static str, rule: Rule) -> Setting {
    Setting {
        key,
        default,
        group,
        rule,
    }
}

/// In the order of the settings screen.
pub static ALL: [Setting; 12] = [
    s("stale_minutes", "15", "watch", Rule::Minutes),
    s("enforce_footer", "0", "watch", Rule::Bool),
    s("notify", "desktop", "signals", Rule::Channels),
    s("notify_after", "10", "signals", Rule::Minutes),
    s("notify_repeat", "30,90", "signals", Rule::MinutesList),
    s("notify_done", "0", "signals", Rule::Bool),
    s(
        "notify_detail",
        "mission",
        "signals",
        Rule::OneOf(&["mission", "minimal"]),
    ),
    s("notify_daily_max", "20", "signals", Rule::Count),
    s("quiet_hours", "", "signals", Rule::QuietHours),
    s("logbook_after", "60", "logbook", Rule::Minutes),
    s("logbook_days", "30", "logbook", Rule::Days),
    s(
        "logbook_summary",
        "basic",
        "logbook",
        Rule::OneOf(&["basic", "ai"]),
    ),
];

pub fn find(key: &str) -> Option<&'static Setting> {
    ALL.iter().find(|s| s.key == key)
}

const NO_QUIET: &str = "no quiet hours (e.g. 22-8)";

/// The `H-H` the way `dispatch.sh` reads it: two runs of digits, `from` not `to`.
fn quiet_window(value: &str) -> Option<(u32, u32)> {
    let (a, b) = value.split_once('-')?;
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    if !(digits(a) && digits(b)) {
        return None;
    }
    let (from, to) = (a.parse().ok()?, b.parse().ok()?);
    (from != to).then_some((from, to))
}

/// What the setting does at `value`, as the bash scripts read it.
pub fn describe(s: &Setting, value: &str) -> String {
    match s.key {
        "stale_minutes" => "mark a session stale after this many minutes".into(),
        "enforce_footer" => "1 = if Claude forgets the status line, ask once".into(),
        "notify" => "desktop, slack, desktop,slack or none".into(),
        "notify_after" => "minutes a session waits before the first ping".into(),
        "notify_repeat" => "reminders, minutes since it started waiting".into(),
        "notify_done" => "1 = also ping when a session finishes".into(),
        "notify_detail" => "mission, or minimal = folder only".into(),
        "notify_daily_max" => "at most this many pings a day".into(),
        "quiet_hours" => match quiet_window(value) {
            Some((from, to)) => format!("no pings from {from:02}:00 to {to:02}:00"),
            None => NO_QUIET.into(),
        },
        "logbook_after" => "idle minutes before an open session gets an entry".into(),
        "logbook_days" => "days to keep the logbook".into(),
        "logbook_summary" if value == "ai" => {
            "Haiku writes a 4-line summary (uses your plan)".into()
        }
        "logbook_summary" => "mission and next step only".into(),
        _ => String::new(),
    }
}

fn whole(v: &str) -> bool {
    !v.is_empty() && v.len() <= 9 && v.bytes().all(|b| b.is_ascii_digit())
}

/// Without leading zeros: bash arithmetic reads `015` as octal.
fn plain(v: &str) -> &str {
    let t = v.trim_start_matches('0');
    if t.is_empty() {
        "0"
    } else {
        t
    }
}

fn hour(v: &str) -> Option<u32> {
    if v.is_empty() || v.len() > 2 || !v.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    v.parse().ok().filter(|h| *h <= 24)
}

fn quiet(v: &str) -> Option<String> {
    let (a, b) = v.split_once('-')?;
    let hours = |t: &str| hour(t.strip_suffix(":00").unwrap_or(t));
    let colons = a.ends_with(":00") && b.ends_with(":00");
    let plain_form = !a.contains(':') && !b.contains(':');
    if !(colons || plain_form) {
        return None;
    }
    Some(format!("{}-{}", hours(a)?, hours(b)?))
}

/// `Ok` is the value to store; `Err` is what to tell the user.
pub fn validate(key: &str, value: &str) -> Result<String, String> {
    let st = find(key).ok_or_else(|| format!("unknown setting: {key}"))?;
    if !value
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b":,+._-".contains(&b))
    {
        return Err("Use letters, digits and , : + . _ - only (no spaces or #)".into());
    }
    if value.is_empty() {
        return Ok(String::new());
    }
    let number = |msg: &str| {
        if whole(value) {
            Ok(plain(value).to_string())
        } else {
            Err(msg.to_string())
        }
    };
    match st.rule {
        Rule::Minutes => number("Use a whole number of minutes"),
        Rule::Count => number("Use a whole number"),
        Rule::Days => number("Use a whole number of days"),
        Rule::MinutesList => {
            if value.split(',').all(whole) {
                let parts: Vec<&str> = value.split(',').map(plain).collect();
                Ok(parts.join(","))
            } else {
                Err("Use whole numbers of minutes, separated by commas".into())
            }
        }
        Rule::Bool => match value {
            "0" | "1" => Ok(value.into()),
            _ => Err("Use 0 or 1".into()),
        },
        Rule::OneOf(options) => {
            if options.contains(&value) {
                Ok(value.into())
            } else {
                Err(format!("Use {}", options.join(" or ")))
            }
        }
        Rule::Channels => {
            let ok = value == "none"
                || value
                    .split(',')
                    .all(|c| matches!(c, "desktop" | "macos" | "slack"));
            if ok {
                Ok(value.into())
            } else {
                Err("Use desktop, slack, desktop,slack or none".into())
            }
        }
        Rule::QuietHours => {
            quiet(value).ok_or_else(|| "Use whole hours, like 22-8 or 22:00-08:00".to_string())
        }
    }
}

/// Does `line` hold `key=` the way `conf` finds it (`^[[:space:]]*KEY[[:space:]]*=`)?
/// Returns the text after the `=`.
fn after_key<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let rest = line.trim_start_matches(char::is_whitespace);
    let rest = rest.strip_prefix(key)?;
    let rest = rest.trim_start_matches(char::is_whitespace);
    rest.strip_prefix('=')
}

/// `text` with `key` set to `value` (already validated): the key's last line
/// is rewritten in place, keeping its indent and its comment; with no such line
/// one is appended. Everything else is untouched, line endings included.
pub fn set_in_text(text: &str, key: &str, value: &str) -> String {
    let segments: Vec<&str> = text.split('\n').collect();
    // The last segment is what follows the final newline (empty for a file that ends in one).
    let last_match = segments
        .iter()
        .rposition(|seg| after_key(seg.strip_suffix('\r').unwrap_or(seg), key).is_some());
    if let Some(i) = last_match {
        let seg = segments[i];
        let (body, ending) = match seg.strip_suffix('\r') {
            Some(b) => (b, "\r"),
            None => (seg, ""),
        };
        let indent_len = body.len() - body.trim_start_matches(char::is_whitespace).len();
        let after = after_key(body, key).unwrap_or("");
        let after = after.trim_start_matches(char::is_whitespace);
        let tail = match after.find('#') {
            Some(h) => &after[after[..h].trim_end_matches(char::is_whitespace).len()..],
            None => "",
        };
        let line = format!("{}{key}={value}{tail}{ending}", &body[..indent_len]);
        let mut out = String::with_capacity(text.len() + value.len());
        for (n, s) in segments.iter().enumerate() {
            if n > 0 {
                out.push('\n');
            }
            out.push_str(if n == i { &line } else { s });
        }
        return out;
    }
    let crlf = text.find('\n').is_some_and(|n| text[..n].ends_with('\r'));
    let eol = if crlf { "\r\n" } else { "\n" };
    let mut out = text.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push_str(eol);
    }
    out.push_str(&format!("{key}={value}{eol}"));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(text: &str, key: &str, value: &str) -> String {
        set_in_text(text, key, &validate(key, value).unwrap())
    }

    #[test]
    fn set_keeps_comments_order_unknown_keys() {
        let t = "# my settings\nstale_minutes = 20  # mine\nfoo=bar\nnotify=desktop\n";
        assert_eq!(
            set(t, "notify", "slack"),
            "# my settings\nstale_minutes = 20  # mine\nfoo=bar\nnotify=slack\n"
        );
        assert_eq!(
            set(t, "stale_minutes", "30"),
            "# my settings\nstale_minutes=30  # mine\nfoo=bar\nnotify=desktop\n"
        );
    }

    #[test]
    fn set_replaces_last_duplicate() {
        assert_eq!(
            set("notify=desktop\nnotify=slack\n", "notify", "none"),
            "notify=desktop\nnotify=none\n"
        );
    }

    #[test]
    fn set_appends_and_keeps_crlf() {
        assert_eq!(
            set("a=1\r\n", "notify_done", "1"),
            "a=1\r\nnotify_done=1\r\n"
        );
        assert_eq!(set("a=1", "notify_done", "1"), "a=1\nnotify_done=1\n");
        assert_eq!(set("", "notify_done", "1"), "notify_done=1\n");
    }

    #[test]
    fn set_in_place_keeps_crlf() {
        assert_eq!(
            set("notify=desktop\r\n", "notify", "slack"),
            "notify=slack\r\n"
        );
        assert_eq!(
            set("a=1\r\n\tnotify = \"x\"\t# c\r\nb=2\r\n", "notify", "slack"),
            "a=1\r\n\tnotify=slack\t# c\r\nb=2\r\n"
        );
        // An unterminated last line keeps having none.
        assert_eq!(set("notify=x", "notify", "none"), "notify=none");
    }

    #[test]
    fn set_does_not_touch_other_keys_with_the_same_prefix() {
        assert_eq!(
            set("notify_after=5\n", "notify", "slack"),
            "notify_after=5\nnotify=slack\n"
        );
    }

    #[test]
    fn set_refuses() {
        let chars = "Use letters, digits and , : + . _ - only (no spaces or #)";
        let min = "Use a whole number of minutes";
        for (v, msg) in [
            ("a b", chars),
            ("a#b", chars),
            ("\"5\"", chars),
            ("5\n", chars),
            ("5\t", chars),
            ("1x", min),
            ("-5", min),
            ("1234567890", min),
        ] {
            assert_eq!(validate("stale_minutes", v), Err(msg.to_string()), "{v:?}");
        }
        let ch = "Use desktop, slack, desktop,slack or none";
        for v in ["both", "none,slack", "email", "desktop,", "slack,none"] {
            assert_eq!(validate("notify", v), Err(ch.to_string()), "{v:?}");
        }
        assert_eq!(
            validate("notify_done", "yes"),
            Err("Use 0 or 1".to_string())
        );
        assert_eq!(
            validate("notify_detail", "full"),
            Err("Use mission or minimal".to_string())
        );
        assert_eq!(
            validate("notify_repeat", "30,,90"),
            Err("Use whole numbers of minutes, separated by commas".to_string())
        );
        let q = "Use whole hours, like 22-8 or 22:00-08:00";
        for v in ["22:30-08:00", "22", "25-8", "22:00-8", "a-b"] {
            assert_eq!(validate("quiet_hours", v), Err(q.to_string()), "{v:?}");
        }
        assert_eq!(
            validate("nope", "1"),
            Err("unknown setting: nope".to_string())
        );
    }

    #[test]
    fn set_accepts_what_bash_reads() {
        for (k, v) in [
            ("stale_minutes", "0"),
            ("notify", "macos"),
            ("notify", "slack,desktop"),
            ("notify", "desktop,desktop"),
            ("notify_repeat", "90,30,30"),
            ("quiet_hours", "8-8"),
        ] {
            assert_eq!(validate(k, v), Ok(v.to_string()), "{k}={v}");
        }
        for st in &ALL {
            assert_eq!(validate(st.key, ""), Ok(String::new()), "{}", st.key);
        }
    }

    #[test]
    fn quiet_hours_normalized() {
        assert_eq!(validate("quiet_hours", "22:00-08:00"), Ok("22-8".into()));
        assert_eq!(validate("quiet_hours", "22-08"), Ok("22-8".into()));
        assert_eq!(validate("quiet_hours", "22-8"), Ok("22-8".into()));
        assert_eq!(validate("quiet_hours", "0-24"), Ok("0-24".into()));
        assert_eq!(validate("notify_after", "015"), Ok("15".into()));
        assert_eq!(validate("notify_after", "000"), Ok("0".into()));
        assert_eq!(validate("notify_repeat", "030,090"), Ok("30,90".into()));
    }

    #[test]
    fn describe_depends_on_value() {
        let d = |k: &str, v: &str| describe(find(k).unwrap(), v);
        assert_eq!(d("quiet_hours", "22-8"), "no pings from 22:00 to 08:00");
        assert_eq!(d("quiet_hours", "0-7"), "no pings from 00:00 to 07:00");
        assert_eq!(d("quiet_hours", ""), NO_QUIET);
        assert_eq!(d("quiet_hours", "8-8"), NO_QUIET);
        assert_eq!(d("quiet_hours", "22:00-08:00"), NO_QUIET);
        assert_eq!(
            d("logbook_summary", "ai"),
            "Haiku writes a 4-line summary (uses your plan)"
        );
        assert_eq!(d("logbook_summary", "basic"), "mission and next step only");
        assert_eq!(d("logbook_summary", "other"), "mission and next step only");
        assert_eq!(
            d("notify", "macos"),
            "desktop, slack, desktop,slack or none"
        );
    }

    #[test]
    fn every_default_validates() {
        for st in &ALL {
            assert_eq!(validate(st.key, st.default), Ok(st.default.to_string()));
        }
    }
}
