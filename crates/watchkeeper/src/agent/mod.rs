//! `watchkeeper agent`: schedules pings and writes the logbook. `--once`
//! (hidden, for tests) runs one tick at `WATCHKEEPER_NOW` and prints `signals`;
//! it never polls `claude agents` and never writes the status cache.

pub mod core;
pub mod effects;

use std::io::Write;
use wk_core::config::Config;
use wk_core::{api, notify, paths, proc};

const USAGE: &str = "usage: watchkeeper agent\n";

pub fn run(args: &[String]) -> i32 {
    match args {
        // The service comes in the next step of M2.
        [] => {
            eprintln!("agent: not yet");
            1
        }
        [a] if a == "--once" => once(),
        _ => {
            eprint!("{USAGE}");
            1
        }
    }
}

fn once() -> i32 {
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    if env("WATCHKEEPER_DIR").is_none() && env("HOME").is_none() {
        eprintln!("agent: set HOME or WATCHKEEPER_DIR");
        return 1;
    }
    let root = paths::root();
    let now = wk_core::now();
    let tick = self::core::Core::new(root.clone()).tick(now);
    let mac = cfg!(target_os = "macos");
    let claude = crate::status_cmd::claude_program();
    let run = proc::real_runner();
    let cx = effects::EffectCtx {
        root: &root,
        run: &run,
        mac,
        keychain: notify::use_keychain(mac, &|k| std::env::var(k).ok()),
        claude: &claude,
    };
    for e in &tick.effects {
        effects::perform(&cx, e, now);
    }
    let signals = self::core::signals(&root, now, &Config::load(&root), &tick.plan);
    let _ = writeln!(std::io::stdout(), "{}", api::signals_json(&signals));
    0
}
