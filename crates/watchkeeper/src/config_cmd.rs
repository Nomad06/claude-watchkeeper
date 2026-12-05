//! `watchkeeper config get|set|list`.

use crate::render::{self, Paint};
use crate::status_cmd::paint_now;
use serde_json::json;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use wk_core::config::Config;
use wk_core::fmt;
use wk_core::paths;
use wk_core::settings::{self, Setting};
use wk_core::style;

const USAGE: &str = "usage: watchkeeper config get KEY | set KEY VALUE | list [--json]\n";

pub fn run(args: &[String]) -> i32 {
    match args {
        [c, key] if c == "get" => get(key),
        [c, key, value] if c == "set" => set(key, value),
        [c] if c == "list" => list(false),
        [c, f] if c == "list" && f == "--json" => list(true),
        _ => {
            eprint!("{USAGE}");
            1
        }
    }
}

fn unknown(key: &str) -> i32 {
    eprintln!("unknown setting: {key}");
    1
}

fn get(key: &str) -> i32 {
    let Some(st) = settings::find(key) else {
        return unknown(key);
    };
    let cfg = Config::load(&paths::root());
    println!("{}", cfg.get(key).unwrap_or(st.default));
    0
}

fn set(key: &str, value: &str) -> i32 {
    if settings::find(key).is_none() {
        return unknown(key);
    }
    let stored = match settings::validate(key, value) {
        Ok(v) => v,
        Err(words) => {
            eprintln!("{words}");
            return 1;
        }
    };
    let root = paths::root();
    let text = match std::fs::read(root.join("config")) {
        Ok(b) => match String::from_utf8(b) {
            Ok(t) => t,
            Err(_) => {
                eprintln!("The config file is not text; left as it is");
                return 1;
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => {
            eprintln!("Can't read the config file: {e}");
            return 1;
        }
    };
    let next = settings::set_in_text(&text, key, &stored);
    match write_config(&root, &next) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("Can't write the config file: {e}");
            1
        }
    }
}

/// `config.<pid>` next to the file, with the old file's mode, then a rename.
fn write_config(root: &Path, text: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(root)?;
    let path = root.join("config");
    // A config that is a link keeps being a link: write where it points.
    let target = std::fs::canonicalize(&path).unwrap_or(path);
    let mode = std::fs::metadata(&target)
        .map(|m| m.permissions().mode() & 0o7777)
        .ok();
    let tmp = target.with_file_name(format!("config.{}", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let written = (|| {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode.unwrap_or(0o644))
            .open(&tmp)?;
        f.write_all(text.as_bytes())?;
        if let Some(m) = mode {
            f.set_permissions(std::fs::Permissions::from_mode(m))?;
        }
        f.sync_all()?;
        std::fs::rename(&tmp, &target)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

struct Row {
    st: &'static Setting,
    value: String,
    changed: bool,
    description: String,
}

fn rows(cfg: &Config) -> Vec<Row> {
    settings::ALL
        .iter()
        .map(|st| {
            let set = cfg.get(st.key);
            let value = set.unwrap_or(st.default).to_string();
            Row {
                st,
                changed: set.is_some_and(|v| v != st.default),
                description: settings::describe(st, &value),
                value,
            }
        })
        .collect()
}

fn list(json: bool) -> i32 {
    let rows = rows(&Config::load(&paths::root()));
    let mut out = std::io::stdout().lock();
    if json {
        let arr: Vec<_> = rows
            .iter()
            .map(|r| {
                json!({
                    "key": r.st.key,
                    "value": r.value,
                    "default": r.st.default,
                    "group": r.st.group,
                    "description": r.description,
                    "changed": r.changed,
                })
            })
            .collect();
        let text = serde_json::to_string_pretty(&arr).unwrap_or_else(|_| "[]".into());
        let _ = writeln!(out, "{text}");
        return 0;
    }
    for line in grid(&rows, paint_now()) {
        let _ = writeln!(out, "{line}");
    }
    0
}

/// A value longer than the 15-character column: its first 14 characters and `…`.
fn clip(v: &str) -> String {
    if v.chars().count() > 15 {
        let head: String = v.chars().take(14).collect();
        format!("{head}…")
    } else {
        v.to_string()
    }
}

/// The settings grid of `tui/07`: `2ch 18ch 15ch 1fr`, 1ch gaps.
fn grid(rows: &[Row], p: Paint) -> Vec<String> {
    let dim = |t: &str| render::color(p, style::TEXT_DIM, t);
    let mut lines = Vec::new();
    let mut group = "";
    for r in rows {
        if r.st.group != group {
            if !group.is_empty() {
                lines.push(String::new());
            }
            group = r.st.group;
            lines.push(dim(group));
        }
        let mark = if r.changed {
            format!("{} ", render::color(p, style::NEEDS_YOU, "•"))
        } else {
            "  ".to_string()
        };
        lines.push(format!(
            "{mark} {} {} {}",
            fmt::pad(r.st.key, 18),
            fmt::pad(&clip(&r.value), 15),
            dim(&r.description)
        ));
    }
    if rows.iter().any(|r| r.changed) {
        lines.push(String::new());
        lines.push(format!(
            "{} changed from the default",
            render::color(p, style::NEEDS_YOU, "•")
        ));
    }
    lines
}
