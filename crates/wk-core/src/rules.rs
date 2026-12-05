//! Folder rules: `<root>/rules`, one `folder when [channels]` per line.

use crate::steps::Channel;
use serde_json::Value;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    Now,
    Never,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FolderRule {
    pub pattern: String,
    pub when: When,
    pub channels: Option<Vec<Channel>>,
}

fn channel_list(v: &str) -> Option<Vec<Channel>> {
    let mut out = Vec::new();
    for c in v.split(',') {
        out.push(match c {
            "desktop" => Channel::Desktop,
            "slack" => Channel::Slack,
            _ => return None,
        });
    }
    Some(out)
}

fn parse_line(line: &str) -> Option<FolderRule> {
    let body = line.split('#').next().unwrap_or("");
    let f: Vec<&str> = body.split_ascii_whitespace().collect();
    if !(2..=3).contains(&f.len()) {
        return None;
    }
    let when = match f[1] {
        "now" => When::Now,
        "never" => When::Never,
        _ => return None,
    };
    let channels = match f.get(2) {
        Some(c) => Some(channel_list(c)?),
        None => None,
    };
    Some(FolderRule {
        pattern: f[0].to_string(),
        when,
        channels,
    })
}

/// The rules in `text`, in order; a line that doesn't parse is skipped.
pub fn parse(text: &str) -> Vec<FolderRule> {
    text.lines().filter_map(parse_line).collect()
}

/// `<root>/rules`; missing or unreadable gives no rules.
pub fn load(root: &Path) -> Vec<FolderRule> {
    match std::fs::read(root.join("rules")) {
        Ok(b) => parse(&String::from_utf8_lossy(&b)),
        Err(_) => Vec::new(),
    }
}

/// `*` matches any run of characters, including none; the rest is literal and case-sensitive.
pub fn glob(pattern: &str, folder: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let s: Vec<char> = folder.chars().collect();
    let (mut pi, mut si) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while si < s.len() {
        if pi < p.len() && p[pi] == '*' {
            star = Some((pi, si));
            pi += 1;
        } else if pi < p.len() && p[pi] == s[si] {
            pi += 1;
            si += 1;
        } else if let Some((sp, ss)) = star {
            pi = sp + 1;
            si = ss + 1;
            star = Some((sp, ss + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|c| *c == '*')
}

/// The first rule that matches `folder`.
pub fn find<'a>(rules: &'a [FolderRule], folder: &str) -> Option<&'a FolderRule> {
    rules.iter().find(|r| glob(&r.pattern, folder))
}

/// A rule from `{folder, when, channels?}`; `Err` is what to tell the user.
pub fn from_json(v: &Value) -> Result<FolderRule, String> {
    let bad = || crate::copy::RULE_REFUSED.to_string();
    let pattern = v.get("folder").and_then(Value::as_str).ok_or_else(bad)?;
    if pattern.is_empty() || pattern.contains(|c: char| c.is_whitespace() || c == '#') {
        return Err(bad());
    }
    let when = match v.get("when").and_then(Value::as_str) {
        Some("now") => When::Now,
        Some("never") => When::Never,
        _ => return Err(bad()),
    };
    let channels = match v.get("channels") {
        None | Some(Value::Null) => None,
        Some(Value::Array(a)) if a.is_empty() => None,
        Some(Value::Array(a)) => {
            let mut chs = Vec::new();
            for c in a {
                chs.push(match c.as_str() {
                    Some("desktop") => Channel::Desktop,
                    Some("slack") => Channel::Slack,
                    _ => return Err(bad()),
                });
            }
            Some(chs)
        }
        Some(_) => return Err(bad()),
    };
    Ok(FolderRule {
        pattern: pattern.to_string(),
        when,
        channels,
    })
}

/// `{folder, when, channels}`, with `channels` null when the rule has none.
pub fn to_json(r: &FolderRule) -> Value {
    let channels = match &r.channels {
        Some(chs) => Value::from(chs.iter().map(|c| c.word()).collect::<Vec<_>>()),
        None => Value::Null,
    };
    serde_json::json!({
        "folder": r.pattern,
        "when": match r.when {
            When::Now => "now",
            When::Never => "never",
        },
        "channels": channels,
    })
}

/// Writes `rules` over `<root>/rules`, keeping its leading comments, under
/// the `state/rules.lock` lock. `Err` is what to tell the user.
pub fn save(root: &Path, rules: &[FolderRule]) -> Result<(), String> {
    crate::settings::edit_file(root, "rules", |text| Ok(render(text, rules)))
}

/// The comment lines before the first rule of `existing`, then one line per rule.
pub fn render(existing: &str, rules: &[FolderRule]) -> String {
    let mut out = String::new();
    for line in existing.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            out.push_str(line);
            out.push('\n');
        } else {
            break;
        }
    }
    for r in rules {
        out.push_str(&r.pattern);
        out.push(' ');
        out.push_str(match r.when {
            When::Now => "now",
            When::Never => "never",
        });
        if let Some(chs) = &r.channels {
            let words: Vec<&str> = chs.iter().map(|c| c.word()).collect();
            out.push(' ');
            out.push_str(&words.join(","));
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::steps::Channel::{Desktop, Slack};

    #[test]
    fn parse_rules() {
        let r = parse("# c\ninfra now desktop,slack\nsite never\nweb* now\n");
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].channels, Some(vec![Desktop, Slack]));
        assert_eq!(r[1].when, When::Never);
        assert_eq!(find(&r, "web-app"), Some(&r[2]));
        assert_eq!(find(&r, "other"), None);
    }

    #[test]
    fn rules_bad_lines_ignored() {
        assert_eq!(parse("a sometimes\nb now email\nc never x y\n\n"), []);
    }

    #[test]
    fn rules_unreadable_ignored() {
        use std::os::unix::fs::PermissionsExt;
        let d = crate::testutil::tempdir();
        let f = d.path().join("rules");
        std::fs::write(&f, "site never\n").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o000)).unwrap();
        let got = load(d.path());
        // As root the file can be read anyway; then it must be read right.
        if unsafe { libc::geteuid() } == 0 {
            assert_eq!(got.len(), 1);
        } else {
            assert_eq!(got, []);
        }
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(load(d.path()).len(), 1);
    }

    #[test]
    fn glob_table() {
        assert!(glob("*", ""));
        assert!(glob("*", "x"));
        assert!(glob("a*c", "abc"));
        assert!(glob("a*c", "ac"));
        assert!(!glob("a*c", "ab"));
        assert!(!glob("A", "a"));
        assert!(glob("a*b*c", "aXbYbc"));
    }

    #[test]
    fn from_json_checks() {
        let ok =
            from_json(&serde_json::json!({"folder": "api", "when": "now", "channels": ["slack"]}));
        let rule = FolderRule {
            pattern: "api".into(),
            when: When::Now,
            channels: Some(vec![Slack]),
        };
        assert_eq!(ok, Ok(rule.clone()));
        assert_eq!(
            to_json(&rule),
            serde_json::json!({"folder": "api", "when": "now", "channels": ["slack"]})
        );
        let never = from_json(&serde_json::json!({"folder": "s*", "when": "never"})).unwrap();
        assert_eq!(
            to_json(&never),
            serde_json::json!({"folder": "s*", "when": "never", "channels": null})
        );
        for v in [
            serde_json::json!({"folder": "a b", "when": "now"}),
            serde_json::json!({"folder": "a#b", "when": "now"}),
            serde_json::json!({"folder": "a", "when": "later"}),
            serde_json::json!({"folder": "a", "when": "now", "channels": ["email"]}),
            serde_json::json!({"pattern": "a", "when": "now"}),
            serde_json::json!({"when": "now"}),
        ] {
            assert_eq!(
                from_json(&v),
                Err(crate::copy::RULE_REFUSED.to_string()),
                "{v}"
            );
        }
    }

    #[test]
    fn save_renders_under_the_lock() {
        let d = crate::testutil::tempdir();
        std::fs::write(d.path().join("rules"), "# mine\nold now\n").unwrap();
        let r = vec![FolderRule {
            pattern: "site".into(),
            when: When::Never,
            channels: None,
        }];
        save(d.path(), &r).unwrap();
        assert_eq!(
            std::fs::read_to_string(d.path().join("rules")).unwrap(),
            "# mine\nsite never\n"
        );
        assert!(d.path().join("state/rules.lock").exists());
        assert_eq!(load(d.path()), r);
    }

    #[test]
    fn render_keeps_leading_comments() {
        let rules = vec![
            FolderRule {
                pattern: "infra".into(),
                when: When::Now,
                channels: Some(vec![Desktop, Slack]),
            },
            FolderRule {
                pattern: "site".into(),
                when: When::Never,
                channels: None,
            },
        ];
        assert_eq!(
            render("# mine\n# folder when channels\nold now\n", &rules),
            "# mine\n# folder when channels\ninfra now desktop,slack\nsite never\n"
        );
        assert_eq!(parse(&render("", &rules)), rules);
    }
}
