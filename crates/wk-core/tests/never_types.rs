use std::path::{Path, PathBuf};

const FORBIDDEN: [&str; 7] = [
    "send-keys",
    "send-text",
    "write text",
    "do script",
    "keystroke",
    "paste-buffer",
    "set-buffer",
];

const ALWAYS_FORBIDDEN: [&str; 4] = ["do script", "keystroke", "paste-buffer", "set-buffer"];

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_rs(&p, out);
        } else if p.extension().is_some_and(|ext| ext == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn never_types() {
    let crates_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    for e in std::fs::read_dir(&crates_dir).unwrap().flatten() {
        let src = e.path().join("src");
        if src.is_dir() {
            collect_rs(&src, &mut files);
        }
    }
    assert!(
        !files.is_empty(),
        "expected Rust source files under crates/*/src"
    );
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        let is_reply = file.file_name().is_some_and(|n| n == "reply.rs")
            && file.to_string_lossy().contains("wk-core/src/reply.rs");
        let banned: &[&str] = if is_reply {
            &ALWAYS_FORBIDDEN
        } else {
            &FORBIDDEN
        };
        for needle in banned {
            assert!(
                !text.contains(needle),
                "forbidden input pattern {needle:?} found in {}",
                file.display()
            );
        }
        let fname = file.to_string_lossy();
        if fname.contains("slack_app.rs") || fname.contains("agent/slack.rs") {
            for slack_forbidden in [
                "reply_sent",
                "prompt_answered",
                "\"op\":\"reply\"",
                "\"op\":\"answer\"",
            ] {
                assert!(
                    !text.contains(slack_forbidden),
                    "Slack module {} must never contain {slack_forbidden:?}",
                    file.display()
                );
            }
        }
    }
}
