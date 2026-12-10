//! The fifteen settings: defaults, what each accepts, how a value reads, and
//! how a `set` edits the config text in place. The scripts read the same
//! file, so a value is only ever written in a form they read the same way.

use crate::config::is_space;
use crate::copy;
use crate::steps;
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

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
    Triggers,
    Steps,
    Weekdays,
    Sound,
    Digest,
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
pub static ALL: [Setting; 19] = [
    s("stale_minutes", "15", "watch", Rule::Minutes),
    s("enforce_footer", "0", "watch", Rule::Bool),
    s("notify", "desktop", "signals", Rule::Channels),
    s(
        "notify_on",
        "question,permission,blocked",
        "signals",
        Rule::Triggers,
    ),
    s("notify_after", "10", "signals", Rule::Minutes),
    s("notify_repeat", "30,90", "signals", Rule::MinutesList),
    s("notify_steps", "", "signals", Rule::Steps),
    s("notify_done", "0", "signals", Rule::Bool),
    s(
        "notify_detail",
        "mission",
        "signals",
        Rule::OneOf(&["mission", "minimal"]),
    ),
    s("notify_daily_max", "20", "signals", Rule::Count),
    s("quiet_hours", "", "signals", Rule::QuietHours),
    s("quiet_all_day", "", "signals", Rule::Weekdays),
    s("notify_sound", "Glass", "signals", Rule::Sound),
    s(
        "native_notifications",
        "auto",
        "signals",
        Rule::OneOf(&["auto", "off"]),
    ),
    s(
        "slack_mode",
        "webhook",
        "signals",
        Rule::OneOf(&["webhook", "app"]),
    ),
    s("logbook_after", "60", "logbook", Rule::Minutes),
    s("logbook_days", "30", "logbook", Rule::Days),
    s(
        "logbook_summary",
        "basic",
        "logbook",
        Rule::OneOf(&["basic", "ai"]),
    ),
    s("digest", "off", "logbook", Rule::Digest),
];

pub fn find(key: &str) -> Option<&'static Setting> {
    ALL.iter().find(|s| s.key == key)
}

const NO_QUIET: &str = "no quiet hours (e.g. 22-8)";

/// `H-H` or `HH:00-HH:00`, hours 0-24 (`0-24` is all day, as `dispatch.sh` reads
/// it); `None` when `from` is `to` (never quiet).
pub fn parse_quiet(v: &str) -> Option<(u32, u32)> {
    quiet_pair(v).filter(|(from, to)| from != to)
}

/// The two hours of `H-H` or `HH:00-HH:00`; equal hours are valid (never quiet).
fn quiet_pair(v: &str) -> Option<(u32, u32)> {
    let (a, b) = v.split_once('-')?;
    let colons = a.ends_with(":00") && b.ends_with(":00");
    let plain_form = !a.contains(':') && !b.contains(':');
    if !(colons || plain_form) {
        return None;
    }
    let hours = |t: &str| hour(t.strip_suffix(":00").unwrap_or(t));
    Some((hours(a)?, hours(b)?))
}

/// A comma list of `mon`...`sun`; index 0 is Sunday. `None` when any part is invalid.
pub fn parse_weekdays(v: &str) -> Option<[bool; 7]> {
    const DAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
    let mut out = [false; 7];
    for part in v.split(',') {
        out[DAYS.iter().position(|d| *d == part)?] = true;
    }
    Some(out)
}

/// `HH:MM` (24-hour, `HH <= 23`, `MM <= 59`). `"off"` and invalid values give `None`.
pub fn parse_digest(v: &str) -> Option<(u32, u32)> {
    let (hh, mm) = v.split_once(':')?;
    if hh.is_empty()
        || hh.len() > 2
        || mm.len() != 2
        || !hh.bytes().all(|b| b.is_ascii_digit())
        || !mm.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let h: u32 = hh.parse().ok().filter(|h| *h <= 23)?;
    let m: u32 = mm.parse().ok().filter(|m| *m <= 59)?;
    Some((h, m))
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
        "notify_on" => copy::NOTIFY_ON_DESCRIPTION.into(),
        "notify_steps" if value.is_empty() => copy::NOTIFY_STEPS_UNSET.into(),
        "notify_steps" => copy::NOTIFY_STEPS_SET.into(),
        "quiet_all_day" if parse_weekdays(value).is_some() => {
            copy::quiet_all_day_set(&value.split(',').collect::<Vec<_>>().join(", "))
        }
        "quiet_all_day" => copy::QUIET_ALL_DAY_UNSET.into(),
        "quiet_hours" => match parse_quiet(value) {
            Some((from, to)) => format!("no pings from {from:02}:00 to {to:02}:00"),
            None => NO_QUIET.into(),
        },
        "notify_sound" => copy::NOTIFY_SOUND_DESCRIPTION.into(),
        "native_notifications" => copy::NATIVE_NOTIFICATIONS_DESCRIPTION.into(),
        "slack_mode" => copy::SLACK_MODE_DESCRIPTION.into(),
        "logbook_after" => "idle minutes before an open session gets an entry".into(),
        "logbook_days" => "days to keep the logbook".into(),
        "logbook_summary" if value == "ai" => {
            "Haiku writes a 4-line summary (uses your plan)".into()
        }
        "logbook_summary" => "mission and next step only".into(),
        "digest" => match parse_digest(value) {
            Some((h, m)) => copy::digest_set(&format!("{h:02}:{m:02}")),
            None => copy::DIGEST_DESCRIPTION_OFF.into(),
        },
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
        Rule::QuietHours => quiet_pair(value)
            .map(|(from, to)| format!("{from}-{to}"))
            .ok_or_else(|| copy::QUIET_HOURS_REFUSED.to_string()),
        Rule::Triggers => {
            if value
                .split(',')
                .all(|t| matches!(t, "question" | "permission" | "blocked"))
            {
                Ok(value.into())
            } else {
                Err(copy::NOTIFY_ON_REFUSED.into())
            }
        }
        Rule::Steps => {
            if steps::parse_steps(value).is_none() {
                return Err(copy::NOTIFY_STEPS_REFUSED.into());
            }
            // Minutes without leading zeros; the channels as given.
            let parts: Vec<String> = value
                .split(',')
                .filter_map(|p| p.split_once(':'))
                .map(|(m, chs)| format!("{}:{chs}", plain(m)))
                .collect();
            Ok(parts.join(","))
        }
        Rule::Weekdays => {
            if parse_weekdays(value).is_some() {
                Ok(value.into())
            } else {
                Err(copy::QUIET_ALL_DAY_REFUSED.into())
            }
        }
        Rule::Sound => {
            let valid = value.len() <= 32
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
            if valid {
                Ok(value.into())
            } else {
                Err(copy::NOTIFY_SOUND_REFUSED.into())
            }
        }
        Rule::Digest => {
            if value == "off" {
                Ok("off".into())
            } else if let Some((h, m)) = parse_digest(value) {
                Ok(format!("{h:02}:{m:02}"))
            } else {
                Err(copy::DIGEST_REFUSED.into())
            }
        }
    }
}

/// Does `line` hold `key=` the way `conf` finds it (`^[[:space:]]*KEY[[:space:]]*=`)?
/// Returns the text after the `=`.
fn after_key<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let rest = line.trim_start_matches(is_space);
    let rest = rest.strip_prefix(key)?;
    let rest = rest.trim_start_matches(is_space);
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
        let indent_len = body.len() - body.trim_start_matches(is_space).len();
        let after = after_key(body, key).unwrap_or("");
        let after = after.trim_start_matches(is_space);
        let tail = match after.find('#') {
            Some(h) => &after[after[..h].trim_end_matches(is_space).len()..],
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

/// Sets `key` in `<root>/config` the way `watchkeeper config set` does:
/// validate, then edit in place under the config lock. `Ok` is the stored value.
pub fn write(root: &Path, key: &str, value: &str) -> Result<String, String> {
    let stored = validate(key, value)?;
    edit_file(root, "config", |text| Ok(set_in_text(text, key, &stored)))?;
    Ok(stored)
}

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Rewrites `<root>/<name>` while holding an exclusive lock on
/// `<root>/state/<name>.lock` (mode 0600): read, `edit`, then write a temp file
/// in the same folder with the old file's mode and rename it over the file.
/// A missing file reads as empty. `Err` is what to tell the user.
pub fn edit_file(
    root: &Path,
    name: &str,
    edit: impl FnOnce(&str) -> Result<String, String>,
) -> Result<(), String> {
    let cant_write = |e: std::io::Error| format!("Can't write the {name} file: {e}");
    let state = root.join("state");
    std::fs::create_dir_all(&state).map_err(cant_write)?;
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(state.join(format!("{name}.lock")))
        .map_err(cant_write)?;
    flock(&lock)?;
    let path = root.join(name);
    let text = match std::fs::read(&path) {
        Ok(b) => String::from_utf8(b)
            .map_err(|_| format!("The {name} file is not text; left as it is"))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("Can't read the {name} file: {e}")),
    };
    let next = edit(&text)?;
    // The lock goes when `lock` is dropped, after the rename.
    replace(&path, name, &next).map_err(cant_write)
}

fn flock(f: &std::fs::File) -> Result<(), String> {
    loop {
        // SAFETY: a valid open descriptor; flock has no memory effects.
        if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX) } == 0 {
            return Ok(());
        }
        let e = std::io::Error::last_os_error();
        if e.kind() != std::io::ErrorKind::Interrupted {
            return Err(format!("Can't lock the settings: {e}"));
        }
    }
}

/// `<name>.<pid>.<n>` next to the file, with the old file's mode, then a rename.
fn replace(path: &Path, name: &str, text: &str) -> std::io::Result<()> {
    // A file that is a link keeps being a link: write where it points.
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mode = std::fs::metadata(&target)
        .map(|m| m.permissions().mode() & 0o7777)
        .ok();
    let n = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = target.with_file_name(format!("{name}.{}.{n}", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let written = (|| {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode.unwrap_or(0o644))
            .open(&tmp)?;
        f.write_all(text.as_bytes())?;
        if let Some(m) = mode {
            f.set_permissions(std::fs::Permissions::from_mode(m))?;
        }
        f.sync_all()?;
        std::fs::rename(&tmp, &target)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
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
        let q = copy::QUIET_HOURS_REFUSED;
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
    fn m2_keys_validate() {
        assert_eq!(
            validate("notify_on", "blocked,question,question"),
            Ok("blocked,question,question".into())
        );
        assert_eq!(
            validate("notify_steps", "010:desktop"),
            Ok("10:desktop".into())
        );
        assert_eq!(
            validate("notify_steps", "10:desktop,30:desktop+slack+focus"),
            Ok("10:desktop,30:desktop+slack+focus".into())
        );
        assert_eq!(validate("quiet_all_day", "sat,sun"), Ok("sat,sun".into()));
        let on = "Use question, permission or blocked, separated by commas";
        assert_eq!(validate("notify_on", "email"), Err(on.to_string()));
        let st = "Use steps like 10:desktop,30:desktop+slack";
        for v in [
            "10:email",
            "10:focus",
            "10:desktop,10:slack",
            "10:desktop,010:slack",
            "x:desktop",
            "10",
            "10:",
            ",10:desktop",
        ] {
            assert_eq!(validate("notify_steps", v), Err(st.to_string()), "{v:?}");
        }
        assert_eq!(
            validate("quiet_all_day", "weekend"),
            Err("Use days like sat,sun".to_string())
        );
    }

    #[test]
    fn m2_keys_describe() {
        let d = |k: &str, v: &str| describe(find(k).unwrap(), v);
        assert_eq!(
            d("notify_on", ""),
            "what pings: question, permission, blocked"
        );
        assert_eq!(
            d("notify_on", "blocked"),
            "what pings: question, permission, blocked"
        );
        assert_eq!(
            d("notify_steps", ""),
            "built from notify_after and notify_repeat"
        );
        assert_eq!(
            d("notify_steps", "10:desktop"),
            "minutes:channels for each ping"
        );
        assert_eq!(d("quiet_all_day", ""), "no quiet days (e.g. sat,sun)");
        assert_eq!(
            d("quiet_all_day", "sat,sun"),
            "no pings all day on sat, sun"
        );
    }

    #[test]
    fn describe_quiet_hours_both_forms() {
        let d = |v: &str| describe(find("quiet_hours").unwrap(), v);
        assert_eq!(d("22-8"), "no pings from 22:00 to 08:00");
        assert_eq!(d("22:00-08:00"), "no pings from 22:00 to 08:00");
        assert!(validate("quiet_hours", "22:30-8").is_err());
        assert_eq!(parse_quiet("22:30-8"), None);
        assert_eq!(parse_quiet("22-8"), Some((22, 8)));
        assert_eq!(parse_quiet("8-8"), None);
        assert_eq!(validate("quiet_hours", "8-8"), Ok("8-8".into()));
        assert_eq!(
            validate("quiet_hours", "22:00-8"),
            Err(copy::QUIET_HOURS_REFUSED.into())
        );
    }

    #[test]
    fn parse_weekdays_table() {
        let w = parse_weekdays("sat,sun").unwrap();
        assert_eq!(w, [true, false, false, false, false, false, true]);
        let w = parse_weekdays("mon,mon").unwrap();
        assert_eq!(w, [false, true, false, false, false, false, false]);
        assert_eq!(parse_weekdays("weekend"), None);
        assert_eq!(parse_weekdays(""), None);
    }

    #[test]
    fn non_ascii_space_reads_and_writes_alike() {
        // bash `conf` does not treat U+00A0 as a space: the key is not `notify`.
        let t = "\u{a0}notify=slack\nnotify\u{a0}=slack\n";
        assert_eq!(crate::config::Config::parse(t).get("notify"), None);
        assert_eq!(
            set_in_text(t, "notify", "none"),
            format!("{t}notify=none\n")
        );
    }

    fn names(dir: &std::path::Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().into_string().unwrap())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn write_validates_then_edits_in_place() {
        use std::os::unix::fs::PermissionsExt;
        let d = crate::testutil::tempdir();
        let path = d.path().join("config");
        std::fs::write(&path, "# mine\nnotify=desktop\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(
            write(d.path(), "stale_minutes", "5 6"),
            Err("Use letters, digits and , : + . _ - only (no spaces or #)".into())
        );
        assert_eq!(
            write(d.path(), "nope", "1"),
            Err("unknown setting: nope".into())
        );
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "# mine\nnotify=desktop\n"
        );
        assert_eq!(write(d.path(), "notify_after", "015"), Ok("15".into()));
        assert_eq!(write(d.path(), "notify", "slack"), Ok("slack".into()));
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "# mine\nnotify=slack\nnotify_after=15\n"
        );
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600, "the file keeps its mode");
        assert_eq!(mode(&d.path().join("state/config.lock")), 0o600);
        assert_eq!(names(d.path()), ["config", "state"], "no temp file left");
        assert_eq!(names(&d.path().join("state")), ["config.lock"]);
    }

    #[test]
    fn write_creates_the_folder() {
        let d = crate::testutil::tempdir();
        let root = d.path().join("new");
        assert_eq!(write(&root, "notify_done", "1"), Ok("1".into()));
        assert_eq!(
            std::fs::read_to_string(root.join("config")).unwrap(),
            "notify_done=1\n"
        );
    }

    #[test]
    fn concurrent_writers_keep_both_keys() {
        for round in 0..40 {
            let d = crate::testutil::tempdir();
            let go = std::sync::Barrier::new(2);
            std::thread::scope(|s| {
                for (k, v) in [("notify_after", "5"), ("stale_minutes", "7")] {
                    let (go, root) = (&go, d.path());
                    s.spawn(move || {
                        go.wait();
                        write(root, k, v).unwrap();
                    });
                }
            });
            let cfg = crate::config::Config::load(d.path());
            assert_eq!(
                (cfg.get("notify_after"), cfg.get("stale_minutes")),
                (Some("5"), Some("7")),
                "round {round}"
            );
        }
    }

    #[test]
    fn every_default_validates() {
        for st in &ALL {
            assert_eq!(validate(st.key, st.default), Ok(st.default.to_string()));
        }
    }

    #[test]
    fn m5_notification_settings_validate() {
        assert_eq!(validate("notify_sound", "Glass"), Ok("Glass".into()));
        assert_eq!(validate("notify_sound", "none"), Ok("none".into()));
        assert_eq!(validate("notify_sound", "Ping_v2"), Ok("Ping_v2".into()));
        assert!(validate("notify_sound", "a/b").is_err());
        assert!(validate("notify_sound", "has space").is_err());
        for mode in ["auto", "off"] {
            assert_eq!(validate("native_notifications", mode), Ok(mode.to_string()));
        }
        // IMPLEMENTATION.md §2 Open 2 names `auto|off` only.
        for bad in ["on", "sometimes"] {
            assert_eq!(
                validate("native_notifications", bad),
                Err("Use auto or off".into())
            );
        }
    }

    #[test]
    fn m8_slack_app_settings_validate_and_describe() {
        assert_eq!(validate("slack_mode", "webhook"), Ok("webhook".into()));
        assert_eq!(validate("slack_mode", "app"), Ok("app".into()));
        assert_eq!(
            validate("slack_mode", "bot"),
            Err("Use webhook or app".into())
        );
        assert_eq!(validate("digest", "off"), Ok("off".into()));
        assert_eq!(validate("digest", "18:00"), Ok("18:00".into()));
        assert_eq!(validate("digest", "9:05"), Ok("09:05".into()));
        assert_eq!(validate("digest", "0:00"), Ok("00:00".into()));
        assert_eq!(validate("digest", "23:59"), Ok("23:59".into()));
        for bad in ["on", "24:00", "18:60", "18:0", "1800", "-1:00"] {
            assert_eq!(
                validate("digest", bad),
                Err(copy::DIGEST_REFUSED.into()),
                "{bad:?}"
            );
        }
        assert_eq!(
            describe(find("digest").unwrap(), "off"),
            copy::DIGEST_DESCRIPTION_OFF
        );
        assert_eq!(
            describe(find("digest").unwrap(), "18:00"),
            "daily Slack summary at 18:00"
        );
        assert_eq!(
            describe(find("slack_mode").unwrap(), "app"),
            copy::SLACK_MODE_DESCRIPTION
        );
    }
}
