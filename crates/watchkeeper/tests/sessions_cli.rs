mod common;

use common::{fixture, Fixture};
use serde_json::Value;
use std::path::Path;

const SPEC: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../docs/build/spec/states-and-data.md"
);

fn sessions(fx: &Fixture, tweak: impl FnOnce(&mut std::process::Command)) -> Vec<Value> {
    let mut c = fx.cmd(&["sessions", "--json"]);
    tweak(&mut c);
    let o = c.output().unwrap();
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    match serde_json::from_slice(&o.stdout).unwrap() {
        Value::Array(a) => a,
        other => panic!("not an array: {other}"),
    }
}

fn pretty(text: &str) -> String {
    serde_json::to_string_pretty(&serde_json::from_str::<Value>(text).unwrap()).unwrap()
}

#[test]
fn sessions_json_golden() {
    let fx = fixture();
    let o = fx.cmd(&["sessions", "--json"]).output().unwrap();
    assert_eq!(o.status.code(), Some(0));
    let expected = std::fs::read_to_string(fx.dir.join("expected/sessions.json")).unwrap();
    let mut want: Value = serde_json::from_str(&expected).unwrap();
    if cfg!(target_os = "macos") {
        want[0]["capabilities"]["jump"] = serde_json::json!("iterm2");
    }
    assert_eq!(
        pretty(&String::from_utf8(o.stdout).unwrap()),
        serde_json::to_string_pretty(&want).unwrap()
    );
}

#[test]
fn sessions_flag_is_optional() {
    let fx = fixture();
    let a = fx.cmd(&["sessions"]).output().unwrap();
    let b = fx.cmd(&["sessions", "--json"]).output().unwrap();
    assert_eq!(a.status.code(), Some(0));
    assert_eq!(a.stdout, b.stdout);
}

/// The first json block under `## 4.` of the spec.
fn spec_example() -> Value {
    let text = std::fs::read_to_string(SPEC).unwrap();
    let after = &text[text.find("\n## 4.").expect("## 4. heading")..];
    let start = after.find("```json\n").expect("json block") + "```json\n".len();
    let block = &after[start..];
    serde_json::from_str(&block[..block.find("\n```").unwrap()]).unwrap()
}

fn kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn is_subsequence(sub: &[&String], of: &[&String]) -> bool {
    let mut it = of.iter();
    sub.iter().all(|k| it.any(|o| o == k))
}

fn conforms(out: &Value, example: &Value, at: &str) {
    if out.is_null() || example.is_null() {
        return;
    }
    assert_eq!(kind(out), kind(example), "type of {at}");
    match (out, example) {
        (Value::Object(o), Value::Object(e)) => {
            for (k, v) in o {
                let ev = e
                    .get(k)
                    .unwrap_or_else(|| panic!("{at}.{k} is not in the spec example"));
                conforms(v, ev, &format!("{at}.{k}"));
            }
            let ok: Vec<&String> = o.keys().collect();
            let ek: Vec<&String> = e.keys().collect();
            assert!(
                is_subsequence(&ok, &ek),
                "key order of {at}: {ok:?} vs {ek:?}"
            );
        }
        (Value::Array(o), Value::Array(e)) => {
            for (i, v) in o.iter().enumerate() {
                if let Some(ev) = e.first() {
                    conforms(v, ev, &format!("{at}[{i}]"));
                }
            }
        }
        _ => {}
    }
}

#[test]
fn sessions_json_matches_spec_example() {
    let example = spec_example();
    let fx = fixture();
    let list = sessions(&fx, |_| {});
    assert_eq!(list.len(), 8);
    let always = [
        "sid",
        "short",
        "name",
        "folder",
        "cwd",
        "group",
        "state",
        "reason",
        "mission",
        "next",
        "since",
        "stale",
        "muted",
        "started_at",
        "terminal",
        "capabilities",
    ];
    for (i, s) in list.iter().enumerate() {
        conforms(s, &example, &format!("[{i}]"));
        for k in always {
            assert!(s.get(k).is_some(), "[{i}] lacks {k}");
        }
    }
    // The checker itself can fail: a key the example lacks, a wrong type, a wrong order.
    for bad in [
        serde_json::json!({"nope": 1}),
        serde_json::json!({"sid": 5}),
        serde_json::json!({"name": "x", "sid": "y"}),
    ] {
        let r = std::panic::catch_unwind(|| conforms(&bad, &spec_example(), "bad"));
        assert!(r.is_err(), "{bad} should not conform");
    }
}

fn files_containing(dir: &Path, needle: &str, found: &mut Vec<String>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            files_containing(&p, needle, found);
        } else if String::from_utf8_lossy(&std::fs::read(&p).unwrap()).contains(needle) {
            found.push(p.display().to_string());
        }
    }
}

#[test]
fn sessions_json_stores_no_transcript_text() {
    let fx = fixture();
    let markers = ["deprecated", "npm run migrate"];
    let scan = |needle: &str| {
        let mut found = Vec::new();
        files_containing(&fx.data(), needle, &mut found);
        found
    };
    // The scan finds a planted marker, so an empty result means something.
    let plant = fx.data().join("planted.txt");
    std::fs::write(&plant, markers.join(" ")).unwrap();
    for m in markers {
        assert_eq!(scan(m).len(), 1, "scan must see {m}");
    }
    std::fs::remove_file(&plant).unwrap();

    let o = fx.cmd(&["sessions", "--json"]).output().unwrap();
    let out = String::from_utf8(o.stdout).unwrap();
    for m in markers {
        assert!(out.contains(m), "stdout carries {m}");
        assert!(
            scan(m).is_empty(),
            "{m} stored under the data folder: {:?}",
            scan(m)
        );
    }
}

#[test]
fn sessions_via_path_and_without_claude() {
    let fx = fixture();
    assert_eq!(sessions(&fx, |_| {}).len(), 8);
    let list = sessions(&fx, |c| {
        c.env("WATCHKEEPER_CLAUDE", "/nonexistent/claude");
    });
    assert_eq!(list.len(), 7);
    assert!(list.iter().all(|s| s["folder"] != "mobile"));
    assert!(list.iter().all(|s| s["name"] == s["folder"]));
}

#[test]
fn claude_is_found_in_the_menus_folders() {
    let fx = fixture();
    let local = fx.home().join(".local/bin");
    std::fs::create_dir_all(&local).unwrap();
    std::fs::copy(fx.dir.join("bin/claude"), local.join("claude")).unwrap();
    // The guard needs a fake `claude` in bin; this one fails, so reaching it
    // would drop mobile.
    fx.claude_fails();
    // Neither PATH nor WATCHKEEPER_CLAUDE reaches the fake; only HOME does.
    let list = sessions(&fx, |c| {
        c.env("PATH", "/usr/bin:/bin");
        c.env_remove("WATCHKEEPER_CLAUDE");
    });
    assert_eq!(list.len(), 8, "mobile is listed only by claude agents");
    assert!(list.iter().any(|s| s["folder"] == "mobile"));
}
