//! `watchkeeper doctor [--json]`: health checks, each with the command that fixes it.

use crate::render::{self, Paint};
use crate::status_cmd::{load_list, paint_now};
use std::io::Write;
use std::path::Path;
use std::time::Duration;
use wk_core::doctor::{self, Check, Level, Probe};
use wk_core::proc;
use wk_core::style::{BLOCKED, DONE, NEEDS_YOU, TEXT_DIM};

const TIMEOUT: Duration = Duration::from_secs(2);

/// An ok check is one line; any other is a `!` line, the detail and the fix.
fn lines(c: &Check, p: Paint) -> Vec<String> {
    if c.level == Level::Ok {
        return vec![format!(
            "{}  {} {}",
            render::color(p, DONE, "✓"),
            c.title,
            render::color(p, TEXT_DIM, &c.detail)
        )];
    }
    let tone = if c.level == Level::Error {
        BLOCKED
    } else {
        NEEDS_YOU
    };
    let mut out = vec![
        render::color(p, tone, &format!("!  {}", c.title)),
        format!("   {}", c.detail),
    ];
    if let Some(f) = &c.fix_command {
        out.push(format!("   run: {f}"));
    }
    out
}

pub fn run(args: &[String]) -> i32 {
    let json = match args {
        [] => false,
        [a] if a == "--json" => true,
        _ => {
            eprintln!("usage: watchkeeper doctor [--json]");
            return 1;
        }
    };
    let loaded = load_list(false);
    let env = |k: &str| std::env::var(k).ok();
    let run = |prog: &str, args: &[&str]| proc::run(prog, args, TIMEOUT);
    let exists = |p: &Path| p.exists();
    let home = std::path::PathBuf::from(env("HOME").unwrap_or_default());
    let probe = Probe {
        env: &env,
        run: &run,
        exists: &exists,
        mac: cfg!(target_os = "macos"),
        root: &loaded.root,
        home: &home,
        version: env!("CARGO_PKG_VERSION"),
    };
    let checks = doctor::checks(&probe, &loaded.agents, &loaded.list, &loaded.cfg);
    let mut out = std::io::stdout().lock();
    if json {
        let v = serde_json::json!({
            "checked_at": loaded.now,
            "checks": checks.iter().map(Check::to_json).collect::<Vec<_>>(),
        });
        let text = serde_json::to_string_pretty(&v).unwrap_or_else(|_| "{}".into());
        let _ = writeln!(out, "{text}");
    } else {
        let paint = paint_now();
        for c in &checks {
            for l in lines(c, paint) {
                let _ = writeln!(out, "{l}");
            }
        }
    }
    i32::from(checks.iter().any(|c| c.level == Level::Error))
}
