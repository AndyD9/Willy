// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // `willy run <instructions>` : sans fenêtre, comme un script.
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("run") {
        std::process::exit(willy_lib::run_cli(&args[2..]));
    }
    willy_lib::run()
}
