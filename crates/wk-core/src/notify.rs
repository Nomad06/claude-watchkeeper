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
    /// The Linux body (spec §3): `{mission} · waiting {wait}`. Not sent to the Mac app.
    pub linux_body: String,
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
    /// `HH:MM` when the last step falls due; `None` on the last step (spec §2).
    pub last_reminder_time: Option<&'a str>,
    pub question: Option<&'a str>,
    /// The command of the pending permission prompt; read only when the
    /// file says `reason: permission`.
    pub permission_cmd: Option<&'a str>,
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

/// What a ping says about a session: the parts `message` composes. The
/// terminal app's Slack preview shows the same parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Words {
    pub icon: &'static str,
    /// `needs you`, `is blocked` or `finished`.
    pub what: &'static str,
    pub folder: String,
    /// The banner's mission: the status-line mission, else the first-prompt guess.
    pub mission: Option<String>,
    /// Slack's mission: the status-line mission only.
    pub slack_mission: Option<String>,
    pub next: Option<String>,
    /// How long it has waited: `10m`.
    pub ago: String,
}

/// The parts of `message()` in `dispatch.sh`, from a session file; with
/// `minimal` (`notify_detail=minimal`) no mission and no next step.
pub fn words(file: &Map<String, Value>, now: i64, minimal: bool) -> Words {
    let get = |k: &str| file.get(k);
    let cwd = text(alt(get("cwd"), None)).unwrap_or_default();
    let folder = folder_name(&cwd).unwrap_or("session").to_string();
    let (icon, what) = match text(get("state")).as_deref() {
        Some("blocked") => ("⛔", "is blocked"),
        Some("done") => ("✅", "finished"),
        _ => ("✋", "needs you"),
    };
    let ago = age(now - crate::sessions::epoch(get("updated_at")).unwrap_or(0));
    let (mission, slack_mission, next) = if minimal {
        (None, None, None)
    } else {
        (
            text(alt(get("mission"), get("mission_guess"))),
            text(alt(get("mission"), None)),
            text(alt(get("next"), None)),
        )
    };
    Words {
        icon,
        what,
        folder,
        mission,
        slack_mission,
        next,
        ago,
    }
}

/// Port of `message()` in `dispatch.sh`. Slack gets the status-line mission only,
/// never the first-prompt guess.
pub fn message(file: &Map<String, Value>, now: i64, minimal: bool) -> Message {
    let w = words(file, now, minimal);
    let title = format!("{} Claude {} · {}", w.icon, w.what, clean(&w.folder));
    let mut parts = Vec::new();
    if let Some(m) = &w.mission {
        parts.push(clean(m));
    }
    parts.push(format!("waiting {}", w.ago));
    if let Some(n) = &w.next {
        parts.push(format!("next: {}", clean(n)));
    }
    let mut slack = format!("{} *{}*", w.icon, esc(&w.folder));
    if let Some(m) = &w.slack_mission {
        slack.push_str(" · ");
        slack.push_str(&esc(m));
    }
    slack.push_str(&format!(" — {}, waiting {}", w.what, w.ago));
    if let Some(n) = &w.next {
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
    secret_known(run, root, keychain, name) == Some(true)
}

/// Whether the secret `name` exists, without reading it: the secret file, or
/// `security` without `-w`. `None` when the Keychain couldn't answer: the check
/// timed out or `security` couldn't start. `security` exits non-zero (44) for
/// an item it doesn't have, which is "no".
fn secret_known(run: Runner, root: &Path, keychain: bool, name: &str) -> Option<bool> {
    if !keychain {
        return Some(root.join("secrets").join(name).is_file());
    }
    match run(
        &Spec {
            program: "security",
            args: &["find-generic-password", "-s", KEYCHAIN_SERVICE, "-a", name],
            stdin: None,
            cwd: None,
            env: &[],
            quiet: false,
        },
        Duration::from_secs(2),
    ) {
        Ok(_) => Some(true),
        Err(RunError::Failed) => Some(false),
        Err(RunError::TimedOut | RunError::NotFound) => None,
    }
}

/// Whether the Slack link exists, without reading it: `security` without `-w`
/// (the Keychain), or the secret file.
pub fn slack_linked(run: Runner, root: &Path, keychain: bool) -> bool {
    secret_exists(run, root, keychain, SLACK_SECRET)
}

/// `slack_linked`, or `None` when the Keychain couldn't answer.
pub fn slack_link_known(run: Runner, root: &Path, keychain: bool) -> Option<bool> {
    secret_known(run, root, keychain, SLACK_SECRET)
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

/// Joins the parts that have a value with ` · ` (spec: leave out a missing
/// part together with its separator).
fn dot_join(parts: &[Option<String>]) -> String {
    parts
        .iter()
        .flatten()
        .cloned()
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Composes a `Banner` matching `spec/notifications.md` §2 (and the Linux body of §3).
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
    let is_permission =
        state == "needs-you" && text(get("reason")).as_deref() == Some("permission");
    let cmd = if opts.minimal || !is_permission {
        None
    } else {
        opts.permission_cmd
            .map(|c| clip_words(c, 72))
            .filter(|c| !c.is_empty())
    };
    let question = if opts.minimal || state != "needs-you" || is_permission {
        None
    } else {
        opts.question
            .map(|q| clip_words(q, 110))
            .filter(|q| !q.is_empty())
    };

    // Sound on the first ping only, or on a step marked "Through Focus".
    let sound = if opts.focus || opts.level <= 1 {
        normalize_sound(opts.sound)
    } else {
        None
    };
    let linux_waiting = dot_join(&[mission.clone(), Some(format!("waiting {wait_str}"))]);

    let id = format!("wk.{}", opts.sid);
    let category = if state == "done" {
        "WK_FINISHED"
    } else if is_permission {
        "WK_PERMISSION"
    } else {
        "WK_SESSION"
    }
    .to_string();
    let banner = |title: String,
                  subtitle: Option<String>,
                  body: String,
                  sound: Option<String>,
                  level: &str,
                  kind: &str,
                  linux_body: String| Banner {
        id: id.clone(),
        thread: id.clone(),
        sid: Some(opts.sid.to_string()),
        title,
        subtitle,
        body,
        category: category.clone(),
        sound,
        level: level.into(),
        state: state.clone(),
        kind: kind.into(),
        wait: wait_secs,
        folder: folder.clone(),
        linux_body,
    };

    if state == "done" {
        return banner(
            format!("{folder} finished"),
            mission.clone(),
            dot_join(&[
                Some(format!("Took {duration_str}")),
                next.map(|n| format!("Next: {n}")),
            ]),
            normalize_sound(opts.sound),
            "passive",
            "finished",
            dot_join(&[mission, Some(format!("took {duration_str}"))]),
        );
    }

    if opts.focus {
        return banner(
            format!("{folder} has waited {wait_str}"),
            None,
            dot_join(&[mission, next]),
            sound,
            "time-sensitive",
            "focus",
            linux_waiting,
        );
    }

    if opts.level >= 2 {
        return banner(
            format!("{folder} is still waiting · {wait_str}"),
            mission,
            opts.last_reminder_time
                .map(|t| format!("Last reminder at {t}"))
                .unwrap_or_default(),
            None,
            "passive",
            "reminder",
            linux_waiting,
        );
    }

    if is_permission {
        return banner(
            format!("{folder} wants to run a command"),
            cmd,
            linux_waiting.clone(),
            sound,
            "active",
            "permission",
            linux_waiting,
        );
    }

    if state == "blocked" {
        return banner(
            format!("{folder} is blocked"),
            mission,
            dot_join(&[Some(format!("Waiting {wait_str}")), next]),
            sound,
            "active",
            "blocked",
            linux_waiting,
        );
    }

    if let Some(q) = question {
        return banner(
            format!("{folder} needs you"),
            None,
            q,
            sound,
            "active",
            "question",
            linux_waiting,
        );
    }

    banner(
        format!("{folder} needs you"),
        mission,
        dot_join(&[
            Some(format!("Waiting {wait_str}")),
            next.map(|n| format!("Next: {n}")),
        ]),
        sound,
        "active",
        "needs-you",
        linux_waiting,
    )
}

/// The request id of the "several at once" banner (one at a time).
pub const SEVERAL_ID: &str = "wk.several";

/// "Several at once" (spec §2): `{n} sessions need you`, then `folder wait`
/// for each, longest first. `None` for fewer than two sessions.
pub fn several_banner(waiting: &[(String, i64)]) -> Option<Banner> {
    if waiting.len() < 2 {
        return None;
    }
    let mut list: Vec<&(String, i64)> = waiting.iter().collect();
    list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let body = list
        .iter()
        .map(|(f, w)| format!("{} {}", clean(f), age(*w)))
        .collect::<Vec<_>>()
        .join(" · ");
    Some(Banner {
        id: SEVERAL_ID.into(),
        thread: SEVERAL_ID.into(),
        sid: None,
        title: format!("{} sessions need you", list.len()),
        subtitle: None,
        body: body.clone(),
        category: "WK_INFO".into(),
        sound: None,
        level: "active".into(),
        state: "needs-you".into(),
        kind: "several".into(),
        wait: list[0].1,
        folder: clean(&list[0].0),
        linux_body: body,
    })
}

/// When the last step that reaches the Mac falls due, for a wait that began
/// at `stamp` and a ping at `level` (1-based) before it; `None` from that
/// step on, and when no step sends to the Mac.
pub fn last_step_at(stamp: i64, steps: &[crate::steps::Step], level: u32) -> Option<i64> {
    let at = steps
        .iter()
        .rposition(|s| s.channels.contains(&Channel::Desktop))?;
    if (level as usize) > at {
        return None;
    }
    let last = &steps[at];
    let secs = i64::try_from(last.minutes.saturating_mul(60)).ok()?;
    Some(stamp.saturating_add(secs))
}

/// `HH:MM` local time of `at` (`{time}` in spec §2).
pub fn clock(at: i64) -> Option<String> {
    crate::localtime::local(at).map(|t| crate::localtime::hm(&t))
}

pub fn test_banner(sound: Option<&str>) -> Banner {
    Banner {
        id: "wk.test".into(),
        thread: "wk.test".into(),
        sid: None,
        title: crate::copy::TEST_BANNER_TITLE.into(),
        subtitle: Some(crate::copy::TEST_BANNER_SUBTITLE.into()),
        body: crate::copy::TEST_BODY.into(),
        category: "WK_INFO".into(),
        sound: normalize_sound(sound),
        level: "active".into(),
        state: "needs-you".into(),
        kind: "test".into(),
        wait: 0,
        folder: crate::copy::TEST_BANNER_TITLE.into(),
        // As before the fix pass: the subtitle, then the words.
        linux_body: format!(
            "{} · {}",
            crate::copy::TEST_BANNER_SUBTITLE,
            crate::copy::TEST_BODY
        ),
    }
}

/// The kinds `watchkeeper agent --demo` knows, in `n2` order.
pub const DEMO_KINDS: [&str; 9] = [
    "needs-you",
    "question",
    "permission",
    "blocked",
    "reminder",
    "focus",
    "finished",
    "minimal",
    "several",
];

/// Example banners for `watchkeeper agent --demo <kind>` (or `all`): neutral
/// words from `copy::DEMO_*` through the real composer at `now`, with the
/// default steps (10, 30, 90 minutes). The design's sample data lives only in
/// the tests.
pub fn demo_banners(kind: &str, sound: Option<&str>, now: i64) -> Option<Vec<Banner>> {
    use crate::copy::{
        DEMO_BLOCKER, DEMO_COMMAND, DEMO_FOLDERS, DEMO_MISSION, DEMO_NEXT, DEMO_QUESTION,
    };
    let file = |folder: &str, state: &str, waited: i64, extra: Value| -> Map<String, Value> {
        let mut m = json!({
            "cwd": format!("/{folder}"),
            "state": state,
            "mission": DEMO_MISSION,
            "next": DEMO_NEXT,
            "started_at": now - waited - 1800,
            "updated_at": now - waited,
        })
        .as_object()
        .cloned()
        .unwrap_or_default();
        if let Value::Object(e) = extra {
            m.extend(e);
        }
        m
    };
    let make = |sid: &str, f: &Map<String, Value>, level: u32, focus: bool, minimal: bool| {
        let stamp = crate::sessions::epoch(f.get("updated_at")).unwrap_or(now);
        let steps =
            crate::steps::parse_steps("10:desktop,30:desktop,90:desktop").unwrap_or_default();
        let last = last_step_at(stamp, &steps, level).and_then(clock);
        let reason = f.get("reason").and_then(Value::as_str);
        banner_for_session(&BannerOpts {
            sid,
            file: f,
            now,
            level,
            focus,
            minimal,
            sound,
            last_reminder_time: last.as_deref(),
            question: (sid == "demo-question").then_some(DEMO_QUESTION),
            permission_cmd: (reason == Some("permission")).then_some(DEMO_COMMAND),
        })
    };
    let one = |k: &str| -> Option<Banner> {
        let f0 = DEMO_FOLDERS[0];
        Some(match k {
            "needs-you" => make(
                "demo-needs-you",
                &file(f0, "needs-you", 600, json!({})),
                1,
                false,
                false,
            ),
            "question" => make(
                "demo-question",
                &file(f0, "needs-you", 600, json!({})),
                1,
                false,
                false,
            ),
            "permission" => make(
                "demo-permission",
                &file(f0, "needs-you", 600, json!({"reason": "permission"})),
                1,
                false,
                false,
            ),
            "blocked" => make(
                "demo-blocked",
                &file(f0, "blocked", 600, json!({"next": DEMO_BLOCKER})),
                1,
                false,
                false,
            ),
            "reminder" => make(
                "demo-reminder",
                &file(f0, "needs-you", 1800, json!({})),
                2,
                false,
                false,
            ),
            "focus" => make(
                "demo-focus",
                &file(f0, "blocked", 5400, json!({"next": DEMO_BLOCKER})),
                3,
                true,
                false,
            ),
            "finished" => make(
                "demo-finished",
                &file(f0, "done", 0, json!({})),
                1,
                false,
                false,
            ),
            "minimal" => make(
                "demo-minimal",
                &file(f0, "needs-you", 600, json!({})),
                1,
                false,
                true,
            ),
            "several" => several_banner(
                &DEMO_FOLDERS
                    .iter()
                    .zip([1500_i64, 900, 300])
                    .map(|(f, w)| (f.to_string(), w))
                    .collect::<Vec<_>>(),
            )?,
            _ => return None,
        })
    };
    if kind == "all" {
        return DEMO_KINDS.iter().map(|k| one(k)).collect();
    }
    one(kind).map(|b| vec![b])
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

/// The `notify-send` arguments for a Linux banner (spec §3): app name
/// `Watchkeeper`, the Mac title as summary, `{mission} · waiting {wait}` as
/// body. `print_id` asks for the notification id (`-p`) and `replace` replaces
/// the session's earlier one (`-r`), the way GNOME and KDE honour; the
/// `x-canonical-private-synchronous` hint does the same on Ubuntu's older
/// notify-osd. `--` ends the options, so a folder starting with `-` stays text.
/// The banner with a Jump button is `linux_jump_args`.
pub fn linux_args(banner: &Banner, print_id: bool, replace: Option<u32>) -> Vec<String> {
    let mut a: Vec<String> = vec!["-a".into(), "Watchkeeper".into()];
    if print_id {
        a.push("-p".into());
        if let Some(id) = replace {
            a.push("-r".into());
            a.push(id.to_string());
        }
    }
    linux_tail(banner, a)
}

fn linux_tail(banner: &Banner, mut a: Vec<String>) -> Vec<String> {
    a.push("-h".into());
    a.push(format!(
        "string:x-canonical-private-synchronous:{}",
        banner.id
    ));
    a.push("--".into());
    a.push(banner.title.clone());
    a.push(banner.linux_body.clone());
    a
}

/// What this host's `notify-send --help` lists. The Jump button needs
/// `--action`; the id (`--print-id`) and replacing (`--replace-id`) are used
/// with it when listed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LinuxCaps {
    pub action: bool,
    pub print_id: bool,
    pub replace_id: bool,
}

impl LinuxCaps {
    pub fn from_help(help: &str) -> LinuxCaps {
        LinuxCaps {
            action: help.contains("--action"),
            print_id: help.contains("--print-id"),
            replace_id: help.contains("--replace-id"),
        }
    }

    /// Asks `notify-send --help` (5 s at most). Nothing is listed when it fails.
    pub fn probe(run: Runner) -> LinuxCaps {
        let help = run(
            &Spec {
                program: "notify-send",
                args: &["--help"],
                stdin: None,
                cwd: None,
                env: &[],
                quiet: false,
            },
            Duration::from_secs(5),
        )
        .unwrap_or_default();
        LinuxCaps::from_help(&String::from_utf8_lossy(&help))
    }
}

/// The key `notify-send` prints when the banner's Jump button is clicked.
pub const LINUX_JUMP: &str = "jump";

/// The `notify-send` arguments for a Linux banner with a Jump button (spec
/// §3 Actions): `linux_args` plus `-A jump=Jump`, with `-p` and `-r` as far as
/// `caps` lists them. This `notify-send` keeps running until the banner
/// closes, and prints `jump` when the button is clicked.
pub fn linux_jump_args(banner: &Banner, caps: LinuxCaps, replace: Option<u32>) -> Vec<String> {
    let mut a: Vec<String> = vec!["-a".into(), "Watchkeeper".into()];
    if caps.print_id {
        a.push("-p".into());
    }
    if let Some(id) = replace.filter(|_| caps.replace_id) {
        a.push("-r".into());
        a.push(id.to_string());
    }
    a.push("-A".into());
    a.push(format!("{LINUX_JUMP}=Jump"));
    linux_tail(banner, a)
}

/// Sends a Linux banner, replacing `replace` when given. `Some(id)` is the
/// new notification id when `notify-send` printed one; on a `notify-send`
/// without `-p`/`-r` (libnotify before 0.7.11, 2022) it sends again without them.
pub fn linux_banner(cx: &SendCtx, banner: &Banner, replace: Option<u32>) -> (bool, Option<u32>) {
    let run = |args: &[String]| {
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        (cx.run)(
            &Spec {
                program: "notify-send",
                args: &refs,
                stdin: None,
                cwd: None,
                env: &[],
                quiet: false,
            },
            Duration::from_secs(10),
        )
    };
    match run(&linux_args(banner, true, replace)) {
        Ok(out) => (
            true,
            String::from_utf8_lossy(&out).trim().parse::<u32>().ok(),
        ),
        Err(RunError::Failed) => (run(&linux_args(banner, false, None)).is_ok(), None),
        Err(_) => (false, None),
    }
}

/// A banner without the Mac app: `notify-send` on Linux, else AppleScript
/// (title and body only, spec §2).
pub fn desktop_banner_fallback(cx: &SendCtx, banner: &Banner) -> bool {
    if !cx.mac {
        return linux_banner(cx, banner, None).0;
    }
    let body = match (&banner.subtitle, banner.body.as_str()) {
        (Some(sub), b) if !sub.is_empty() && !b.is_empty() => format!("{sub} — {b}"),
        (Some(sub), _) if !sub.is_empty() => sub.clone(),
        (_, b) => b.to_string(),
    };
    // `banner.sound` is already the sound to play; `None` means silence.
    desktop_with_sound(
        cx,
        &banner.title,
        &body,
        Some(banner.sound.as_deref().unwrap_or("none")),
    )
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
    fn words_are_the_parts_of_the_message() {
        let w = words(&session(), S0 + 600, false);
        assert_eq!(
            (w.icon, w.what, w.folder.as_str(), w.ago.as_str()),
            ("✋", "needs you", "api", "10m")
        );
        assert_eq!(w.slack_mission.as_deref(), Some("fix flaky test"));
        assert_eq!(w.next.as_deref(), Some("choose A or B"));
        let mut f = session();
        f.insert("mission".into(), Value::Null);
        f.insert("mission_guess".into(), json!("a guess"));
        let w = words(&f, S0 + 600, false);
        assert_eq!(
            (w.mission.as_deref(), w.slack_mission),
            (Some("a guess"), None)
        );
        let w = words(&session(), S0 + 600, true);
        assert_eq!((w.mission, w.slack_mission, w.next), (None, None, None));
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

    /// The AppleScript fallback keeps a banner's sound, and its silence:
    /// a reminder or "several at once" (sound none) plays nothing.
    #[test]
    fn applescript_fallback_keeps_a_silent_banner_silent() {
        let rec = Rec::by_program(|_| Ok(vec![]));
        let run = |s: &Spec, t| rec.run(s, t);
        let d = tempdir();
        let cx = ctx(&run, d.path(), true, false);
        let several = several_banner(&[("api".into(), 600), ("docs".into(), 1200)]).unwrap();
        assert!(desktop_banner_fallback(&cx, &several));
        assert!(desktop_banner_fallback(&cx, &test_banner(Some("Ping"))));
        let c = rec.calls.borrow();
        assert_eq!(
            c[0].1[3],
            "display notification (item 2 of argv) with title (item 1 of argv)"
        );
        assert_eq!(c[0].1[6..], ["2 sessions need you", "docs 20m · api 10m"]);
        assert!(c[1].1[3].ends_with("sound name \"Ping\""), "{:?}", c[1].1);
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

    /// M3: a Keychain check that timed out or couldn't start is not known,
    /// never "no link"; `security` that runs and says no is "no link".
    #[test]
    fn slack_link_known_says_when_it_cannot_tell() {
        let d = with_secret(URL);
        let none = Rec::by_program(|_| Ok(vec![]));
        let run = |s: &Spec, t| none.run(s, t);
        assert_eq!(slack_link_known(&run, d.path(), false), Some(true));
        assert_eq!(slack_link_known(&run, tempdir().path(), false), Some(false));
        assert!(none.calls.borrow().is_empty());
        // Found; not found (exit 44 is `Failed`); timed out; no `security`.
        for (i, known) in [Some(true), Some(false), None, None]
            .into_iter()
            .enumerate()
        {
            let rec = Rec::by_program(move |_| match i {
                0 => Ok(b"attributes".to_vec()),
                1 => Err(RunError::Failed),
                2 => Err(RunError::TimedOut),
                _ => Err(RunError::NotFound),
            });
            let run = |s: &Spec, t| rec.run(s, t);
            assert_eq!(slack_link_known(&run, d.path(), true), known);
            let c = rec.calls.borrow();
            assert_eq!(c.len(), 1);
            assert!(!c[0].1.iter().any(|a| a == "-w" || a == "-g"));
        }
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

    /// Wait start of the `n2` sample sessions: 14:20 UTC, so the 90m step
    /// falls due at 15:50 (the board's "Last reminder at 15:50").
    const N2: i64 = 1_764_858_000;

    fn n2_session(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[allow(clippy::too_many_arguments)]
    fn n2_banner(
        sid: &str,
        file: &Map<String, Value>,
        now: i64,
        level: u32,
        focus: bool,
        minimal: bool,
        question: Option<&str>,
        cmd: Option<&str>,
        last: Option<&str>,
    ) -> Banner {
        banner_for_session(&BannerOpts {
            sid,
            file,
            now,
            level,
            focus,
            minimal,
            sound: Some("Glass"),
            last_reminder_time: last,
            question,
            permission_cmd: cmd,
        })
    }

    /// The `n2` board's sample data (test fixture only, CLAUDE.md rule 2)
    /// through the real composer: `(card, banner)` in board order.
    fn n2_cards() -> Vec<(&'static str, Banner)> {
        let docs = n2_session(json!({"cwd": "/work/docs", "state": "needs-you",
            "mission": "update API reference", "next": "approve the new endpoint table",
            "started_at": N2 - 1200, "updated_at": N2}));
        let billing = n2_session(json!({"cwd": "/work/billing", "state": "needs-you",
            "reason": "permission", "mission": "upgrade Stripe SDK",
            "started_at": N2 - 900, "updated_at": N2}));
        let infra = n2_session(json!({"cwd": "/work/infra", "state": "blocked",
            "mission": "nightly backup job", "next": "Needs S3 write access",
            "started_at": N2 - 4000, "updated_at": N2}));
        let web = n2_session(json!({"cwd": "/work/web-app", "state": "done",
            "mission": "fix login redirect", "next": "open the PR",
            "started_at": N2 - 3720, "updated_at": N2}));
        let steps = crate::steps::parse_steps("10:desktop,30:desktop+slack,90:desktop+slack+focus")
            .unwrap();
        let last =
            last_step_at(N2, &steps, 2).map(|at| crate::localtime::hm(&crate::localtime::utc(at)));
        vec![
            (
                "needs-you",
                n2_banner("s-docs", &docs, N2 + 600, 1, false, false, None, None, None),
            ),
            (
                "question",
                n2_banner(
                    "s-docs",
                    &docs,
                    N2 + 600,
                    1,
                    false,
                    false,
                    Some("Deprecate the old endpoints, or remove them?"),
                    None,
                    None,
                ),
            ),
            (
                "permission",
                n2_banner(
                    "s-billing",
                    &billing,
                    N2 + 600,
                    1,
                    false,
                    false,
                    None,
                    Some("npm run migrate -- --env=staging"),
                    None,
                ),
            ),
            (
                "blocked",
                n2_banner(
                    "s-infra",
                    &infra,
                    N2 + 600,
                    1,
                    false,
                    false,
                    None,
                    None,
                    None,
                ),
            ),
            (
                "reminder",
                n2_banner(
                    "s-docs",
                    &docs,
                    N2 + 1800,
                    2,
                    false,
                    false,
                    None,
                    None,
                    last.as_deref(),
                ),
            ),
            (
                "focus",
                n2_banner(
                    "s-infra",
                    &infra,
                    N2 + 5400,
                    3,
                    true,
                    false,
                    None,
                    None,
                    None,
                ),
            ),
            (
                "finished",
                n2_banner("s-web", &web, N2, 1, false, false, None, None, None),
            ),
            (
                "minimal",
                n2_banner(
                    "s-docs",
                    &docs,
                    N2 + 600,
                    1,
                    false,
                    true,
                    Some("hidden question"),
                    None,
                    None,
                ),
            ),
            (
                "several",
                several_banner(&[
                    ("docs".into(), 720),
                    ("billing".into(), 180),
                    ("infra".into(), 2460),
                ])
                .unwrap(),
            ),
        ]
    }

    #[test]
    fn banner_variants_match_spec_n2() {
        let words: Vec<[String; 6]> = n2_cards()
            .into_iter()
            .map(|(c, b)| {
                [
                    c.to_string(),
                    b.title,
                    b.subtitle.unwrap_or_default(),
                    b.body,
                    b.category,
                    b.level,
                ]
            })
            .collect();
        let want: Vec<[String; 6]> = [
            [
                "needs-you",
                "docs needs you",
                "update API reference",
                "Waiting 10m · Next: approve the new endpoint table",
                "WK_SESSION",
                "active",
            ],
            [
                "question",
                "docs needs you",
                "",
                "Deprecate the old endpoints, or remove them?",
                "WK_SESSION",
                "active",
            ],
            [
                "permission",
                "billing wants to run a command",
                "npm run migrate -- --env=staging",
                "upgrade Stripe SDK · waiting 10m",
                "WK_PERMISSION",
                "active",
            ],
            [
                "blocked",
                "infra is blocked",
                "nightly backup job",
                "Waiting 10m · Needs S3 write access",
                "WK_SESSION",
                "active",
            ],
            [
                "reminder",
                "docs is still waiting · 30m",
                "update API reference",
                "Last reminder at 15:50",
                "WK_SESSION",
                "passive",
            ],
            // The board writes "90m"; CLAUDE.md rule 10 writes 1h 30m.
            [
                "focus",
                "infra has waited 1h 30m",
                "",
                "nightly backup job · Needs S3 write access",
                "WK_SESSION",
                "time-sensitive",
            ],
            [
                "finished",
                "web-app finished",
                "fix login redirect",
                "Took 1h 2m · Next: open the PR",
                "WK_FINISHED",
                "passive",
            ],
            [
                "minimal",
                "docs needs you",
                "",
                "Waiting 10m",
                "WK_SESSION",
                "active",
            ],
            [
                "several",
                "3 sessions need you",
                "",
                "infra 41m · docs 12m · billing 3m",
                "WK_INFO",
                "active",
            ],
        ]
        .into_iter()
        .map(|r| r.map(String::from))
        .collect();
        assert_eq!(words, want);

        let cards = n2_cards();
        let get = |c: &str| cards.iter().find(|(k, _)| *k == c).unwrap().1.clone();
        let first = get("needs-you");
        assert_eq!(
            (first.id.as_str(), first.thread.as_str()),
            ("wk.s-docs", "wk.s-docs")
        );
        assert_eq!(first.sound.as_deref(), Some("Glass"));
        assert_eq!(first.linux_body, "update API reference · waiting 10m");
        assert_eq!(get("reminder").sound, None, "reminders are silent");
        assert_eq!(
            get("focus").sound.as_deref(),
            Some("Glass"),
            "a Through Focus step sounds"
        );
        assert_eq!(get("several").sound, None);
        assert_eq!(get("several").sid, None);
        assert_eq!(
            get("permission").state,
            "needs-you",
            "amber tile, not blocked"
        );
        assert_eq!(
            get("finished").linux_body,
            "fix login redirect · took 1h 2m"
        );
    }

    #[test]
    fn reminder_body_left_out_on_the_last_step() {
        let docs = n2_session(json!({"cwd": "/w/docs", "state": "needs-you",
            "mission": "m", "next": "n", "updated_at": N2}));
        let b = n2_banner("s", &docs, N2 + 5400, 3, false, false, None, None, None);
        assert_eq!(b.title, "docs is still waiting · 1h 30m");
        assert_eq!(b.subtitle.as_deref(), Some("m"));
        assert_eq!(b.body, "");
        let steps = crate::steps::parse_steps("10:desktop,30:desktop,90:desktop").unwrap();
        assert_eq!(last_step_at(N2, &steps, 1), Some(N2 + 5400));
        assert_eq!(last_step_at(N2, &steps, 2), Some(N2 + 5400));
        assert_eq!(last_step_at(N2, &steps, 3), None);
        assert_eq!(last_step_at(N2, &steps, 7), None);
        assert_eq!(last_step_at(N2, &[], 1), None);
        // "Last reminder" names the last step that reaches the Mac: a later
        // Slack-only step doesn't count, and the last Mac step is itself last.
        let slack_last = crate::steps::parse_steps("10:desktop,30:desktop,90:slack").unwrap();
        assert_eq!(last_step_at(N2, &slack_last, 1), Some(N2 + 1800));
        assert_eq!(last_step_at(N2, &slack_last, 2), None);
        let mixed = crate::steps::parse_steps("10:desktop,30:slack,60:desktop+slack").unwrap();
        assert_eq!(last_step_at(N2, &mixed, 1), Some(N2 + 3600));
        assert_eq!(last_step_at(N2, &mixed, 3), None);
        let none = crate::steps::parse_steps("10:slack").unwrap();
        assert_eq!(last_step_at(N2, &none, 1), None);
    }

    #[test]
    fn permission_only_with_reason_permission() {
        let mut f = n2_session(json!({"cwd": "/w/api", "state": "needs-you",
            "mission": "m", "updated_at": N2}));
        // A tool in flight without a permission prompt is a plain "needs you".
        let b = n2_banner("s", &f, N2 + 600, 1, false, false, None, Some("make"), None);
        assert_eq!(
            (b.title.as_str(), b.category.as_str()),
            ("api needs you", "WK_SESSION")
        );
        f.insert("reason".into(), json!("permission"));
        let b = n2_banner("s", &f, N2 + 600, 1, false, false, None, Some("make"), None);
        assert_eq!(b.title, "api wants to run a command");
        assert_eq!(b.subtitle.as_deref(), Some("make"));
        // A permission reminder keeps the mission as subtitle (spec §2 reminder row).
        let r = n2_banner(
            "s",
            &f,
            N2 + 1800,
            2,
            false,
            false,
            None,
            Some("make"),
            Some("15:50"),
        );
        assert_eq!(r.subtitle.as_deref(), Some("m"));
        assert_eq!(r.category, "WK_PERMISSION");
        // Minimal drops {cmd} and {mission}.
        let m = n2_banner("s", &f, N2 + 600, 1, false, true, None, Some("make"), None);
        assert_eq!((m.subtitle, m.body.as_str()), (None, "waiting 10m"));
    }

    #[test]
    fn several_needs_two_and_sorts_longest_first() {
        assert!(several_banner(&[("a".into(), 60)]).is_none());
        let b = several_banner(&[("b".into(), 60), ("a".into(), 3900)]).unwrap();
        assert_eq!(b.title, "2 sessions need you");
        assert_eq!(b.body, "a 1h 5m · b 1m");
        assert_eq!(
            (b.id.as_str(), b.category.as_str()),
            (SEVERAL_ID, "WK_INFO")
        );
    }

    fn n2_fixture_path() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../macos/Tests/WatchkeeperTests/Fixtures/n2-banners.json")
    }

    /// The Mac app's `n2` golden renders this file, so the board is drawn from
    /// the composer's own output. `UPDATE_FIXTURES=1` rewrites it.
    #[test]
    fn n2_fixture_is_the_composer_output() {
        let cards: Vec<Value> = n2_cards()
            .into_iter()
            .map(|(card, b)| json!({"card": card, "banner": b.to_json(), "linux_body": b.linux_body}))
            .collect();
        let text = format!(
            "{}\n",
            serde_json::to_string_pretty(&Value::from(cards)).unwrap()
        );
        let path = n2_fixture_path();
        if std::env::var("UPDATE_FIXTURES").as_deref() == Ok("1") {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &text).unwrap();
        }
        let stored = std::fs::read_to_string(&path).unwrap_or_default();
        assert_eq!(
            stored,
            text,
            "run with UPDATE_FIXTURES=1 to refresh {}",
            path.display()
        );
    }

    #[test]
    fn demo_uses_neutral_words_through_the_composer() {
        let now = 1_800_000_000;
        let all = demo_banners("all", Some("Ping"), now).unwrap();
        let kinds: Vec<&str> = all.iter().map(|b| b.kind.as_str()).collect();
        // "minimal" is a needs-you banner with folder-only words.
        let mut want = DEMO_KINDS;
        want[7] = "needs-you";
        assert_eq!(kinds, want);
        assert_eq!(
            (all[7].subtitle.as_deref(), all[7].body.as_str()),
            (None, "Waiting 10m")
        );
        for b in &all {
            for w in [
                "docs",
                "billing",
                "infra",
                "web-app",
                "update API reference",
                "15:50",
            ] {
                assert!(
                    !format!("{b:?}").contains(w),
                    "design sample data in --demo: {w}"
                );
            }
        }
        assert_eq!(all[0].title, "demo needs you");
        assert_eq!(all[2].title, "demo wants to run a command");
        assert_eq!(all[2].subtitle.as_deref(), Some(crate::copy::DEMO_COMMAND));
        assert_eq!(
            all[4].body,
            format!("Last reminder at {}", clock(now - 1800 + 5400).unwrap())
        );
        assert_eq!(all[8].title, "3 sessions need you");
        assert!(demo_banners("unknown", None, now).is_none());
        assert_eq!(demo_banners("several", None, now).unwrap().len(), 1);
    }

    #[test]
    fn linux_caps_come_from_the_help_text() {
        let full =
            "  -A, --action=[NAME=]Text...\n  -p, --print-id\n  -r, --replace-id=REPLACE_ID\n";
        assert_eq!(
            LinuxCaps::from_help(full),
            LinuxCaps {
                action: true,
                print_id: true,
                replace_id: true
            }
        );
        assert_eq!(
            LinuxCaps::from_help("  -u, --urgency=LEVEL\n"),
            LinuxCaps::default()
        );
        let rec = Rec::by_program(|_| Err(RunError::NotFound));
        let run = |s: &Spec, t| rec.run(s, t);
        assert_eq!(LinuxCaps::probe(&run), LinuxCaps::default());
        assert_eq!(rec.calls.borrow()[0].1, ["--help"]);
        // The probe reads stdout: a `quiet` run would throw the help away.
        let run = |s: &Spec, _t: Duration| -> Result<Vec<u8>, RunError> {
            if s.quiet {
                Ok(Vec::new())
            } else {
                Ok(full.as_bytes().to_vec())
            }
        };
        assert!(LinuxCaps::probe(&run).action);
    }

    #[test]
    fn linux_jump_args_exact() {
        let b = several_banner(&[("api".into(), 600), ("docs".into(), 60)]).unwrap();
        let all = LinuxCaps::from_help("--action --print-id --replace-id");
        assert_eq!(
            linux_jump_args(&b, all, Some(7)),
            [
                "-a",
                "Watchkeeper",
                "-p",
                "-r",
                "7",
                "-A",
                "jump=Jump",
                "-h",
                "string:x-canonical-private-synchronous:wk.several",
                "--",
                "2 sessions need you",
                "api 10m · docs 1m"
            ]
        );
        // Without `--replace-id` or `--print-id`, only what is listed.
        let action_only = LinuxCaps::from_help("--action");
        assert_eq!(
            linux_jump_args(&b, action_only, Some(7))[..4],
            ["-a", "Watchkeeper", "-A", "jump=Jump"]
        );
    }

    #[test]
    fn linux_banner_args_exact() {
        let b = n2_cards().remove(0).1;
        let rec = Rec::by_program(|_| Ok(b"17\n".to_vec()));
        let run = |s: &Spec, t| rec.run(s, t);
        let d = tempdir();
        let cx = ctx(&run, d.path(), false, false);
        assert_eq!(linux_banner(&cx, &b, None), (true, Some(17)));
        assert_eq!(linux_banner(&cx, &b, Some(17)), (true, Some(17)));
        let c = rec.calls.borrow();
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].0, "notify-send");
        assert_eq!(
            c[0].1,
            [
                "-a",
                "Watchkeeper",
                "-p",
                "-h",
                "string:x-canonical-private-synchronous:wk.s-docs",
                "--",
                "docs needs you",
                "update API reference · waiting 10m"
            ]
        );
        assert_eq!(
            c[1].1,
            [
                "-a",
                "Watchkeeper",
                "-p",
                "-r",
                "17",
                "-h",
                "string:x-canonical-private-synchronous:wk.s-docs",
                "--",
                "docs needs you",
                "update API reference · waiting 10m"
            ]
        );
    }

    #[test]
    fn linux_banner_without_replace_support_sends_plain() {
        let b = n2_cards().remove(0).1;
        let rec = Rec::by_program(|_| Err(RunError::Failed));
        let run = |s: &Spec, t| rec.run(s, t);
        let d = tempdir();
        assert_eq!(
            linux_banner(&ctx(&run, d.path(), false, false), &b, Some(3)),
            (false, None)
        );
        let c = rec.calls.borrow();
        assert_eq!(c.len(), 2, "one retry without -p/-r");
        assert_eq!(
            c[1].1,
            [
                "-a",
                "Watchkeeper",
                "-h",
                "string:x-canonical-private-synchronous:wk.s-docs",
                "--",
                "docs needs you",
                "update API reference · waiting 10m"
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
