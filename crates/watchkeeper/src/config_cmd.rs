//! `watchkeeper config get|set|list`.

use crate::render::{self, Paint};
use crate::status_cmd::paint_now;
use serde_json::json;
use std::io::Write;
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
    match settings::write(&paths::root(), key, value) {
        Ok(_) => 0,
        Err(words) => {
            eprintln!("{words}");
            1
        }
    }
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

/// `config list --json` and the agent's `config_list`: one object per setting.
pub fn settings_json(cfg: &Config) -> Vec<serde_json::Value> {
    list_json(&rows(cfg))
}

fn list_json(rows: &[Row]) -> Vec<serde_json::Value> {
    rows.iter()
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
        .collect()
}

fn list(json: bool) -> i32 {
    let rows = rows(&Config::load(&paths::root()));
    let mut out = std::io::stdout().lock();
    if json {
        let arr = list_json(&rows);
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

/// The settings grid of `tui/07`: `2ch 18ch 15ch 1fr`, 1ch gaps. The key
/// column grows to the longest key (`native_notifications` is 20), so the
/// value column stays in line.
fn grid(rows: &[Row], p: Paint) -> Vec<String> {
    let dim = |t: &str| render::color(p, style::TEXT_DIM, t);
    let key_w = rows
        .iter()
        .map(|r| r.st.key.chars().count())
        .max()
        .unwrap_or(0)
        .max(18);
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
            fmt::pad(r.st.key, key_w),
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
