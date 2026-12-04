mod hook_cmd;
mod status_cmd;

const USAGE: &str = "usage: watchkeeper <command>\n";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("hook") => {
            let code = hook_cmd::run(args.get(1).map(String::as_str).unwrap_or(""));
            std::process::exit(code);
        }
        Some("sessions") => std::process::exit(status_cmd::sessions(&args[1..])),
        Some("--version") => println!("watchkeeper {}", env!("CARGO_PKG_VERSION")),
        Some("help" | "-h" | "--help") => print!("{USAGE}"),
        _ => {
            eprint!("{USAGE}");
            std::process::exit(1);
        }
    }
}
