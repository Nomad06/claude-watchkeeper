mod agent;
mod config_cmd;
mod doctor_cmd;
mod hook_cmd;
mod jump_cmd;
mod render;
mod status_cmd;

const USAGE: &str = "usage: watchkeeper <command>\n";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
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
