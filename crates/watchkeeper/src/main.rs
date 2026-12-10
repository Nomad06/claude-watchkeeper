mod agent;
mod config_cmd;
mod doctor_cmd;
mod hook_cmd;
mod jump_cmd;
mod render;
mod status_cmd;

use std::io::IsTerminal;

const USAGE: &str = "usage: watchkeeper [<command>]\n";
const TUI_USAGE: &str = "usage: watchkeeper tui [--render-once WxH]\n";

fn run_tui(args: &[String]) -> i32 {
    match args {
        [] => launch_tui(),
        [flag, dim] if flag == "--render-once" => {
            let Some((w, h)) = parse_dims(dim) else {
                eprint!("{TUI_USAGE}");
                return 1;
            };
            let out = wk_tui::render_once_for_perf(&wk_core::paths::root(), w, h);
            print!("{out}");
            0
        }
        _ => {
            eprint!("{TUI_USAGE}");
            1
        }
    }
}

fn parse_dims(dim: &str) -> Option<(u16, u16)> {
    let (w, h) = dim.split_once('x')?;
    let w: u16 = w.parse().ok()?;
    let h: u16 = h.parse().ok()?;
    ((20..=400).contains(&w) && (6..=200).contains(&h)).then_some((w, h))
}

fn launch_tui() -> i32 {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        eprintln!("watchkeeper: interactive terminal required (try `watchkeeper status`)");
        return 1;
    }
    if let Err(e) = wk_tui::run(&wk_core::paths::root()) {
        eprintln!("watchkeeper: terminal error: {e}");
        return 1;
    }
    0
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None => std::process::exit(launch_tui()),
        Some("tui") => std::process::exit(run_tui(&args[1..])),
        Some("hook") => {
            let code = hook_cmd::run(args.get(1).map(String::as_str).unwrap_or(""));
            std::process::exit(code);
        }
        Some("config") => std::process::exit(config_cmd::run(&args[1..])),
        Some("sessions") => std::process::exit(status_cmd::sessions(&args[1..])),
        Some("status") => std::process::exit(status_cmd::status(&args[1..])),
        Some("next") => std::process::exit(status_cmd::next(&args[1..])),
        Some("jump") => std::process::exit(jump_cmd::run(&args[1..])),
        Some("doctor") => std::process::exit(doctor_cmd::run(&args[1..])),
        Some("agent") => std::process::exit(agent::run(&args[1..])),
        Some("plugin-dir") => std::process::exit(doctor_cmd::plugin_dir(&args[1..])),
        Some("--version") => println!("watchkeeper {}", env!("CARGO_PKG_VERSION")),
        Some("help" | "-h" | "--help") => print!("{USAGE}"),
        _ => {
            eprint!("{USAGE}");
            std::process::exit(1);
        }
    }
}
