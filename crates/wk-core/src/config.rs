use std::path::Path;

/// `key=value` settings, read the way `conf` in `scripts/lib.sh` reads them.
#[derive(Debug, Default, Clone)]
pub struct Config {
    entries: Vec<(String, String)>,
}

impl Config {
    /// Reads `<root>/config`; a missing or unreadable file gives an empty Config.
    pub fn load(root: &Path) -> Config {
        match std::fs::read(root.join("config")) {
            Ok(b) => Config::parse(&String::from_utf8_lossy(&b)),
            Err(_) => Config::default(),
        }
    }

    pub fn parse(text: &str) -> Config {
        let mut entries = Vec::new();
        for line in text.split('\n') {
            let line = line.trim_start_matches(is_space);
            let Some(eq) = line.find('=') else { continue };
            let key = line[..eq].trim_end_matches(is_space);
            if key.is_empty() || key.contains(is_space) {
                continue;
            }
            let value = line[eq + 1..].trim_start_matches(is_space);
            let value = match value.find('#') {
                Some(i) => value[..i].trim_end_matches(is_space),
                None => value,
            };
            let value: String = value
                .chars()
                .filter(|c| !matches!(c, '"' | '\'' | ' ' | '\r'))
                .collect();
            entries.push((key.to_string(), value));
        }
        Config { entries }
    }

    /// Last matching line wins; `None` when unset or empty.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
            .filter(|v| !v.is_empty())
    }

    /// A whole number, else `default`.
    pub fn num(&self, key: &str, default: u64) -> u64 {
        match self.get(key) {
            Some(v) if v.bytes().all(|b| b.is_ascii_digit()) => v.parse().unwrap_or(default),
            _ => default,
        }
    }
}

/// `[[:space:]]` in the C locale, as bash `conf` reads it (no Unicode spaces).
pub(crate) fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_like_bash_conf() {
        let c = Config::parse("enforce_footer = 1\nquiet_hours=22-8 # night\nnotify=\"desktop,slack\"\r\n  notify_after=5\nnotify_after=7\nodd=a b\nempty=\nhash=a#b\n");
        assert_eq!(c.get("hash"), Some("a"));
        assert_eq!(c.get("enforce_footer"), Some("1"));
        assert_eq!(c.get("quiet_hours"), Some("22-8"));
        assert_eq!(c.get("notify"), Some("desktop,slack"));
        assert_eq!(c.get("notify_after"), Some("7"));
        assert_eq!(c.get("odd"), Some("ab"));
        assert_eq!(c.get("empty"), None);
        assert_eq!(c.num("stale_minutes", 15), 15);
        assert_eq!(
            Config::parse("stale_minutes=1x").num("stale_minutes", 15),
            15
        );
    }

    #[test]
    fn missing_file_is_empty() {
        let d = crate::testutil::tempdir();
        let c = Config::load(d.path());
        assert_eq!(c.get("notify"), None);
        assert_eq!(c.num("stale_minutes", 15), 15);
        std::fs::write(d.path().join("config"), "notify=slack\nstale_minutes=3\n").unwrap();
        let c = Config::load(d.path());
        assert_eq!(c.get("notify"), Some("slack"));
        assert_eq!(c.num("stale_minutes", 15), 3);
    }

    #[test]
    fn tabs_like_bash() {
        let c = Config::parse("a=x\t# c\nb=x\ty\n\tc\t=\tz\nf=1\t\n");
        assert_eq!(c.get("a"), Some("x"));
        assert_eq!(c.get("b"), Some("x\ty"));
        assert_eq!(c.get("c"), Some("z"));
        assert_eq!(c.get("f"), Some("1\t"));
    }
}
