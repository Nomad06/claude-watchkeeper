mod hook_cmd;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("hook") {
        let code = hook_cmd::run(args.get(1).map(String::as_str).unwrap_or(""));
        std::process::exit(code);
    }
    eprintln!("usage: watchkeeper <command>");
    std::process::exit(2);
}
