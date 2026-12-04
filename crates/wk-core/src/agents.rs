//! `claude agents --json`: Claude Code's list of live sessions.

use crate::problems::{self, Problem};
use crate::proc::{run, RunError};
use serde_json::Value;
use std::time::Duration;

/// The longest `claude agents --json` may take.
pub const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
pub struct Agent {
    pub sid: String,
    pub pid: Option<u32>,
    pub name: Option<String>,
    pub cwd: Option<String>,
    pub short: Option<String>,
    pub status: String,
}

/// `WATCHKEEPER_CLAUDE` when it is set and not empty, else `claude`.
pub fn claude_program(env: &dyn Fn(&str) -> Option<String>) -> String {
    env("WATCHKEEPER_CLAUDE")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "claude".to_string())
}

/// Runs `<claude> agents --json` within `timeout`.
pub fn fetch(claude: &str, timeout: Duration) -> Result<Vec<Agent>, Problem> {
    match run(claude, &["agents", "--json"], timeout) {
        Ok(out) => parse(&out),
        Err(RunError::NotFound) => Err(problems::claude_missing()),
        Err(RunError::Failed | RunError::TimedOut) => Err(problems::claude_cannot_list()),
    }
}

/// Reads the `claude agents --json` output the way the menu script does (lines 51 and 70-81).
pub fn parse(json: &[u8]) -> Result<Vec<Agent>, Problem> {
    let Ok(Value::Array(items)) = serde_json::from_slice::<Value>(json) else {
        return Err(problems::claude_cannot_list());
    };
    Ok(items.iter().filter_map(agent).collect())
}

fn agent(v: &Value) -> Option<Agent> {
    let sid = v.get("sessionId")?.as_str().filter(|s| !s.is_empty())?;
    let pid = v
        .get("pid")
        .and_then(Value::as_u64)
        .filter(|&p| p >= 1)
        .and_then(|p| u32::try_from(p).ok());
    let short = v
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| is_short_id(s))
        .map(String::from);
    let status = text(alt(v.get("status"), v.get("state"))).unwrap_or_else(|| "unknown".into());
    Some(Agent {
        sid: sid.to_string(),
        pid,
        name: text(v.get("name")),
        cwd: v.get("cwd").and_then(Value::as_str).map(String::from),
        short,
        status,
    })
}

/// `[A-Za-z0-9._-]+`
fn is_short_id(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// jq truthiness: everything except null and false.
fn truthy(v: &Value) -> bool {
    !matches!(v, Value::Null | Value::Bool(false))
}

/// jq `a // b` for two lookups.
pub(crate) fn alt<'a>(a: Option<&'a Value>, b: Option<&'a Value>) -> Option<&'a Value> {
    a.filter(|v| truthy(v)).or(b.filter(|v| truthy(v)))
}

/// jq `tostring` of a value `//` keeps: `None` when missing, null or false.
pub(crate) fn text(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::Null | Value::Bool(false) => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::tempdir;
    use std::path::Path;
    use std::process::Command;
    use std::time::Instant;

    /// A fake `claude`. A child process writes it, so no other test thread can
    /// hold it open for writing when it runs (exec would fail with ETXTBSY).
    fn script(dir: &Path, name: &str, body: &str) -> String {
        let p = dir.join(name);
        let ok = Command::new("/bin/sh")
            .args([
                "-c",
                "printf '%s\\n' \"$1\" >\"$2\" && chmod 755 \"$2\"",
                "sh",
            ])
            .arg(format!("#!/bin/sh\n{body}"))
            .arg(&p)
            .status()
            .unwrap()
            .success();
        assert!(ok);
        p.to_str().unwrap().to_string()
    }

    #[test]
    fn agents_shape_change() {
        for bad in [&b"{\"sessions\":[]}"[..], b"not json", b""] {
            let e = parse(bad).unwrap_err();
            assert_eq!(
                e.id,
                "claude_cannot_list",
                "{:?}",
                String::from_utf8_lossy(bad)
            );
        }
        let a = parse(b"[1, {\"name\":\"x\"}, {\"sessionId\":\"a\"}]").unwrap();
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].sid, "a");
        assert_eq!(a[0].status, "unknown");
        assert_eq!(
            (a[0].pid, a[0].name.as_deref(), a[0].cwd.as_deref()),
            (None, None, None)
        );
        assert_eq!(a[0].short, None);
    }

    #[test]
    fn agent_fields() {
        let a = parse(
            br#"[{"sessionId":"","status":"busy"},
                 {"sessionId":7},
                 {"sessionId":"s1","pid":0,"state":"blocked","id":"a b","name":"n","cwd":"/w/p"},
                 {"sessionId":"s2","pid":101,"status":"idle","state":"blocked","id":"abcd1234"},
                 {"sessionId":"s3","pid":-4,"status":null,"state":"waiting","id":""},
                 {"sessionId":"s4","pid":1.5,"id":"ok.v-1_2"}]"#,
        )
        .unwrap();
        let sids: Vec<&str> = a.iter().map(|x| x.sid.as_str()).collect();
        assert_eq!(sids, ["s1", "s2", "s3", "s4"]);
        assert_eq!(
            (a[0].pid, a[0].status.as_str(), a[0].short.as_deref()),
            (None, "blocked", None)
        );
        assert_eq!(
            (a[0].name.as_deref(), a[0].cwd.as_deref()),
            (Some("n"), Some("/w/p"))
        );
        assert_eq!(
            (a[1].pid, a[1].status.as_str(), a[1].short.as_deref()),
            (Some(101), "idle", Some("abcd1234"))
        );
        assert_eq!(
            (a[2].pid, a[2].status.as_str(), a[2].short.as_deref()),
            (None, "waiting", None)
        );
        assert_eq!((a[3].pid, a[3].short.as_deref()), (None, Some("ok.v-1_2")));
    }

    #[test]
    fn agents_fetch_errors() {
        let e = fetch("/nonexistent/claude", Duration::from_secs(2)).unwrap_err();
        assert_eq!(e.id, "claude_missing");

        let d = tempdir();
        let slow = script(d.path(), "slow", "sleep 30");
        let t = Instant::now();
        let e = fetch(&slow, Duration::from_millis(300)).unwrap_err();
        assert_eq!(e.id, "claude_cannot_list");
        assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());

        let fails = script(d.path(), "fails", "exit 1");
        let e = fetch(&fails, Duration::from_secs(5)).unwrap_err();
        assert_eq!(e.id, "claude_cannot_list");

        let ok = script(
            d.path(),
            "ok",
            "[ \"$1 $2\" = \"agents --json\" ] || exit 1\necho '[{\"sessionId\":\"s-1\",\"status\":\"busy\"}]'",
        );
        let a = fetch(&ok, Duration::from_secs(5)).unwrap();
        assert_eq!((a.len(), a[0].status.as_str()), (1, "busy"));
    }

    #[test]
    fn claude_program_env() {
        let with = |v: Option<&'static str>| claude_program(&move |_| v.map(String::from));
        assert_eq!(with(Some("/opt/fake/claude")), "/opt/fake/claude");
        assert_eq!(with(Some("")), "claude");
        assert_eq!(with(None), "claude");
        assert_eq!(TIMEOUT, Duration::from_secs(10));
    }
}
