//! The spawn guard (ruling R2-1): test code that starts a process must clear
//! its environment, so a developer's `PATH`, `HOME` and terminal never reach
//! a real notification, Keychain, terminal tool or `claude`. The guarded
//! harness (`common::Fakes`, `AgentProc`) does that for every test.
//!
//! This reads the test code of every crate (`crates/*/tests/**/*.rs` and the
//! `#[cfg(test)]` parts of `crates/*/src/**/*.rs`) and wants one
//! `env_clear()` per process spawn in the same function, unless that function
//! is in `REVIEWED`. It relies on rustfmt's layout (`cargo fmt --check`): a
//! function or block ends at the first `}` line at its own indent.

use std::ops::Range;
use std::path::{Path, PathBuf};

/// A process spawn, split so that this file does not match itself.
const SPAWN: &str = concat!("Command", "::new(");
const CLEAR: &str = "env_clear()";

/// Raw spawns reviewed by hand: (file under `crates/`, function, why it
/// cannot reach a guarded tool).
const REVIEWED: [(&str, &str, &str); 4] = [
    (
        "watchkeeper/tests/hook_cli.rs",
        "run",
        "removes every WATCHKEEPER_*, TMUX* and terminal variable, so the hook neither \
         runs tmux nor schedules timers; tests add back only fakes",
    ),
    (
        "watchkeeper/tests/hook_cli.rs",
        "no_event_rewrites_old",
        "`hook` without an event never probes the terminal or schedules timers",
    ),
    (
        "watchkeeper/tests/hook_cli.rs",
        "no_home_and_no_dir_writes_nothing",
        "no HOME and an empty WATCHKEEPER_DIR: the hook returns before it reads its input",
    ),
    (
        "watchkeeper/tests/cli.rs",
        "bin",
        "only usage errors, help, --version, plugin-dir, the no-terminal exit and `hook` \
         without a known event, none of which starts a tool",
    ),
];

/// A function that starts processes.
#[derive(Debug)]
struct Spawner {
    func: String,
    line: usize,
    cleared: bool,
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

fn is_comment(line: &str) -> bool {
    line.trim_start().starts_with("//")
}

/// The name of the function a line opens, if it opens one.
fn fn_name(line: &str) -> Option<&str> {
    let mut t = line.trim_start();
    for p in ["pub(crate) ", "pub ", "const ", "async ", "unsafe "] {
        t = t.strip_prefix(p).unwrap_or(t);
    }
    if t.trim_end().ends_with(';') {
        return None;
    }
    t.strip_prefix("fn ")?.split(['(', '<']).next()
}

/// The index of the `}` line that closes the item opened at `start`.
fn end_of(lines: &[&str], start: usize) -> usize {
    let close = format!("{}}}", " ".repeat(indent(lines[start])));
    (start + 1..lines.len())
        .find(|&i| lines[i].trim_end() == close)
        .unwrap_or(lines.len() - 1)
}

/// The functions in `text` that spawn a process on a line inside `parts`
/// (`None`: the whole file).
fn spawners(text: &str, parts: Option<&[Range<usize>]>) -> Vec<Spawner> {
    let lines: Vec<&str> = text.lines().collect();
    let count = |r: Range<usize>, what: &str| -> usize {
        lines[r]
            .iter()
            .filter(|l| !is_comment(l))
            .map(|l| l.matches(what).count())
            .sum()
    };
    let mut seen: Vec<usize> = Vec::new();
    let mut out = Vec::new();
    let read: Vec<usize> = match parts {
        None => (0..lines.len()).collect(),
        Some(p) => p.iter().flat_map(Range::clone).collect(),
    };
    for at in read {
        if is_comment(lines[at]) || !lines[at].contains(SPAWN) {
            continue;
        }
        let around = (0..at).rev().find_map(|i| {
            let name = fn_name(lines[i])?;
            let end = end_of(&lines, i);
            (end > at).then(|| (name.to_string(), i..end + 1))
        });
        let Some((func, body)) = around else {
            out.push(Spawner {
                func: "(outside a function)".into(),
                line: at + 1,
                cleared: false,
            });
            continue;
        };
        if seen.contains(&body.start) {
            continue;
        }
        seen.push(body.start);
        out.push(Spawner {
            func,
            line: at + 1,
            cleared: count(body.clone(), CLEAR) >= count(body, SPAWN),
        });
    }
    out
}

/// The `#[cfg(test)]` parts of a source file: the line ranges of its test
/// blocks, and the files its `#[cfg(test)] mod x;` lines bring in.
fn cfg_test_parts(path: &Path, text: &str) -> (Vec<Range<usize>>, Vec<PathBuf>) {
    let lines: Vec<&str> = text.lines().collect();
    let (mut parts, mut files) = (Vec::new(), Vec::new());
    for (i, l) in lines.iter().enumerate() {
        if l.trim() != "#[cfg(test)]" {
            continue;
        }
        let is_attr = |j: &usize| lines[*j].trim_start().starts_with("#[");
        let Some(item) = (i + 1..lines.len()).find(|j| !is_attr(j)) else {
            continue;
        };
        let t = lines[item].trim();
        if t.ends_with('{') {
            parts.push(item..end_of(&lines, item) + 1);
        } else if let Some(name) = t
            .trim_start_matches("pub(crate) ")
            .trim_start_matches("pub ")
            .strip_prefix("mod ")
            .and_then(|n| n.strip_suffix(';'))
        {
            let dir = path.parent().unwrap();
            let stem = path.file_stem().unwrap().to_str().unwrap();
            let base = if ["lib", "main", "mod"].contains(&stem) {
                dir.to_path_buf()
            } else {
                dir.join(stem)
            };
            files.push(base.join(format!("{name}.rs")));
            files.push(base.join(name).join("mod.rs"));
        }
    }
    (parts, files)
}

fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd {
        let p = e.unwrap().path();
        if p.is_dir() {
            rs_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// Every file with test code under `crates`, with the line ranges to read
/// (`None`: the whole file).
fn test_code(crates: &Path) -> Vec<(PathBuf, Option<Vec<Range<usize>>>)> {
    let (mut tests, mut srcs) = (Vec::new(), Vec::new());
    for c in std::fs::read_dir(crates).unwrap() {
        let c = c.unwrap().path();
        rs_files(&c.join("tests"), &mut tests);
        rs_files(&c.join("src"), &mut srcs);
    }
    let mut out: Vec<_> = tests.into_iter().map(|p| (p, None)).collect();
    let texts: Vec<String> = srcs
        .iter()
        .map(|p| std::fs::read_to_string(p).unwrap())
        .collect();
    let mut whole = Vec::new();
    let mut parts = Vec::new();
    for (p, t) in srcs.iter().zip(&texts) {
        let (r, f) = cfg_test_parts(p, t);
        parts.push(r);
        whole.extend(f);
    }
    for (p, r) in srcs.into_iter().zip(parts) {
        let r = if whole.contains(&p) { None } else { Some(r) };
        out.push((p, r));
    }
    out
}

#[test]
fn every_test_spawn_clears_its_environment() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .canonicalize()
        .unwrap();
    let mut used = [false; REVIEWED.len()];
    let mut bad = Vec::new();
    let mut harness_seen = false;
    for (path, parts) in test_code(&crates) {
        let file = path.strip_prefix(&crates).unwrap().to_str().unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        for s in spawners(&text, parts.as_deref()) {
            harness_seen |= file == "watchkeeper/tests/common/mod.rs" && s.func == "cmd";
            if s.cleared {
                continue;
            }
            match REVIEWED
                .iter()
                .position(|(f, n, _)| *f == file && *n == s.func)
            {
                Some(i) => used[i] = true,
                None => bad.push(format!("{file}:{} fn {}", s.line, s.func)),
            }
        }
    }
    assert!(harness_seen, "the scan must see the harness's own spawns");
    assert!(
        bad.is_empty(),
        "a test spawns a process without env_clear() (ruling R2-1): start it through \
         common::Fakes or AgentProc, or review it and list it in REVIEWED:\n{}",
        bad.join("\n")
    );
    let stale: Vec<_> = REVIEWED
        .iter()
        .zip(used)
        .filter(|(_, u)| !u)
        .map(|((f, n, _), _)| format!("{f} fn {n}"))
        .collect();
    assert!(stale.is_empty(), "REVIEWED lists no raw spawn: {stale:?}");
}

#[test]
fn the_scan_flags_a_raw_spawn() {
    let src = format!(
        "fn guarded() {{\n    {SPAWN}\"x\").{CLEAR};\n}}\n\n\
         fn raw() {{\n    let c = || {{\n        {SPAWN}\"x\");\n    }};\n}}\n\n\
         fn one_of_two() {{\n    {SPAWN}\"x\").{CLEAR};\n    {SPAWN}\"y\");\n}}\n"
    );
    let found: Vec<(String, bool)> = spawners(&src, None)
        .into_iter()
        .map(|s| (s.func, s.cleared))
        .collect();
    let want = [("guarded", true), ("raw", false), ("one_of_two", false)];
    assert_eq!(found, want.map(|(f, c)| (f.to_string(), c)));
}
