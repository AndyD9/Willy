// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // `willy run <instructions>` : sans fenêtre, comme un script.
    let args: Vec<String> = std::env::args().collect();
    // `willy mcp` : le serveur de pilotage en stdio, lancé par une app qui parle MCP.
    match args.get(1).map(String::as_str) {
        Some("run") => std::process::exit(willy_lib::run_cli(&args[2..])),
        Some("mcp") => std::process::exit(willy_lib::run_mcp()),
        Some(willy_lib::PDF_COMMAND) => std::process::exit(willy_lib::run_pdf(args.get(2).map_or("", String::as_str))),
        _ => {}
    }
    willy_lib::run()
}
