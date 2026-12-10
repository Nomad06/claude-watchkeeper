//! Ping messages and the senders: desktop through `osascript` or `notify-send`,
//! Slack through `curl`. Tools are called by bare name so `PATH` decides; the
//! Slack link goes to `curl` on stdin only and is never logged.

use crate::fmt::{age, clean};
use crate::jq::{alt, text};
use crate::proc::{RunError, Runner, Spec};
use crate::sessions::folder_name;
use crate::steps::Channel;
use serde_json::{Map, Value};
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub title: String,
    pub body: String,
    pub slack: String,
}

pub struct SendCtx<'a> {
    pub run: Runner<'a>,
    pub root: &'a Path,
    pub mac: bool,
    pub keychain: bool,
}

const KEYCHAIN_SERVICE: &str = "claude-watchkeeper";
const SLACK_SECRET: &str = "slack-webhook";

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

/// Whether the Slack link exists, without reading it: `security` without `-w`
/// (the Keychain), or the secret file.
pub fn slack_linked(run: Runner, root: &Path, keychain: bool) -> bool {
    if !keychain {
        return root.join("secrets").join(SLACK_SECRET).is_file();
    }
    run(
        &Spec {
            program: "security",
            args: &[
                "find-generic-password",
                "-s",
                KEYCHAIN_SERVICE,
                "-a",
                SLACK_SECRET,
            ],
            stdin: None,
            cwd: None,
            env: &[],
        },
        Duration::from_secs(2),
    )
    .is_ok()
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

pub fn desktop(cx: &SendCtx, title: &str, body: &str) -> bool {
    let t = Duration::from_secs(10);
    let r = if cx.mac {
        (cx.run)(
            &Spec {
                program: "osascript",
                args: &[
                    "-e",
                    "on run argv",
                    "-e",
                    "display notification (item 2 of argv) with title (item 1 of argv) sound name \"Glass\"",
                    "-e",
                    "end run",
                    title,
                    body,
                ],
                stdin: None,
                cwd: None,
                env: &[],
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
            },
            t,
        )
    };
    r.is_ok()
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
    use crate::testutil::tempdir;
    use serde_json::json;
    use std::cell::RefCell;

    const S0: i64 = 1_764_847_920;
    const URL: &str = "https://hooks.slack.com/services/T000/B000/secretTOKEN";

    type Call = (String, Vec<String>, Option<Vec<u8>>);
    type Answer = Box<dyn Fn(&str) -> Result<Vec<u8>, RunError>>;

    struct Rec {
        calls: RefCell<Vec<Call>>,
        answer: Answer,
    }

    impl Rec {
        fn new(answer: impl Fn(&str) -> Result<Vec<u8>, RunError> + 'static) -> Rec {
            Rec {
                calls: RefCell::new(Vec::new()),
                answer: Box::new(answer),
            }
        }
        fn run(&self, s: &Spec, _t: Duration) -> Result<Vec<u8>, RunError> {
            self.calls.borrow_mut().push((
                s.program.to_string(),
                s.args.iter().map(|a| a.to_string()).collect(),
                s.stdin.map(|b| b.to_vec()),
            ));
            (self.answer)(s.program)
        }
    }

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
        let rec = Rec::new(|_| Ok(vec![]));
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
        let rec = Rec::new(|_| Ok(vec![]));
        let run = |s: &Spec, t| rec.run(s, t);
        let d = tempdir();
        assert!(desktop(&ctx(&run, d.path(), false, false), "T", "B"));
        assert_eq!(rec.calls.borrow()[0].0, "notify-send");
        assert_eq!(rec.calls.borrow()[0].1, ["T", "B"]);
        let missing = Rec::new(|_| Err(RunError::NotFound));
        let run = |s: &Spec, t| missing.run(s, t);
        assert!(!desktop(&ctx(&run, d.path(), false, false), "T", "B"));
    }

    #[test]
    fn slack_url_never_in_argv() {
        let d = with_secret(URL);
        let rec = Rec::new(|_| Ok(b"200".to_vec()));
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
            let rec = Rec::new(|_| Ok(b"200".to_vec()));
            let run = |s: &Spec, t| rec.run(s, t);
            assert!(!slack(&ctx(&run, d.path(), false, false), "x"), "{bad}");
            assert!(rec.calls.borrow().is_empty(), "{bad}");
        }
        let d = tempdir();
        let rec = Rec::new(|_| Ok(b"200".to_vec()));
        let run = |s: &Spec, t| rec.run(s, t);
        assert!(!slack(&ctx(&run, d.path(), false, false), "x"));
        assert!(rec.calls.borrow().is_empty());
    }

    #[test]
    fn slack_needs_200() {
        let d = with_secret(URL);
        let rec = Rec::new(|_| Ok(b"404".to_vec()));
        let run = |s: &Spec, t| rec.run(s, t);
        assert!(!slack(&ctx(&run, d.path(), false, false), "x"));
        let rec = Rec::new(|_| Err(RunError::Failed));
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
        let rec = Rec::new(|_| Ok(format!("{URL}\n").into_bytes()));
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
        let none = Rec::new(|_| Ok(vec![]));
        let run = |s: &Spec, t| none.run(s, t);
        assert!(slack_linked(&run, d.path(), false));
        assert!(!slack_linked(&run, tempdir().path(), false));
        assert!(none.calls.borrow().is_empty());

        let found = Rec::new(|_| Ok(b"attributes".to_vec()));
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
        let missing = Rec::new(|_| Err(RunError::Failed));
        let run = |s: &Spec, t| missing.run(s, t);
        assert!(!slack_linked(&run, d.path(), true));
    }

    #[test]
    fn send_reports_each_channel() {
        let d = with_secret(URL);
        let rec = Rec::new(|p| {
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
}
