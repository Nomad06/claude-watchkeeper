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
        for needle in FORBIDDEN {
            assert!(
                !text.contains(needle),
                "forbidden input pattern {needle:?} found in {}",
                file.display()
            );
        }
    }
}
