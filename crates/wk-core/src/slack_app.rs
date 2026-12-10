//! Pure Slack App Mode Block Kit message builders per `spec/notifications.md` §4
//! and `docs/design/menubar/n3-slack-messages.html`.
//!
//! Privacy invariant: Slack never receives `mission_guess` (first prompt),
//! transcript text, `question`, command text, full paths (`cwd`), the session id, or
//! reply/approve buttons. The Mute button's value is an opaque token.

use crate::copy;
use crate::fmt::{age, clean};
use crate::jq::{alt, text};
use crate::localtime::{self, Tm};
use crate::sessions::{epoch, folder_name};
use serde_json::{json, Map, Value};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DigestEntry {
    pub folder: String,
    pub state: String,
    pub mission: String,
    pub next: Option<String>,
    pub still_open: bool,
}

pub fn esc(s: &str) -> String {
    clean(s)
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The terminal tab label, cleaned but without Slack's escaping.
fn terminal_label(file: &Map<String, Value>) -> Option<String> {
    file.get("terminal")
        .and_then(|v| v.get("label"))
        .and_then(Value::as_str)
        .map(clean)
        .filter(|s| !s.is_empty())
}

pub fn header_line(
    folder: &str,
    mission: Option<&str>,
    next: Option<&str>,
    state: &str,
    is_permission: bool,
    wait_str: &str,
    minimal: bool,
) -> String {
    let parts = HeaderParts {
        folder,
        mission,
        next,
        state,
        is_permission,
        wait_str,
        minimal,
    };
    header_text(&parts, true)
}

/// What a header line says, before any markup.
struct HeaderParts<'a> {
    folder: &'a str,
    mission: Option<&'a str>,
    next: Option<&'a str>,
    state: &'a str,
    is_permission: bool,
    wait_str: &'a str,
    minimal: bool,
}

/// The header line from its parts: with `markup`, Slack's (the folder in
/// bold, `&`, `<`, `>` escaped); without, plain words for the terminal app.
fn header_text(p: &HeaderParts, markup: bool) -> String {
    let word = |s: &str| if markup { esc(s) } else { clean(s) };
    let HeaderParts {
        folder,
        mission,
        next,
        state,
        is_permission,
        wait_str,
        minimal,
    } = *p;
    let (emoji, phrase) = if state == "done" {
        ("✅", copy::slack_finished(wait_str))
    } else if is_permission {
        ("✋", copy::slack_permission(wait_str))
    } else if state == "blocked" {
        ("⛔", copy::slack_blocked(wait_str))
    } else {
        ("✋", copy::slack_needs_you(wait_str))
    };

    let mut s = if markup {
        format!("{emoji} *{}*", word(folder))
    } else {
        format!("{emoji} {}", word(folder))
    };
    if !minimal {
        if let Some(m) = mission.map(word).filter(|m| !m.is_empty()) {
            s.push_str(" · ");
            s.push_str(&m);
        }
    }
    s.push_str(" — ");
    s.push_str(&phrase);

    if !minimal && !is_permission {
        if let Some(n) = next.map(word).filter(|n| !n.is_empty()) {
            s.push('\n');
            s.push_str(copy::SLACK_NEXT);
            s.push_str(&n);
        }
    }
    s
}

fn mute_actions_block(token: &str) -> Value {
    json!({
        "type": "actions",
        "elements": [{
            "type": "button",
            "text": {
                "type": "plain_text",
                "text": copy::SLACK_APP_MUTE_BUTTON,
            },
            "action_id": "mute_session",
            "value": token,
        }]
    })
}

fn context_block(text: &str) -> Value {
    json!({
        "type": "context",
        "elements": [{
            "type": "mrkdwn",
            "text": text,
        }]
    })
}

fn section_block(text: &str) -> Value {
    json!({
        "type": "section",
        "text": {
            "type": "mrkdwn",
            "text": text,
        }
    })
}

/// Whether a first ping for this session file carries the Mute button: a
/// session that needs you or is blocked, not a permission prompt or a finish.
pub fn takes_mute_button(file: &Map<String, Value>) -> bool {
    let state = text(file.get("state")).unwrap_or_default();
    state != "done" && text(file.get("reason")).as_deref() != Some("permission")
}

/// What a first ping says, from the session file: the parts both the
/// payload and the terminal app's preview are built from.
struct FirstPing {
    folder: String,
    state: &'static str,
    is_permission: bool,
    wait_str: String,
    mission: Option<String>,
    next: Option<String>,
    label: Option<String>,
}

impl FirstPing {
    fn of(file: &Map<String, Value>, now: i64, minimal: bool) -> Self {
        let get = |k: &str| file.get(k);
        let cwd = text(alt(get("cwd"), None)).unwrap_or_default();
        let folder = folder_name(&cwd).unwrap_or("session").to_string();
        let raw_state = text(get("state")).unwrap_or_else(|| "needs-you".to_string());
        let state = match raw_state.as_str() {
            "blocked" => "blocked",
            "done" => "done",
            _ => "needs-you",
        };
        let is_permission = state != "done" && text(get("reason")).as_deref() == Some("permission");
        let stamp = epoch(get("updated_at")).unwrap_or(now);
        let started_at = epoch(get("started_at")).unwrap_or(stamp);
        let wait_str = if state == "done" {
            age((now - started_at).max(0))
        } else {
            age((now - stamp).max(0))
        };
        let (mission, next) = if minimal {
            (None, None)
        } else {
            (
                text(alt(get("mission"), None)),
                text(alt(get("next"), None)),
            )
        };
        FirstPing {
            folder,
            state,
            is_permission,
            wait_str,
            mission,
            next,
            // Minimal is n3's "Folder only" sample: the header line only, with
            // no terminal tab line and no Mute button (RF-27, RF-27b).
            label: terminal_label(file).filter(|_| !minimal),
        }
    }

    fn header(&self, markup: bool, minimal: bool) -> String {
        header_text(
            &HeaderParts {
                folder: &self.folder,
                mission: self.mission.as_deref(),
                next: self.next.as_deref(),
                state: self.state,
                is_permission: self.is_permission,
                wait_str: &self.wait_str,
                minimal,
            },
            markup,
        )
    }

    /// The context line under the header, if any.
    fn context(&self, markup: bool) -> Option<String> {
        if self.state == "done" {
            Some(copy::SLACK_APP_FINISHED_CONTEXT.to_string())
        } else if self.is_permission {
            // No command text: Slack gets only what rule 4 lists (RF-16).
            Some(copy::SLACK_APP_PERMISSION_CONTEXT.to_string())
        } else {
            let word = |s: &str| if markup { esc(s) } else { s.to_string() };
            self.label
                .as_deref()
                .map(|l| copy::slack_terminal(&word(l)))
        }
    }
}

/// First ping payload (`chat.postMessage`) for needs-you, permission, blocked,
/// or finished. `mute` is the Mute button's token: `None` posts without the
/// button (rule 3: only while Socket Mode is connected); `minimal` never has it.
pub fn first_ping_payload(
    channel: &str,
    mute: Option<&str>,
    file: &Map<String, Value>,
    now: i64,
    minimal: bool,
) -> Value {
    let ping = FirstPing::of(file, now, minimal);
    let main_text = ping.header(true, minimal);
    let mut blocks = vec![section_block(&main_text)];
    if let Some(c) = ping.context(true) {
        blocks.push(context_block(&c));
    }
    if ping.state != "done" && !ping.is_permission {
        if let Some(token) = mute.filter(|_| !minimal && takes_mute_button(file)) {
            blocks.push(mute_actions_block(token));
        }
    }

    json!({
        "channel": channel,
        "text": main_text,
        "blocks": blocks,
        "unfurl_links": false,
        "unfurl_media": false,
    })
}

/// The first ping's words as plain lines, for the terminal app's preview
/// (M1): the same parts as `first_ping_payload`, without Slack's markup, and
/// without the Mute button, a control rather than words.
pub fn first_ping_lines(file: &Map<String, Value>, now: i64, minimal: bool) -> Vec<String> {
    let ping = FirstPing::of(file, now, minimal);
    let mut lines: Vec<String> = ping
        .header(false, minimal)
        .lines()
        .map(str::to_string)
        .collect();
    lines.extend(ping.context(false));
    lines
}

/// Thread reminder payload (`chat.postMessage` with `thread_ts`).
pub fn reminder_payload(
    channel: &str,
    thread_ts: &str,
    wait_secs: i64,
    last_reminder_hhmm: Option<&str>,
) -> Value {
    let text = copy::slack_reminder(&age(wait_secs.max(0)), last_reminder_hhmm);
    json!({
        "channel": channel,
        "thread_ts": thread_ts,
        "text": text,
        "unfurl_links": false,
        "unfurl_media": false,
    })
}

/// Edit payload (`chat.update`) when a session is answered.
#[allow(clippy::too_many_arguments)]
pub fn answered_update_payload(
    channel: &str,
    ts: &str,
    file: Option<&Map<String, Value>>,
    folder_fallback: &str,
    state: &str,
    is_permission: bool,
    first_wait_secs: i64,
    answered_hhmm: &str,
    total_wait_secs: i64,
    minimal: bool,
) -> Value {
    let cwd = file
        .and_then(|f| text(alt(f.get("cwd"), None)))
        .unwrap_or_default();
    let folder = folder_name(&cwd).unwrap_or(folder_fallback);
    let mission = if minimal {
        None
    } else {
        file.and_then(|f| text(alt(f.get("mission"), None)))
    };
    let next = if minimal {
        None
    } else {
        file.and_then(|f| text(alt(f.get("next"), None)))
    };
    let main_text = header_line(
        folder,
        mission.as_deref(),
        next.as_deref(),
        state,
        is_permission,
        &age(first_wait_secs.max(0)),
        minimal,
    );
    let chip = copy::slack_answered_chip(answered_hhmm, &age(total_wait_secs.max(0)));
    let blocks = vec![section_block(&main_text), context_block(&chip)];
    json!({
        "channel": channel,
        "ts": ts,
        "text": format!("{main_text}\n{chip}"),
        "blocks": blocks,
    })
}

/// Thread reply payload (`chat.postMessage`) when a session is answered.
pub fn answered_thread_payload(channel: &str, thread_ts: &str, total_wait_secs: i64) -> Value {
    let text = copy::slack_answered_reply(&age(total_wait_secs.max(0)));
    json!({
        "channel": channel,
        "thread_ts": thread_ts,
        "text": text,
        "unfurl_links": false,
        "unfurl_media": false,
    })
}

/// Edit payload (`chat.update`) when `Mute this session` is clicked in Slack.
pub fn muted_update_payload(
    channel: &str,
    ts: &str,
    original_text: Option<&str>,
    file: Option<&Map<String, Value>>,
    folder_fallback: &str,
    now: i64,
    minimal: bool,
) -> Value {
    let main_text = original_text
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| match file {
            Some(f) => {
                let cwd = text(alt(f.get("cwd"), None)).unwrap_or_default();
                let folder = folder_name(&cwd).unwrap_or(folder_fallback);
                let state = text(f.get("state")).unwrap_or_else(|| "needs-you".into());
                let stamp = epoch(f.get("updated_at")).unwrap_or(now);
                let mission = if minimal {
                    None
                } else {
                    text(alt(f.get("mission"), None))
                };
                let next = if minimal {
                    None
                } else {
                    text(alt(f.get("next"), None))
                };
                header_line(
                    folder,
                    mission.as_deref(),
                    next.as_deref(),
                    &state,
                    false,
                    &age((now - stamp).max(0)),
                    minimal,
                )
            }
            None => copy::slack_muted_fallback(&esc(folder_fallback)),
        });

    let blocks = vec![
        section_block(&main_text),
        context_block(copy::SLACK_APP_MUTED_CONTEXT),
    ];
    json!({
        "channel": channel,
        "ts": ts,
        "text": format!("{main_text}\n{}", copy::SLACK_APP_MUTED_CONTEXT),
        "blocks": blocks,
    })
}

/// Daily summary payload (`chat.postMessage`) per `spec/notifications.md` §4 & `n3`.
pub fn digest_payload(
    channel: &str,
    tm: &Tm,
    digest_hhmm: &str,
    entries: &[DigestEntry],
    minimal: bool,
) -> Value {
    let total = entries.len();
    let open = entries.iter().filter(|e| e.still_open).count();
    let done = total.saturating_sub(open);
    let header = copy::slack_digest_header(&localtime::short_day_date(tm), total, done, open);

    let mut lines = Vec::with_capacity(entries.len());
    for e in entries {
        // Not still open: the session finished or ended.
        let emoji = if !e.still_open {
            "✅"
        } else if e.state == "blocked" {
            "⛔"
        } else {
            "✋"
        };
        let mut line = format!("{emoji} *{}*", esc(&e.folder));
        if !minimal {
            let mission = esc(&e.mission);
            if !mission.is_empty() {
                line.push_str(" — ");
                line.push_str(&mission);
            }
            if e.still_open {
                line.push_str(copy::SLACK_DIGEST_STILL_OPEN);
            } else if let Some(next) = e.next.as_deref().map(esc).filter(|n| !n.is_empty()) {
                line.push_str(" → ");
                line.push_str(&next);
            }
        } else if e.still_open {
            line.push_str(copy::SLACK_DIGEST_STILL_OPEN);
        }
        lines.push(line);
    }

    let body = lines.join("\n");
    let footer = copy::slack_digest_footer(digest_hhmm);

    let mut blocks = vec![section_block(&header)];
    if !body.is_empty() {
        // Keep section block text <= 3000 chars for Slack Block Kit.
        let mut chunk = String::new();
        for l in &lines {
            if !chunk.is_empty() && chunk.len() + 1 + l.len() > 2800 {
                blocks.push(section_block(&chunk));
                chunk.clear();
            }
            if !chunk.is_empty() {
                chunk.push('\n');
            }
            chunk.push_str(l);
        }
        if !chunk.is_empty() {
            blocks.push(section_block(&chunk));
        }
    }
    blocks.push(context_block(&footer));

    let fallback = if body.is_empty() {
        header
    } else {
        format!("{header}\n{body}")
    };

    json!({
        "channel": channel,
        "text": fallback,
        "blocks": blocks,
        "unfurl_links": false,
        "unfurl_media": false,
    })
}

pub fn test_message_payload(channel: &str) -> Value {
    json!({
        "channel": channel,
        "text": copy::TEST_SLACK,
        "unfurl_links": false,
        "unfurl_media": false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_764_858_600;
    const TOKEN: &str = "0123456789abcdef0123456789abcdef";

    /// M1: the terminal app's preview gets the first ping's words from the
    /// same parts as the payload, without Slack's markup: a `*` or `&` in a
    /// name stays as it is.
    #[test]
    fn first_ping_lines_are_the_payload_words_without_markup() {
        let f = file_map(
            json!({"cwd": "/w/a*b", "state": "needs-you", "reason": "question",
            "mission": "fix <auth> & tests", "next": "run *all*",
            "terminal": {"label": "iTerm2 · tab 3"}, "updated_at": NOW - 600}),
        );
        assert_eq!(
            first_ping_lines(&f, NOW, false),
            [
                "✋ a*b · fix <auth> & tests — needs you, waiting 10m",
                "Next: run *all*",
                "In iTerm2 · tab 3",
            ]
        );
        assert_eq!(
            first_ping_lines(&f, NOW, true),
            ["✋ a*b — needs you, waiting 10m"]
        );
        let p = file_map(
            json!({"cwd": "/w/a*b", "state": "needs-you", "reason": "permission",
            "mission": "m", "next": "n", "updated_at": NOW - 600}),
        );
        assert_eq!(
            first_ping_lines(&p, NOW, false),
            [
                "✋ a*b · m — wants to run a command, waiting 10m",
                copy::SLACK_APP_PERMISSION_CONTEXT,
            ]
        );
        // The payload says the same words, with the markup.
        let payload = first_ping_payload("C1", None, &f, NOW, false);
        assert_eq!(
            payload["text"],
            "✋ *a*b* · fix &lt;auth&gt; &amp; tests — needs you, waiting 10m\nNext: run *all*"
        );
        assert_eq!(
            payload["blocks"][1]["elements"][0]["text"],
            "In iTerm2 · tab 3"
        );
    }

    fn file_map(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn first_ping_variants_match_n3_and_hide_private_data() {
        let docs = file_map(json!({
            "cwd": "/private/secret/path/docs",
            "state": "needs-you",
            "reason": "question",
            "mission": "update API reference",
            "next": "approve the new endpoint table",
            "mission_guess": "TOP SECRET PROMPT",
            "question": "PRIVATE TRANSCRIPT QUESTION?",
            "updated_at": NOW - 600,
            "terminal": { "label": "iTerm2 · tab 3" }
        }));
        let p = first_ping_payload("C1234567", Some(TOKEN), &docs, NOW, false);
        let serialized = p.to_string();
        assert!(!serialized.contains("TOP SECRET PROMPT"));
        assert!(!serialized.contains("PRIVATE TRANSCRIPT"));
        assert!(!serialized.contains("/private/secret/path"));
        assert!(!serialized.contains("Allow"));
        assert!(!serialized.contains("Reply"));
        assert_eq!(p["channel"], "C1234567");
        assert_eq!(
            p["blocks"][0]["text"]["text"],
            "✋ *docs* · update API reference — needs you, waiting 10m\nNext: approve the new endpoint table"
        );
        assert_eq!(p["blocks"][1]["elements"][0]["text"], "In iTerm2 · tab 3");
        assert_eq!(
            p["blocks"][2]["elements"][0]["text"]["text"],
            "Mute this session"
        );
        assert_eq!(p["blocks"][2]["elements"][0]["action_id"], "mute_session");
        assert_eq!(p["blocks"][2]["elements"][0]["value"], TOKEN);

        // Without a live socket there is no button (rule 3).
        let no_socket = first_ping_payload("C1234567", None, &docs, NOW, false);
        assert_eq!(no_socket["blocks"].as_array().unwrap().len(), 2);
        assert!(!no_socket.to_string().contains("mute_session"));

        let blocked = file_map(json!({
            "cwd": "/home/u/infra",
            "state": "blocked",
            "mission": "nightly backup job",
            "next": "needs S3 write access",
            "updated_at": NOW - 600,
            "terminal": { "label": "tmux work:3" }
        }));
        let pb = first_ping_payload("C1234567", Some(TOKEN), &blocked, NOW, false);
        assert_eq!(
            pb["blocks"][0]["text"]["text"],
            "⛔ *infra* · nightly backup job — blocked, waiting 10m\nNext: needs S3 write access"
        );
        assert_eq!(pb["blocks"][1]["elements"][0]["text"], "In tmux work:3");
        assert_eq!(pb["blocks"][2]["type"], "actions");

        let perm = file_map(json!({
            "cwd": "/home/u/billing",
            "state": "needs-you",
            "reason": "permission",
            "mission": "upgrade Stripe SDK",
            "permission_command": "npm run migrate -- --env=staging",
            "tool_input": { "command": "rm -rf ./build && make deploy" },
            "updated_at": NOW - 600,
        }));
        let pp = first_ping_payload("C1234567", Some(TOKEN), &perm, NOW, false);
        assert_eq!(
            pp["blocks"][0]["text"]["text"],
            "✋ *billing* · upgrade Stripe SDK — wants to run a command, waiting 10m"
        );
        // Slack never carries command text (rule 4, RF-16): header and context only.
        let sent = pp.to_string();
        assert!(!sent.contains("npm run migrate"), "{sent}");
        assert!(!sent.contains("make deploy"), "{sent}");
        assert_eq!(pp["blocks"].as_array().unwrap().len(), 2, "{pp}");
        assert_eq!(
            pp["blocks"][1]["elements"][0]["text"],
            "Permission prompts are answered on your computer, never from Slack."
        );

        let done = file_map(json!({
            "cwd": "/home/u/web-app",
            "state": "done",
            "mission": "fix login redirect",
            "next": "open the PR",
            "started_at": NOW - 3720,
            "updated_at": NOW,
        }));
        let pd = first_ping_payload("C1234567", Some(TOKEN), &done, NOW, false);
        assert_eq!(
            pd["blocks"][0]["text"]["text"],
            "✅ *web-app* · fix login redirect — finished after 1h 2m\nNext: open the PR"
        );
        assert_eq!(
            pd["blocks"][1]["elements"][0]["text"],
            "Sent because \"finishes\" is turned on"
        );
        assert_eq!(pd["blocks"].as_array().unwrap().len(), 2);

        // Minimal mode hides mission, next, and permission command, and escapes <!channel>
        let min_p = first_ping_payload("C1234567", Some(TOKEN), &docs, NOW, true);
        assert_eq!(
            min_p["blocks"][0]["text"]["text"],
            "✋ *docs* — needs you, waiting 10m"
        );
        // RF-27b: minimal is n3's "Folder only" sample, the header line
        // only: no terminal tab line and no Mute button, even with a token.
        assert_eq!(
            min_p["blocks"],
            json!([section_block("✋ *docs* — needs you, waiting 10m")]),
            "{min_p}"
        );
        assert_eq!(min_p["text"], "✋ *docs* — needs you, waiting 10m");
        assert!(!min_p.to_string().contains(TOKEN), "{min_p}");
        let min_blocked = first_ping_payload("C1234567", Some(TOKEN), &blocked, NOW, true);
        assert_eq!(
            min_blocked["blocks"],
            json!([section_block("⛔ *infra* — blocked, waiting 10m")]),
            "{min_blocked}"
        );
        assert!(!min_blocked.to_string().contains("tmux"), "{min_blocked}");
        let min_perm = first_ping_payload("C1234567", Some(TOKEN), &perm, NOW, true);
        assert_eq!(
            min_perm["blocks"][0]["text"]["text"],
            "✋ *billing* — wants to run a command, waiting 10m"
        );
        assert!(!min_perm.to_string().contains("npm run migrate"));
    }

    #[test]
    fn a_permission_prompt_never_sends_a_file_path() {
        let edit = file_map(json!({
            "cwd": "/home/u/billing",
            "state": "needs-you",
            "reason": "permission",
            "mission": "upgrade Stripe SDK",
            "tool_input": { "file_path": "/home/u/billing/src/secret-plan.rs" },
            "updated_at": NOW - 600,
        }));
        let p = first_ping_payload("C1234567", Some(TOKEN), &edit, NOW, false);
        assert!(!p.to_string().contains("secret-plan"), "{p}");
        assert!(!p.to_string().contains("/home/u"), "{p}");
        let blocks = p["blocks"].as_array().unwrap();
        assert_eq!(blocks.len(), 2, "header and context only: {p}");
    }

    #[test]
    fn reminder_answered_muted_and_digest_formats() {
        let r1 = reminder_payload("C1", "100.1", 1800, Some("15:50"));
        assert_eq!(r1["thread_ts"], "100.1");
        assert_eq!(r1["text"], "Still waiting · 30m. Last reminder at 15:50.");
        let r2 = reminder_payload("C1", "100.1", 5400, None);
        assert_eq!(r2["text"], "Still waiting · 1h 30m.");

        let docs = file_map(json!({
            "cwd": "/u/docs",
            "mission": "<!channel> & co",
            "next": "ship it",
            "mission_guess": "NEVER"
        }));
        let up = answered_update_payload(
            "C1",
            "100.1",
            Some(&docs),
            "docs",
            "needs-you",
            false,
            600,
            "14:58",
            2280,
            false,
        );
        assert!(!up.to_string().contains("NEVER"));
        assert_eq!(
            up["blocks"][0]["text"]["text"],
            "✋ *docs* · &lt;!channel&gt; &amp; co — needs you, waiting 10m\nNext: ship it"
        );
        assert_eq!(
            up["blocks"][1]["elements"][0]["text"],
            "✓ Answered at 14:58, after 38m"
        );
        let th = answered_thread_payload("C1", "100.1", 2280);
        assert_eq!(
            th["text"],
            "✅ Answered after 38m. No more pings for this one."
        );

        let mu = muted_update_payload(
            "C1",
            "100.1",
            Some("⛔ *infra* · backup — blocked, waiting 10m"),
            None,
            "infra",
            NOW,
            false,
        );
        assert_eq!(
            mu["blocks"][1]["elements"][0]["text"],
            copy::SLACK_APP_MUTED_CONTEXT
        );
        assert_eq!(mu["blocks"].as_array().unwrap().len(), 2);

        let tm = Tm {
            year: 2025,
            month: 12,
            day: 4,
            hour: 18,
            minute: 0,
            second: 0,
            weekday: 5,
        };
        let entries = vec![
            DigestEntry {
                folder: "api".into(),
                state: "done".into(),
                mission: "fix flaky test".into(),
                next: Some("open the PR".into()),
                still_open: false,
            },
            DigestEntry {
                folder: "mobile".into(),
                state: "blocked".into(),
                mission: "push token refresh".into(),
                next: Some("ignored".into()),
                still_open: true,
            },
            // An ended session, as the hook and the logbook write it.
            DigestEntry {
                folder: "infra".into(),
                state: "ended".into(),
                mission: "terraform plan for staging".into(),
                next: Some("apply after review".into()),
                still_open: false,
            },
        ];
        let dig = digest_payload("C1", &tm, "18:00", &entries, false);
        assert_eq!(
            dig["blocks"][0]["text"]["text"],
            "📓 *Logbook · Fri 4 Dec* — 3 sessions, 2 done, 1 still open"
        );
        assert_eq!(
            dig["blocks"][1]["text"]["text"],
            "✅ *api* — fix flaky test → open the PR\n⛔ *mobile* — push token refresh · still open\n✅ *infra* — terraform plan for staging → apply after review"
        );
        assert_eq!(
            dig["blocks"][2]["elements"][0]["text"],
            "Daily summary at 18:00 · turn it off in Settings › Logbook"
        );
    }
}
