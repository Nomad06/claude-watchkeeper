//! Who gets pinged, and when: the channels from `notify`, the step list from
//! `notify_steps` (or the old `notify_after` and `notify_repeat`), and what
//! `notify_on` lets through. One parser each, shared with `settings` and `doctor`.

use crate::config::Config;
use crate::rules::{FolderRule, When};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Channel {
    Desktop,
    Slack,
}

impl Channel {
    pub fn word(self) -> &'static str {
        match self {
            Channel::Desktop => "desktop",
            Channel::Slack => "slack",
        }
    }
}

/// `desktop+slack`.
pub fn join(chs: &[Channel]) -> String {
    chs.iter().map(|c| c.word()).collect::<Vec<_>>().join("+")
}

fn sorted(mut chs: Vec<Channel>) -> Vec<Channel> {
    chs.sort();
    chs.dedup();
    chs
}

/// `notify` read like `channels()` in `scripts/lib.sh`: `macos` is `desktop`,
/// anything but `desktop` and `slack` is dropped, sorted, no repeats.
pub fn channels(cfg: &Config) -> Vec<Channel> {
    let notify = cfg.get("notify").unwrap_or("desktop");
    sorted(
        notify
            .split(',')
            .filter_map(|c| match c {
                "desktop" | "macos" => Some(Channel::Desktop),
                "slack" => Some(Channel::Slack),
                _ => None,
            })
            .collect(),
    )
}

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub minutes: u64,
    pub channels: Vec<Channel>,
    pub focus: bool,
}

/// `M:CH[+CH…]` for each part, `CH` being `desktop`, `slack` or `focus`, with
/// at least one of the first two and no minute twice. `None` when any part is invalid.
pub fn parse_steps(v: &str) -> Option<Vec<Step>> {
    let mut out: Vec<Step> = Vec::new();
    for part in v.split(',') {
        let (m, chs) = part.split_once(':')?;
        if m.is_empty() || m.len() > 9 || !m.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let minutes: u64 = m.parse().ok()?;
        let mut channels = Vec::new();
        let mut focus = false;
        for c in chs.split('+') {
            match c {
                "desktop" => channels.push(Channel::Desktop),
                "slack" => channels.push(Channel::Slack),
                "focus" => focus = true,
                _ => return None,
            }
        }
        if channels.is_empty() || out.iter().any(|s| s.minutes == minutes) {
            return None;
        }
        out.push(Step {
            minutes,
            channels: sorted(channels),
            focus,
        });
    }
    Some(out)
}

/// The minutes of `ladder()` in `dispatch.sh`: `notify_after`, then each
/// `notify_repeat` part that is all digits; sorted, no repeats.
pub fn ladder(cfg: &Config) -> Vec<u64> {
    let mut out = vec![cfg.num("notify_after", 10)];
    let repeat = cfg.get("notify_repeat").unwrap_or("30,90");
    out.extend(
        repeat
            .split(',')
            .filter(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
            .filter_map(|p| p.parse::<u64>().ok()),
    );
    out.sort_unstable();
    out.dedup();
    out
}

fn intersect(chs: &[Channel], notify: &[Channel]) -> Vec<Channel> {
    chs.iter().copied().filter(|c| notify.contains(c)).collect()
}

/// The pings one folder gets. A `never` rule is not applied here: the
/// scheduler applies it at due time.
pub fn for_folder(cfg: &Config, rule: Option<&FolderRule>) -> Vec<Step> {
    let notify = channels(cfg);
    if notify.is_empty() {
        return Vec::new();
    }
    let mut steps: Vec<Step> = Vec::new();
    match rule {
        Some(r) if r.when == When::Now => {
            let chs = intersect(r.channels.as_deref().unwrap_or(&notify), &notify);
            steps.push(Step {
                minutes: 0,
                channels: chs,
                focus: false,
            });
        }
        _ => match cfg.get("notify_steps").and_then(parse_steps) {
            Some(list) => {
                for s in list {
                    steps.push(Step {
                        channels: intersect(&s.channels, &notify),
                        ..s
                    });
                }
            }
            None => {
                for m in ladder(cfg) {
                    steps.push(Step {
                        minutes: m,
                        channels: notify.clone(),
                        focus: false,
                    });
                }
            }
        },
    }
    steps.retain(|s| !s.channels.is_empty());
    steps.sort_by_key(|s| s.minutes);
    steps.dedup_by_key(|s| s.minutes);
    steps
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Triggers {
    pub question: bool,
    pub permission: bool,
    pub blocked: bool,
}

/// What `notify_on` lets through; empty or invalid means all three.
pub fn triggers(cfg: &Config) -> Triggers {
    let all = Triggers {
        question: true,
        permission: true,
        blocked: true,
    };
    let Some(v) = cfg.get("notify_on") else {
        return all;
    };
    let mut t = Triggers {
        question: false,
        permission: false,
        blocked: false,
    };
    for part in v.split(',') {
        match part {
            "question" => t.question = true,
            "permission" => t.permission = true,
            "blocked" => t.blocked = true,
            _ => return all,
        }
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use Channel::{Desktop, Slack};

    fn cfg(text: &str) -> Config {
        Config::parse(text)
    }

    #[test]
    fn channels_like_bash() {
        assert_eq!(channels(&cfg("notify=macos")), [Desktop]);
        assert_eq!(
            channels(&cfg("notify=slack,desktop,slack")),
            [Desktop, Slack]
        );
        assert_eq!(channels(&cfg("notify=none")), []);
        assert_eq!(channels(&cfg("notify=both")), []);
        assert_eq!(channels(&cfg("")), [Desktop]);
        assert_eq!(join(&[Desktop, Slack]), "desktop+slack");
    }

    #[test]
    fn ladder_like_dispatch() {
        assert_eq!(
            ladder(&cfg("notify_after=40\nnotify_repeat=30,90,x")),
            [30, 40, 90]
        );
        assert_eq!(ladder(&cfg("notify_after=1x")), [10, 30, 90]);
        assert_eq!(ladder(&cfg("notify_repeat=10")), [10]);
    }

    #[test]
    fn steps_from_notify_steps() {
        let c = cfg("notify=desktop\nnotify_steps=30:desktop+slack+focus,0:slack,10:desktop");
        assert_eq!(
            for_folder(&c, None),
            [
                Step {
                    minutes: 10,
                    channels: vec![Desktop],
                    focus: false
                },
                Step {
                    minutes: 30,
                    channels: vec![Desktop],
                    focus: true
                },
            ]
        );
    }

    #[test]
    fn bad_steps_fall_back() {
        let c = cfg("notify=desktop,slack\nnotify_steps=junk");
        let got = for_folder(&c, None);
        let mins: Vec<u64> = got.iter().map(|s| s.minutes).collect();
        assert_eq!(mins, [10, 30, 90]);
        assert!(got
            .iter()
            .all(|s| s.channels == [Desktop, Slack] && !s.focus));
    }

    #[test]
    fn rule_now_replaces_steps() {
        let rules = crate::rules::parse("api now slack\n");
        let r = crate::rules::find(&rules, "api");
        assert_eq!(
            for_folder(&cfg("notify=desktop,slack"), r),
            [Step {
                minutes: 0,
                channels: vec![Slack],
                focus: false
            }]
        );
        assert_eq!(for_folder(&cfg("notify=desktop"), r), []);
        assert_eq!(for_folder(&cfg("notify=none"), r), []);
    }

    #[test]
    fn parse_steps_rejects() {
        assert!(parse_steps("10:desktop,10:slack").is_none());
        assert!(parse_steps("10:focus").is_none());
        assert!(parse_steps("").is_none());
        assert_eq!(
            parse_steps("5:slack+desktop").unwrap()[0].channels,
            [Desktop, Slack]
        );
    }

    #[test]
    fn triggers_default_and_bad() {
        let all = Triggers {
            question: true,
            permission: true,
            blocked: true,
        };
        assert_eq!(triggers(&cfg("")), all);
        assert_eq!(triggers(&cfg("notify_on=")), all);
        assert_eq!(triggers(&cfg("notify_on=email")), all);
        assert_eq!(
            triggers(&cfg("notify_on=blocked")),
            Triggers {
                question: false,
                permission: false,
                blocked: true
            }
        );
    }
}
