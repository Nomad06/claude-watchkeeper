//! Ping messages and the senders: desktop through `osascript` or `notify-send`,
//! Slack through `curl`. Tools are called by bare name so `PATH` decides; the
//! Slack link goes to `curl` on stdin only and is never logged.

use crate::fmt::{age, clean};
use crate::jq::{alt, text};
use crate::proc::{RunError, Runner, Spec};
use crate::sessions::folder_name;
use crate::steps::Channel;
use serde_json::{json, Map, Value};
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub title: String,
    pub body: String,
    pub slack: String,
}

/// Structured notification banner per `spec/notifications.md` §2 & `IMPLEMENTATION.md` §3.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Banner {
    pub id: String,
    pub thread: String,
    pub sid: Option<String>,
    pub title: String,
    pub subtitle: Option<String>,
    pub body: String,
    pub category: String,
    pub sound: Option<String>,
    pub level: String,
    pub state: String,
    pub kind: String,
    pub wait: i64,
    pub folder: String,
}

impl Banner {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "thread": self.thread,
            "sid": self.sid,
            "title": self.title,
            "subtitle": self.subtitle,
            "body": self.body,
            "category": self.category,
            "sound": self.sound,
            "level": self.level,
            "state": self.state,
            "kind": self.kind,
            "wait": self.wait,
            "folder": self.folder,
        })
    }
}

/// Inputs for building a session `Banner`.
#[derive(Debug, Clone)]
pub struct BannerOpts<'a> {
    pub sid: &'a str,
    pub file: &'a Map<String, Value>,
    pub now: i64,
    pub level: u32,
    pub focus: bool,
    pub minimal: bool,
    pub sound: Option<&'a str>,
    pub last_reminder_time: Option<&'a str>,
    pub question: Option<&'a str>,
    pub permission_cmd: Option<&'a str>,
    pub can_reply: bool,
}

pub struct SendCtx<'a> {
    pub run: Runner<'a>,
    pub root: &'a Path,
    pub mac: bool,
    pub keychain: bool,
}

const KEYCHAIN_SERVICE: &str = "claude-watchkeeper";
const SLACK_SECRET: &str = "slack-webhook";
pub const SLACK_BOT_SECRET: &str = "slack-bot-token";
pub const SLACK_APP_SECRET: &str = "slack-app-token";
pub const SLACK_CHANNEL_SECRET: &str = "slack-channel";

#[derive(Clone, PartialEq, Eq)]
pub struct SlackAppCreds {
    pub bot_token: String,
    pub app_token: String,
    pub channel: String,
}

impl std::fmt::Debug for SlackAppCreds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SlackAppCreds")
            .field("bot_token", &"[REDACTED]")
            .field("app_token", &"[REDACTED]")
            .field("channel", &self.channel)
            .finish()
    }
}

fn esc(s: &str) -> String {
    clean(s)
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Port of `message()` in `dispatch.sh`. Slack gets the status-line mission only,
/// never the first-prompt guess.
pub fn message(file: &Map<String, Value>, now: i64, minimal: bool) -> Message {
    let get = |k: &str| file.get(k);
    let cwd = text(alt(get("cwd"), None)).unwrap_or_default();
    let folder = folder_name(&cwd).unwrap_or("session");
    let (icon, what) = match text(get("state")).as_deref() {
        Some("blocked") => ("⛔", "is blocked"),
        Some("done") => ("✅", "finished"),
        _ => ("✋", "needs you"),
    };
    let ago = age(now - crate::sessions::epoch(get("updated_at")).unwrap_or(0));
    let (mission, smission, next) = if minimal {
        (None, None, None)
    } else {
        (
            text(alt(get("mission"), get("mission_guess"))),
            text(alt(get("mission"), None)),
            text(alt(get("next"), None)),
        )
    };
    let title = format!("{icon} Claude {what} · {}", clean(folder));
    let mut parts = Vec::new();
    if let Some(m) = &mission {
        parts.push(clean(m));
    }
    parts.push(format!("waiting {ago}"));
    if let Some(n) = &next {
        parts.push(format!("next: {}", clean(n)));
    }
    let mut slack = format!("{icon} *{}*", esc(folder));
    if let Some(m) = &smission {
        slack.push_str(" · ");
        slack.push_str(&esc(m));
    }
    slack.push_str(&format!(" — {what}, waiting {ago}"));
    if let Some(n) = &next {
        slack.push_str("\nNext: ");
        slack.push_str(&esc(n));
    }
    Message {
        title,
        body: parts.join(" — "),
        slack,
    }
}

/// `use_keychain` from `lib.sh`: macOS, unless the file backend is asked for.
pub fn use_keychain(mac: bool, env: &dyn Fn(&str) -> Option<String>) -> bool {
    mac && env("WATCHKEEPER_SECRET_BACKEND").as_deref() != Some("file")
}

/// The secret `name`: from the Keychain, or the first line of `{root}/secrets/{name}`.
pub fn secret(cx: &SendCtx, name: &str) -> Option<String> {
    let raw = if cx.keychain {
        let out = (cx.run)(
            &Spec {
                program: "security",
                args: &[
                    "find-generic-password",
                    "-s",
                    KEYCHAIN_SERVICE,
                    "-a",
                    name,
                    "-w",
                ],
                stdin: None,
                cwd: None,
                env: &[],
                quiet: false,
            },
            Duration::from_secs(2),
        )
        .ok()?;
        String::from_utf8_lossy(&out).into_owned()
    } else {
        std::fs::read_to_string(cx.root.join("secrets").join(name)).ok()?
    };
    let v = if cx.keychain {
        raw.trim()
    } else {
        raw.lines().next().unwrap_or("").trim_end_matches('\r')
    };
    (!v.is_empty()).then(|| v.to_string())
}

fn secret_exists(run: Runner, root: &Path, keychain: bool, name: &str) -> bool {
    if !keychain {
        return root.join("secrets").join(name).is_file();
    }
    run(
        &Spec {
            program: "security",
            args: &["find-generic-password", "-s", KEYCHAIN_SERVICE, "-a", name],
            stdin: None,
            cwd: None,
            env: &[],
            quiet: false,
        },
        Duration::from_secs(2),
    )
    .is_ok()
}

/// Whether the Slack link exists, without reading it: `security` without `-w`
/// (the Keychain), or the secret file.
pub fn slack_linked(run: Runner, root: &Path, keychain: bool) -> bool {
    secret_exists(run, root, keychain, SLACK_SECRET)
}

/// Whether all Slack app credentials exist, without reading them.
pub fn slack_app_linked(run: Runner, root: &Path, keychain: bool) -> bool {
    [SLACK_BOT_SECRET, SLACK_APP_SECRET, SLACK_CHANNEL_SECRET]
        .iter()
        .all(|n| secret_exists(run, root, keychain, n))
}

fn valid_slack_token(t: &str, prefix: &str) -> bool {
    t.starts_with(prefix)
        && t.len() >= prefix.len() + 6
        && t.len() <= 256
        && t.bytes()
            .all(|b| b.is_ascii_graphic() && b != b'"' && b != b'\\')
}

pub fn valid_slack_bot_token(t: &str) -> bool {
    valid_slack_token(t, "xoxb-")
}

pub fn valid_slack_app_token(t: &str) -> bool {
    valid_slack_token(t, "xapp-")
}

pub fn valid_slack_channel(c: &str) -> bool {
    (7..=24).contains(&c.len())
        && matches!(c.as_bytes().first(), Some(b'C' | b'G' | b'D'))
        && c[1..]
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

/// Reads and validates bot token + channel ID (for posting/updating without requiring app token).
pub fn slack_app_post_creds(cx: &SendCtx) -> Option<(String, String)> {
    let bot_token = secret(cx, SLACK_BOT_SECRET).filter(|t| valid_slack_bot_token(t))?;
    let channel = secret(cx, SLACK_CHANNEL_SECRET).filter(|c| valid_slack_channel(c))?;
    Some((bot_token, channel))
}

/// Reads and validates all Slack app credentials (bot token, app token, channel ID).
pub fn slack_app_creds(cx: &SendCtx) -> Option<SlackAppCreds> {
    let (bot_token, channel) = slack_app_post_creds(cx)?;
    let app_token = secret(cx, SLACK_APP_SECRET).filter(|t| valid_slack_app_token(t))?;
    Some(SlackAppCreds {
        bot_token,
        app_token,
        channel,
    })
}

/// `^https://hooks\.slack\.com/(services|workflows|triggers)/[A-Za-z0-9/_-]+$`.
pub fn valid_slack_url(u: &str) -> bool {
    let Some(rest) = u.strip_prefix("https://hooks.slack.com/") else {
        return false;
    };
    let Some((kind, tail)) = rest.split_once('/') else {
        return false;
    };
    matches!(kind, "services" | "workflows" | "triggers")
        && !tail.is_empty()
        && tail
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'-'))
}

pub fn normalize_sound(sound: Option<&str>) -> Option<String> {
    match sound {
        None => Some("Glass".to_string()),
        Some(s) if s.is_empty() || s.eq_ignore_ascii_case("none") => None,
        Some(s) => {
            let safe: String = s
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
                .collect();
            (!safe.is_empty()).then_some(safe)
        }
    }
}

/// Word-boundary clip for multi-line banner questions (`spec/notifications.md` §5).
pub fn clip_words(text: &str, max_chars: usize) -> String {
    let collapsed = clean(text).split_whitespace().collect::<Vec<_>>().join(" ");
    let count = collapsed.chars().count();
    if count <= max_chars {
        return collapsed;
    }
    let limit = max_chars.saturating_sub(1);
    let prefix: String = collapsed.chars().take(limit).collect();
    if let Some((head, _)) = prefix.rsplit_once(' ') {
        if !head.is_empty() {
            return format!("{head}…");
        }
    }
    format!("{prefix}…")
}

/// Composes a `Banner` matching `spec/notifications.md` §2.
pub fn banner_for_session(opts: &BannerOpts<'_>) -> Banner {
    let get = |k: &str| opts.file.get(k);
    let cwd = text(alt(get("cwd"), None)).unwrap_or_default();
    let folder = clean(folder_name(&cwd).unwrap_or("session"));
    let raw_state = text(get("state")).unwrap_or_else(|| "needs-you".to_string());
    let state = match raw_state.as_str() {
        "blocked" | "done" => raw_state,
        _ => "needs-you".to_string(),
    };
    let stamp = crate::sessions::epoch(get("updated_at")).unwrap_or(opts.now);
    let wait_secs = (opts.now - stamp).max(0);
    let wait_str = age(wait_secs);
    let started_at = crate::sessions::epoch(get("started_at")).unwrap_or(stamp);
    let duration_str = age((opts.now - started_at).max(0));

    let mission = if opts.minimal {
        None
    } else {
        text(alt(get("mission"), get("mission_guess"))).map(|m| clean(&m))
    };
    let next = if opts.minimal {
        None
    } else {
        text(alt(get("next"), None)).map(|n| clean(&n))
    };
    let is_permission = text(get("reason")).as_deref() == Some("permission")
        || opts.permission_cmd.is_some()
        || get("permission_command").and_then(Value::as_str).is_some()
        || get("tool").and_then(Value::as_str).is_some();

    let cmd = if opts.minimal {
        None
    } else {
        opts.permission_cmd
            .map(|c| clip_words(c, 72))
            .or_else(|| {
                get("permission_command")
                    .and_then(Value::as_str)
                    .map(|c| clip_words(c, 72))
            })
            .or_else(|| {
                get("tool_input")
                    .and_then(|v| v.get("command").or_else(|| v.get("file_path")))
                    .and_then(Value::as_str)
                    .map(|c| clip_words(c, 72))
            })
    };

    let question = if opts.minimal || state != "needs-you" || is_permission {
        None
    } else {
        opts.question
            .map(|q| clip_words(q, 110))
            .filter(|q| !q.is_empty())
    };

    let sound = if opts.focus || opts.level <= 1 {
        normalize_sound(opts.sound)
    } else {
        None
    };

    let id = format!("wk.{}", opts.sid);
    let category = if state == "done" {
        "WK_FINISHED"
    } else if is_permission {
        if opts.can_reply {
            "WK_PERMISSION_ANSWER"
        } else {
            "WK_PERMISSION"
        }
    } else if opts.can_reply {
        "WK_SESSION_REPLY"
    } else {
        "WK_SESSION"
    }
    .to_string();

    if state == "done" {
        let mut body_parts = vec![format!("Took {duration_str}")];
        if let Some(n) = &next {
            body_parts.push(format!("Next: {n}"));
        }
        return Banner {
            id: id.clone(),
            thread: id,
            sid: Some(opts.sid.to_string()),
            title: format!("{folder} finished"),
            subtitle: mission,
            body: body_parts.join(" · "),
            category,
            sound: normalize_sound(opts.sound),
            level: "passive".into(),
            state,
            kind: "finished".into(),
            wait: wait_secs,
            folder,
        };
    }

    if opts.focus {
        let mut parts = Vec::new();
        if let Some(m) = &mission {
            parts.push(m.clone());
        }
        if let Some(n) = &next {
            parts.push(n.clone());
        }
        let body = if parts.is_empty() {
            format!("Waiting {wait_str}")
        } else {
            parts.join(" · ")
        };
        return Banner {
            id: id.clone(),
            thread: id,
            sid: Some(opts.sid.to_string()),
            title: format!("{folder} has waited {wait_str}"),
            subtitle: None,
            body,
            category,
            sound,
            level: "time-sensitive".into(),
            state,
            kind: "focus".into(),
            wait: wait_secs,
            folder,
        };
    }

    if opts.level >= 2 {
        let subtitle = if is_permission { cmd } else { mission };
        let body = match opts.last_reminder_time {
            Some(t) => format!("Last reminder at {t}"),
            None => next.map(|n| format!("Next: {n}")).unwrap_or_default(),
        };
        return Banner {
            id: id.clone(),
            thread: id,
            sid: Some(opts.sid.to_string()),
            title: format!("{folder} is still waiting · {wait_str}"),
            subtitle,
            body,
            category,
            sound: None,
            level: "passive".into(),
            state,
            kind: "reminder".into(),
            wait: wait_secs,
            folder,
        };
    }

    if is_permission {
        let body = match mission {
            Some(m) => format!("{m} · waiting {wait_str}"),
            None => format!("Waiting {wait_str}"),
        };
        return Banner {
            id: id.clone(),
            thread: id,
            sid: Some(opts.sid.to_string()),
            title: format!("{folder} wants to run a command"),
            subtitle: cmd,
            body,
            category,
            sound,
            level: "active".into(),
            state,
            kind: "permission".into(),
            wait: wait_secs,
            folder,
        };
    }

    if state == "blocked" {
        let mut body_parts = vec![format!("Waiting {wait_str}")];
        if let Some(n) = &next {
            body_parts.push(n.clone());
        }
        return Banner {
            id: id.clone(),
            thread: id,
            sid: Some(opts.sid.to_string()),
            title: format!("{folder} is blocked"),
            subtitle: mission,
            body: body_parts.join(" · "),
            category,
            sound,
            level: "active".into(),
            state,
            kind: "blocked".into(),
            wait: wait_secs,
            folder,
        };
    }

    if let Some(q) = question {
        return Banner {
            id: id.clone(),
            thread: id,
            sid: Some(opts.sid.to_string()),
            title: format!("{folder} needs you"),
            subtitle: None,
            body: q,
            category,
            sound,
            level: "active".into(),
            state,
            kind: "question".into(),
            wait: wait_secs,
            folder,
        };
    }

    let mut body_parts = vec![format!("Waiting {wait_str}")];
    if let Some(n) = &next {
        body_parts.push(format!("Next: {n}"));
    }
    Banner {
        id: id.clone(),
        thread: id,
        sid: Some(opts.sid.to_string()),
        title: format!("{folder} needs you"),
        subtitle: mission,
        body: body_parts.join(" · "),
        category,
        sound,
        level: "active".into(),
        state,
        kind: "needs-you".into(),
        wait: wait_secs,
        folder,
    }
}

pub fn test_banner(sound: Option<&str>) -> Banner {
    Banner {
        id: "wk.test".into(),
        thread: "wk.test".into(),
        sid: None,
        title: "Watchkeeper".into(),
        subtitle: Some("Notifications are working".into()),
        body: crate::copy::TEST_BODY.into(),
        category: "WK_INFO".into(),
        sound: normalize_sound(sound),
        level: "active".into(),
        state: "needs-you".into(),
        kind: "test".into(),
        wait: 0,
        folder: "Watchkeeper".into(),
    }
}

/// Builds sample `n2` banners for `watchkeeper agent --demo <kind>`.
pub fn demo_banners(kind: &str, sound: Option<&str>) -> Option<Vec<Banner>> {
    let s0 = 1_760_000_000_i64;
    let docs_file = json!({
        "cwd": "/workspace/docs",
        "state": "needs-you",
        "mission": "update API reference",
        "next": "approve the new endpoint table",
        "started_at": s0 - 2400,
        "updated_at": s0 - 600,
    });
    let billing_file = json!({
        "cwd": "/workspace/billing",
        "state": "blocked",
        "reason": "permission",
        "mission": "upgrade Stripe SDK",
        "permission_command": "npm run migrate -- --env=staging",
        "started_at": s0 - 1500,
        "updated_at": s0 - 600,
    });
    let infra_file = json!({
        "cwd": "/workspace/infra",
        "state": "blocked",
        "mission": "nightly backup job",
        "next": "Needs S3 write access",
        "started_at": s0 - 7000,
        "updated_at": s0 - 600,
    });
    let web_file = json!({
        "cwd": "/workspace/web-app",
        "state": "done",
        "mission": "fix login redirect",
        "next": "open the PR",
        "started_at": s0 - 3720,
        "updated_at": s0,
    });
    let make = |sid: &str,
                file: &Value,
                lvl: u32,
                focus: bool,
                minimal: bool,
                q: Option<&str>,
                rem: Option<&str>,
                now: i64| {
        banner_for_session(&BannerOpts {
            sid,
            file: file.as_object().expect("demo object"),
            now,
            level: lvl,
            focus,
            minimal,
            sound,
            last_reminder_time: rem,
            question: q,
            permission_cmd: None,
            can_reply: false,
        })
    };
    let several = Banner {
        id: "wk.group".into(),
        thread: "wk.group".into(),
        sid: None,
        title: "3 sessions need you".into(),
        subtitle: None,
        body: "infra 41m · docs 12m · billing 3m".into(),
        category: "WK_INFO".into(),
        sound: None,
        level: "active".into(),
        state: "needs-you".into(),
        kind: "several".into(),
        wait: 41 * 60,
        folder: "infra".into(),
    };
    Some(match kind {
        "needs-you" => vec![make(
            "demo-needs-you",
            &docs_file,
            1,
            false,
            false,
            None,
            None,
            s0,
        )],
        "question" => vec![make(
            "demo-question",
            &docs_file,
            1,
            false,
            false,
            Some("Deprecate the old endpoints, or remove them?"),
            None,
            s0,
        )],
        "permission" => vec![make(
            "demo-permission",
            &billing_file,
            1,
            false,
            false,
            None,
            None,
            s0,
        )],
        "blocked" => vec![make(
            "demo-blocked",
            &infra_file,
            1,
            false,
            false,
            None,
            None,
            s0,
        )],
        "reminder" => vec![make(
            "demo-reminder",
            &docs_file,
            2,
            false,
            false,
            None,
            Some("15:50"),
            s0 + 1200,
        )],
        "focus" => vec![make(
            "demo-focus",
            &infra_file,
            3,
            true,
            false,
            None,
            None,
            s0 + 4800,
        )],
        "finished" => vec![make(
            "demo-finished",
            &web_file,
            1,
            false,
            false,
            None,
            None,
            s0,
        )],
        "minimal" => vec![make(
            "demo-minimal",
            &docs_file,
            1,
            false,
            true,
            None,
            None,
            s0,
        )],
        "several" => vec![several],
        "all" => vec![
            make(
                "demo-needs-you",
                &docs_file,
                1,
                false,
                false,
                None,
                None,
                s0,
            ),
            make(
                "demo-question",
                &docs_file,
                1,
                false,
                false,
                Some("Deprecate the old endpoints, or remove them?"),
                None,
                s0,
            ),
            make(
                "demo-permission",
                &billing_file,
                1,
                false,
                false,
                None,
                None,
                s0,
            ),
            make("demo-blocked", &infra_file, 1, false, false, None, None, s0),
            make(
                "demo-reminder",
                &docs_file,
                2,
                false,
                false,
                None,
                Some("15:50"),
                s0 + 1200,
            ),
            make(
                "demo-focus",
                &infra_file,
                3,
                true,
                false,
                None,
                None,
                s0 + 4800,
            ),
            make("demo-finished", &web_file, 1, false, false, None, None, s0),
            make("demo-minimal", &docs_file, 1, false, true, None, None, s0),
            several,
        ],
        _ => return None,
    })
}

pub fn desktop(cx: &SendCtx, title: &str, body: &str) -> bool {
    desktop_with_sound(cx, title, body, Some("Glass"))
}

pub fn desktop_with_sound(cx: &SendCtx, title: &str, body: &str, sound: Option<&str>) -> bool {
    let t = Duration::from_secs(10);
    let r = if cx.mac {
        let script = match normalize_sound(sound) {
            Some(s) => format!(
                "display notification (item 2 of argv) with title (item 1 of argv) sound name \"{s}\""
            ),
            None => "display notification (item 2 of argv) with title (item 1 of argv)".to_string(),
        };
        (cx.run)(
            &Spec {
                program: "osascript",
                args: &[
                    "-e",
                    "on run argv",
                    "-e",
                    &script,
                    "-e",
                    "end run",
                    title,
                    body,
                ],
                stdin: None,
                cwd: None,
                env: &[],
                quiet: false,
            },
            t,
        )
    } else {
        (cx.run)(
            &Spec {
                program: "notify-send",
                args: &[title, body],
                stdin: None,
                cwd: None,
                env: &[],
                quiet: false,
            },
            t,
        )
    };
    r.is_ok()
}

/// Linux banner per `spec/notifications.md` §3 (`notify-send` with synchronous replace hint).
pub fn linux_banner(cx: &SendCtx, banner: &Banner) -> bool {
    let body = match (&banner.subtitle, banner.body.as_str()) {
        (Some(sub), b) if !sub.is_empty() && !b.is_empty() => format!("{sub} · {b}"),
        (Some(sub), _) if !sub.is_empty() => sub.clone(),
        (_, b) => b.to_string(),
    };
    let hint = format!("string:x-canonical-private-synchronous:{}", banner.id);
    (cx.run)(
        &Spec {
            program: "notify-send",
            args: &["-a", "Watchkeeper", "-h", &hint, &banner.title, &body],
            stdin: None,
            cwd: None,
            env: &[],
            quiet: false,
        },
        Duration::from_secs(10),
    )
    .is_ok()
}

pub fn desktop_banner_fallback(cx: &SendCtx, banner: &Banner) -> bool {
    if !cx.mac {
        return linux_banner(cx, banner);
    }
    let body = match (&banner.subtitle, banner.body.as_str()) {
        (Some(sub), b) if !sub.is_empty() && !b.is_empty() => format!("{sub} — {b}"),
        (Some(sub), _) if !sub.is_empty() => sub.clone(),
        (_, b) => b.to_string(),
    };
    desktop_with_sound(cx, &banner.title, &body, banner.sound.as_deref())
}

/// The stored Slack link when it is a valid webhook URL. Never log it or
/// pass it in arguments: `curl` reads it from stdin.
pub fn slack_link(cx: &SendCtx) -> Option<String> {
    secret(cx, SLACK_SECRET).filter(|u| valid_slack_url(u))
}

pub fn slack(cx: &SendCtx, text: &str) -> bool {
    match slack_link(cx) {
        Some(url) => slack_to(cx, &url, text),
        None => false,
    }
}

/// Posts `text` to `url` (a valid link from `slack_link`) through `curl`.
pub fn slack_to(cx: &SendCtx, url: &str, text: &str) -> bool {
    let payload = format!(
        "{{\"text\":{},\"unfurl_links\":false,\"unfurl_media\":false}}",
        Value::String(text.to_string())
    );
    let conf = format!("url = \"{url}\"\n");
    let r: Result<Vec<u8>, RunError> = (cx.run)(
        &Spec {
            program: "curl",
            args: &[
                "-sS",
                "-m",
                "15",
                "-o",
                "/dev/null",
                "-w",
                "%{http_code}",
                "--config",
                "-",
                "-H",
                "Content-Type: application/json",
                "--data-binary",
                &payload,
            ],
            stdin: Some(conf.as_bytes()),
            cwd: None,
            env: &[],
            quiet: false,
        },
        Duration::from_secs(20),
    );
    matches!(r, Ok(out) if out == b"200")
}

pub fn send(cx: &SendCtx, channels: &[Channel], m: &Message) -> Vec<(Channel, bool)> {
    channels
        .iter()
        .map(|&c| {
            let ok = match c {
                Channel::Desktop => desktop(cx, &m.title, &m.body),
                Channel::Slack => slack(cx, &m.slack),
            };
            (c, ok)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{tempdir, Rec};
    use serde_json::json;

    const S0: i64 = 1_764_847_920;
    const URL: &str = "https://hooks.slack.com/services/T000/B000/secretTOKEN";

    fn session() -> Map<String, Value> {
        json!({"cwd": "/home/u/api", "state": "needs-you", "mission": "fix flaky test",
               "next": "choose A or B", "updated_at": S0})
        .as_object()
        .unwrap()
        .clone()
    }

    #[test]
    fn message_like_dispatch() {
        let m = message(&session(), S0 + 600, false);
        assert_eq!(m.title, "✋ Claude needs you · api");
        assert_eq!(m.body, "fix flaky test — waiting 10m — next: choose A or B");
        assert_eq!(
            m.slack,
            "✋ *api* · fix flaky test — needs you, waiting 10m\nNext: choose A or B"
        );
        let mut f = session();
        f.insert("state".into(), json!("blocked"));
        let m = message(&f, S0 + 600, false);
        assert_eq!(m.title, "⛔ Claude is blocked · api");
        assert!(m.slack.contains("is blocked"));
        f.insert("state".into(), json!("done"));
        let m = message(&f, S0 + 600, false);
        assert_eq!(m.title, "✅ Claude finished · api");
        assert!(m.slack.contains("finished"));

        let m = message(&session(), S0 + 4000, true);
        assert_eq!(m.slack, "✋ *api* — needs you, waiting 1h 6m");
        assert_eq!(m.body, "waiting 1h 6m");

        let mut f = session();
        f.insert("mission".into(), json!("<!channel> & co"));
        f.insert("next".into(), Value::Null);
        assert_eq!(
            message(&f, S0 + 600, false).slack,
            "✋ *api* · &lt;!channel&gt; &amp; co — needs you, waiting 10m"
        );

        let mut f = session();
        f.insert("mission".into(), Value::Null);
        f.insert("mission_guess".into(), json!("my secret prompt text"));
        let m = message(&f, S0 + 600, false);
        assert!(m.body.contains("my secret prompt text"));
        assert!(!m.slack.contains("secret"));
        assert_eq!(
            m.slack,
            "✋ *api* — needs you, waiting 10m\nNext: choose A or B"
        );

        let mut f = session();
        f.remove("cwd");
        assert_eq!(
            message(&f, S0, false).title,
            "✋ Claude needs you · session"
        );

        let mut f = session();
        f.insert("mission".into(), json!("a\u{7}b"));
        assert!(message(&f, S0, false).body.starts_with("a b — "));

        assert!(message(&session(), S0 + 7200, false)
            .body
            .contains("waiting 2h "));
    }

    fn ctx<'a>(run: Runner<'a>, root: &'a Path, mac: bool, keychain: bool) -> SendCtx<'a> {
        SendCtx {
            run,
            root,
            mac,
            keychain,
        }
    }

    fn with_secret(url: &str) -> crate::testutil::TempDir {
        let d = tempdir();
        std::fs::create_dir_all(d.path().join("secrets")).unwrap();
        std::fs::write(d.path().join("secrets/slack-webhook"), format!("{url}\n")).unwrap();
        d
    }

    #[test]
    fn osascript_args_exact() {
        let rec = Rec::by_program(|_| Ok(vec![]));
        let run = |s: &Spec, t| rec.run(s, t);
        let d = tempdir();
        assert!(desktop(&ctx(&run, d.path(), true, false), "T", "B"));
        let c = rec.calls.borrow();
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].0, "osascript");
        assert_eq!(
            c[0].1,
            [
                "-e",
                "on run argv",
                "-e",
                "display notification (item 2 of argv) with title (item 1 of argv) sound name \"Glass\"",
                "-e",
                "end run",
                "T",
                "B"
            ]
        );
    }

    #[test]
    fn notify_send_on_linux() {
        let rec = Rec::by_program(|_| Ok(vec![]));
        let run = |s: &Spec, t| rec.run(s, t);
        let d = tempdir();
        assert!(desktop(&ctx(&run, d.path(), false, false), "T", "B"));
        assert_eq!(rec.calls.borrow()[0].0, "notify-send");
        assert_eq!(rec.calls.borrow()[0].1, ["T", "B"]);
        let missing = Rec::by_program(|_| Err(RunError::NotFound));
        let run = |s: &Spec, t| missing.run(s, t);
        assert!(!desktop(&ctx(&run, d.path(), false, false), "T", "B"));
    }

    #[test]
    fn slack_url_never_in_argv() {
        let d = with_secret(URL);
        let rec = Rec::by_program(|_| Ok(b"200".to_vec()));
        let run = |s: &Spec, t| rec.run(s, t);
        assert!(slack(&ctx(&run, d.path(), true, false), "hi \"there\" <x>"));
        let c = rec.calls.borrow();
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].0, "curl");
        assert!(c[0].1.iter().all(|a| !a.contains("hooks.slack.com")));
        assert_eq!(
            c[0].2.as_deref(),
            Some(format!("url = \"{URL}\"\n").as_bytes())
        );
        let payload = c[0].1.last().unwrap();
        assert_eq!(
            payload,
            "{\"text\":\"hi \\\"there\\\" <x>\",\"unfurl_links\":false,\"unfurl_media\":false}"
        );
        assert_eq!(
            serde_json::from_str::<Value>(payload).unwrap(),
            json!({"text": "hi \"there\" <x>", "unfurl_links": false, "unfurl_media": false})
        );
        assert_eq!(
            c[0].1[..11],
            [
                "-sS",
                "-m",
                "15",
                "-o",
                "/dev/null",
                "-w",
                "%{http_code}",
                "--config",
                "-",
                "-H",
                "Content-Type: application/json"
            ]
        );
    }

    #[test]
    fn slack_refuses_bad_urls() {
        for bad in [
            "https://evil.example.com/hook",
            "http://hooks.slack.com/services/x",
            "https://hooks.slack.com/services/x\"y",
            "https://hooks.slack.com/other/x",
            "https://hooks.slack.com/services/",
        ] {
            let d = with_secret(bad);
            let rec = Rec::by_program(|_| Ok(b"200".to_vec()));
            let run = |s: &Spec, t| rec.run(s, t);
            assert!(!slack(&ctx(&run, d.path(), false, false), "x"), "{bad}");
            assert!(rec.calls.borrow().is_empty(), "{bad}");
        }
        let d = tempdir();
        let rec = Rec::by_program(|_| Ok(b"200".to_vec()));
        let run = |s: &Spec, t| rec.run(s, t);
        assert!(!slack(&ctx(&run, d.path(), false, false), "x"));
        assert!(rec.calls.borrow().is_empty());
    }

    #[test]
    fn slack_needs_200() {
        let d = with_secret(URL);
        let rec = Rec::by_program(|_| Ok(b"404".to_vec()));
        let run = |s: &Spec, t| rec.run(s, t);
        assert!(!slack(&ctx(&run, d.path(), false, false), "x"));
        let rec = Rec::by_program(|_| Err(RunError::Failed));
        let run = |s: &Spec, t| rec.run(s, t);
        assert!(!slack(&ctx(&run, d.path(), false, false), "x"));
    }

    #[test]
    fn secret_backends() {
        let none = |_: &str| None;
        let file = |k: &str| (k == "WATCHKEEPER_SECRET_BACKEND").then(|| "file".to_string());
        assert!(use_keychain(true, &none));
        assert!(!use_keychain(true, &file));
        assert!(!use_keychain(false, &none));

        let d = with_secret(URL);
        let rec = Rec::by_program(|_| Ok(format!("{URL}\n").into_bytes()));
        let run = |s: &Spec, t| rec.run(s, t);
        let kc = use_keychain(true, &none);
        assert_eq!(
            secret(&ctx(&run, d.path(), true, kc), "slack-webhook").as_deref(),
            Some(URL)
        );
        {
            let c = rec.calls.borrow();
            assert_eq!(c[0].0, "security");
            assert_eq!(
                c[0].1,
                [
                    "find-generic-password",
                    "-s",
                    "claude-watchkeeper",
                    "-a",
                    "slack-webhook",
                    "-w"
                ]
            );
        }
        rec.calls.borrow_mut().clear();
        let kc = use_keychain(true, &file);
        assert_eq!(
            secret(&ctx(&run, d.path(), true, kc), "slack-webhook").as_deref(),
            Some(URL)
        );
        assert!(rec.calls.borrow().is_empty());
        assert_eq!(secret(&ctx(&run, d.path(), true, kc), "absent"), None);
    }

    #[test]
    fn slack_link_checked_without_reading_it() {
        let d = with_secret(URL);
        let none = Rec::by_program(|_| Ok(vec![]));
        let run = |s: &Spec, t| none.run(s, t);
        assert!(slack_linked(&run, d.path(), false));
        assert!(!slack_linked(&run, tempdir().path(), false));
        assert!(none.calls.borrow().is_empty());

        let found = Rec::by_program(|_| Ok(b"attributes".to_vec()));
        let run = |s: &Spec, t| found.run(s, t);
        assert!(slack_linked(&run, tempdir().path(), true));
        let c = found.calls.borrow();
        assert_eq!(c[0].0, "security");
        assert_eq!(
            c[0].1,
            [
                "find-generic-password",
                "-s",
                "claude-watchkeeper",
                "-a",
                "slack-webhook"
            ]
        );
        assert!(!c[0].1.iter().any(|a| a == "-w" || a == "-g"));
        let missing = Rec::by_program(|_| Err(RunError::Failed));
        let run = |s: &Spec, t| missing.run(s, t);
        assert!(!slack_linked(&run, d.path(), true));
    }

    #[test]
    fn send_reports_each_channel() {
        let d = with_secret(URL);
        let rec = Rec::by_program(|p| {
            if p == "curl" {
                Ok(b"500".to_vec())
            } else {
                Ok(vec![])
            }
        });
        let run = |s: &Spec, t| rec.run(s, t);
        let m = message(&session(), S0 + 600, false);
        let r = send(
            &ctx(&run, d.path(), true, false),
            &[Channel::Desktop, Channel::Slack],
            &m,
        );
        assert_eq!(r, [(Channel::Desktop, true), (Channel::Slack, false)]);
    }

    #[test]
    fn banner_variants_match_spec_n2() {
        let base = json!({
            "cwd": "/repo/docs",
            "state": "needs-you",
            "mission": "update API reference",
            "next": "approve the new endpoint table",
            "started_at": S0 - 3000,
            "updated_at": S0,
        });
        let map = base.as_object().unwrap();

        let b = banner_for_session(&BannerOpts {
            sid: "s1",
            file: map,
            now: S0 + 600,
            level: 1,
            focus: false,
            minimal: false,
            sound: Some("Glass"),
            last_reminder_time: None,
            question: None,
            permission_cmd: None,
            can_reply: false,
        });
        assert_eq!(b.id, "wk.s1");
        assert_eq!(b.thread, "wk.s1");
        assert_eq!(b.title, "docs needs you");
        assert_eq!(b.subtitle.as_deref(), Some("update API reference"));
        assert_eq!(b.body, "Waiting 10m · Next: approve the new endpoint table");
        assert_eq!(b.category, "WK_SESSION");
        assert_eq!(b.sound.as_deref(), Some("Glass"));
        assert_eq!(b.level, "active");

        let b_reply = banner_for_session(&BannerOpts {
            sid: "s1",
            file: map,
            now: S0 + 600,
            level: 1,
            focus: false,
            minimal: false,
            sound: Some("Glass"),
            last_reminder_time: None,
            question: None,
            permission_cmd: None,
            can_reply: true,
        });
        assert_eq!(b_reply.category, "WK_SESSION_REPLY");

        let q = banner_for_session(&BannerOpts {
            sid: "s1",
            file: map,
            now: S0 + 600,
            level: 1,
            focus: false,
            minimal: false,
            sound: Some("Glass"),
            last_reminder_time: None,
            question: Some("Deprecate the old endpoints, or remove them?"),
            permission_cmd: None,
            can_reply: false,
        });
        assert_eq!(q.subtitle, None);
        assert_eq!(q.body, "Deprecate the old endpoints, or remove them?");

        let rem = banner_for_session(&BannerOpts {
            sid: "s1",
            file: map,
            now: S0 + 1800,
            level: 2,
            focus: false,
            minimal: false,
            sound: Some("Glass"),
            last_reminder_time: Some("15:50"),
            question: None,
            permission_cmd: None,
            can_reply: false,
        });
        assert_eq!(rem.title, "docs is still waiting · 30m");
        assert_eq!(rem.body, "Last reminder at 15:50");
        assert_eq!(rem.sound, None);
        assert_eq!(rem.level, "passive");

        let min = banner_for_session(&BannerOpts {
            sid: "s1",
            file: map,
            now: S0 + 600,
            level: 1,
            focus: false,
            minimal: true,
            sound: Some("none"),
            last_reminder_time: None,
            question: Some("hidden question"),
            permission_cmd: None,
            can_reply: false,
        });
        assert_eq!(min.title, "docs needs you");
        assert_eq!(min.subtitle, None);
        assert_eq!(min.body, "Waiting 10m");
        assert_eq!(min.sound, None);

        let pmin = banner_for_session(&BannerOpts {
            sid: "s1",
            file: map,
            now: S0 + 600,
            level: 1,
            focus: false,
            minimal: true,
            sound: Some("Glass"),
            last_reminder_time: None,
            question: None,
            permission_cmd: Some("secret cmd"),
            can_reply: false,
        });
        assert_eq!(pmin.title, "docs wants to run a command");
        assert_eq!(pmin.subtitle, None);
        assert_eq!(pmin.body, "Waiting 10m");
        assert_eq!(pmin.category, "WK_PERMISSION");

        let p_reply = banner_for_session(&BannerOpts {
            sid: "s1",
            file: map,
            now: S0 + 600,
            level: 1,
            focus: false,
            minimal: false,
            sound: Some("Glass"),
            last_reminder_time: None,
            question: None,
            permission_cmd: Some("npm test"),
            can_reply: true,
        });
        assert_eq!(p_reply.category, "WK_PERMISSION_ANSWER");

        let done_val = json!({
            "cwd": "/tmp/docs",
            "state": "done",
            "updated_at": S0,
            "started_at": S0 - 60,
        });
        let done_reply = banner_for_session(&BannerOpts {
            sid: "s1",
            file: done_val.as_object().unwrap(),
            now: S0 + 60,
            level: 1,
            focus: false,
            minimal: false,
            sound: None,
            last_reminder_time: None,
            question: None,
            permission_cmd: None,
            can_reply: true,
        });
        assert_eq!(done_reply.category, "WK_FINISHED");

        let demo = demo_banners("all", Some("Ping")).unwrap();
        assert_eq!(demo.len(), 9);
        assert_eq!(demo[2].title, "billing wants to run a command");
        assert_eq!(demo[2].category, "WK_PERMISSION");
        assert_eq!(demo[5].level, "time-sensitive");
        assert_eq!(demo[6].title, "web-app finished");
        assert_eq!(demo[8].title, "3 sessions need you");
        assert!(demo_banners("unknown", None).is_none());
    }

    #[test]
    fn linux_banner_args_exact() {
        let rec = Rec::by_program(|_| Ok(vec![]));
        let run = |s: &Spec, t| rec.run(s, t);
        let d = tempdir();
        let b = demo_banners("needs-you", None).unwrap().pop().unwrap();
        assert!(linux_banner(&ctx(&run, d.path(), false, false), &b));
        let c = rec.calls.borrow();
        assert_eq!(c[0].0, "notify-send");
        assert_eq!(
            c[0].1[..4],
            [
                "-a",
                "Watchkeeper",
                "-h",
                "string:x-canonical-private-synchronous:wk.demo-needs-you"
            ]
        );
    }

    #[test]
    fn slack_app_creds_validate_and_redact_debug() {
        assert!(valid_slack_bot_token("xoxb-12345-67890-abcdef"));
        assert!(!valid_slack_bot_token("xapp-12345-67890"));
        assert!(!valid_slack_bot_token("xoxb-short"));
        assert!(!valid_slack_bot_token("xoxb-has space-12345"));
        assert!(valid_slack_app_token("xapp-1-A123-456-xyz"));
        assert!(!valid_slack_app_token("xoxb-1-A123-456-xyz"));
        assert!(valid_slack_channel("C0123456789"));
        assert!(valid_slack_channel("G01AB23CD"));
        assert!(valid_slack_channel("D99887766"));
        assert!(!valid_slack_channel("U0123456789"));
        assert!(!valid_slack_channel("c0123456789"));
        assert!(!valid_slack_channel("C123"));

        let rec = Rec::by_program(|_| Ok(vec![]));
        let run = |s: &Spec, t| rec.run(s, t);
        let d = tempdir();
        let sec = d.path().join("secrets");
        std::fs::create_dir_all(&sec).unwrap();
        let cx = ctx(&run, d.path(), false, false);
        assert!(!slack_app_linked(&run, d.path(), false));
        assert!(slack_app_creds(&cx).is_none());

        std::fs::write(sec.join(SLACK_BOT_SECRET), "xoxb-111111-222222-secretbot\n").unwrap();
        std::fs::write(sec.join(SLACK_APP_SECRET), "xapp-1-A111-222-secretapp\n").unwrap();
        std::fs::write(sec.join(SLACK_CHANNEL_SECRET), "C0123456789\n").unwrap();
        assert!(slack_app_linked(&run, d.path(), false));
        let creds = slack_app_creds(&cx).unwrap();
        assert_eq!(creds.channel, "C0123456789");
        let dbg = format!("{creds:?}");
        assert!(!dbg.contains("secretbot"));
        assert!(!dbg.contains("secretapp"));
        assert!(dbg.contains("[REDACTED]"));
    }
}
