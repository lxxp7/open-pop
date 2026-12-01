//! Tablet-mode settings (GTK4-rs). Reads and writes the same config as the `cosmic-tabletd` daemon
//! (`~/.config/cosmic-tablet-mode/config.json`, atomic write). Nothing stays resident.
//!
//! ```text
//! cosmic-tablet-settings                     opens the window
//! cosmic-tablet-settings panel add|remove|status   top bar button
//! cosmic-tablet-settings --version | --help
//! ```

mod logic;
mod paneltool;
mod ui;

use gtk::glib::ExitCode;

const HELP: &str = "\
COSMIC tablet mode settings

Usage :
  cosmic-tablet-settings                     opens the window
  cosmic-tablet-settings panel add|remove|status
  cosmic-tablet-settings --version | --help

Configuration: ~/.config/cosmic-tablet-mode/config.json (the daemon's).
";

fn exit(code: i32) -> ExitCode {
    if code == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--version" | "-V") => {
            println!("cosmic-tablet-settings {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("--help" | "-h" | "help") => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        Some("panel") => exit(paneltool::cli(&args[1..])),
        _ => ui::run(),
    }
}
