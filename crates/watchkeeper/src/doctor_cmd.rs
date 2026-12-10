//! `watchkeeper doctor [--json]`: health checks, each with the command that fixes it.

use crate::render::{self, Paint};
use crate::status_cmd::{load_list, paint_now};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;
use wk_core::agents::Agent;
use wk_core::client;
use wk_core::config::Config;
use wk_core::doctor::{self, Check, Level, Probe};
use wk_core::problems::Problem;
use wk_core::proc;
use wk_core::sessions::List;
use wk_core::style::{BLOCKED, DONE, NEEDS_YOU, TEXT_DIM};

const TIMEOUT: Duration = Duration::from_secs(2);
const AGENT_BUDGET: Duration = Duration::from_millis(200);
/// The plugin source's name in Claude Code's `known_marketplaces.json`.
const MARKETPLACE: &str = "claude-watchkeeper";

/// `watchkeeper plugin-dir` (hidden; the installer's way without jq): prints
/// the folder Claude Code keeps the plugin source in, when it has
/// `scripts/setup.sh`. Exits 1 otherwise, printing nothing.
pub fn plugin_dir(args: &[String]) -> i32 {
    if !args.is_empty() {
        eprintln!("usage: watchkeeper plugin-dir");
        return 1;
    }
    let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) else {
        return 1;
    };
    let known = Path::new(&home).join(".claude/plugins/known_marketplaces.json");
    let loc = std::fs::read(known)
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| {
            v.get(MARKETPLACE)?
                .get("installLocation")?
                .as_str()
                .map(String::from)
        })
        .filter(|d| !d.is_empty() && Path::new(d).join("scripts/setup.sh").is_file());
    match loc {
        Some(d) => {
            println!("{d}");
            0
        }
        None => 1,
    }
}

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
        format!("   {}", render::color(p, TEXT_DIM, &c.detail)),
    ];
    if let Some(f) = &c.fix_command {
        out.push(format!("   run: {f}"));
    }
    out
}

/// The checks with this machine's probe; `agent` gives the running agent's version.
pub fn checks_here(
    root: &Path,
    agents: &Result<Vec<Agent>, Problem>,
    list: &List,
    cfg: &Config,
    agent: &dyn Fn() -> Option<String>,
) -> Vec<Check> {
    let env = |k: &str| std::env::var(k).ok();
    let run = |prog: &str, args: &[&str]| proc::run(prog, args, TIMEOUT);
    let exists = |p: &Path| p.exists();
    // An unset or empty HOME stays empty; the checks never read relative paths.
    let home = std::path::PathBuf::from(env("HOME").unwrap_or_default());
    let executable = |p: &Path| {
        std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    let probe = Probe {
        env: &env,
        run: &run,
        exists: &exists,
        executable: &executable,
        agent,
        mac: cfg!(target_os = "macos"),
        root,
        home: &home,
        version: env!("CARGO_PKG_VERSION"),
    };
    doctor::checks(&probe, agents, list, cfg)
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
    // The agent answers `version` within 200 ms, or it counts as not running.
    let agent = || {
        let req = serde_json::json!({"op": "version", "id": 0});
        let v = client::request(&loaded.root, &req, AGENT_BUDGET)?;
        v.get("version").and_then(|v| v.as_str()).map(String::from)
    };
    let checks = checks_here(
        &loaded.root,
        &loaded.agents,
        &loaded.list,
        &loaded.cfg,
        &agent,
    );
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
