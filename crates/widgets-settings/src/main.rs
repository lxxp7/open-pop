//! Desktop widget settings window (GTK4).
//!
//! Reads and writes the same configuration as the `cosmic-widgets` daemon (`~/.config/cosmic-widgets/config.json`, atomic writes); the daemon watches the file and reloads by itself.
//!
//! ```text
//! cosmic-widgets-settings            opens the window
//! cosmic-widgets-settings --version | --help
//! ```

// `config::defaults()` builds the whole tree in a single `json!` expression.
#![recursion_limit = "512"]

// The schema and its defaults are the daemon's, included verbatim: a single definition, no possible drift. (The daemon is a GTK-free binary and must stay so; this crate does not modify it.) Whatever this program does not use is not an error.
#[allow(dead_code)]
#[path = "../../widgets/src/config.rs"]
mod config;
#[allow(dead_code)]
#[path = "../../widgets/src/theme.rs"]
mod theme;

mod geocode;
mod pages;
mod spec;
mod store;
mod system;
mod ui;

const HELP: &str = "\
COSMIC desktop widget settings

Usage:
  cosmic-widgets-settings            opens the window
  cosmic-widgets-settings --version | --help

Configuration: ~/.config/cosmic-widgets/config.json (the daemon's).
";

fn main() -> gtk::glib::ExitCode {
    use gtk::glib::ExitCode;
    match std::env::args().nth(1).as_deref() {
        Some("--version" | "-V") => {
            println!("cosmic-widgets-settings {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("--help" | "-h" | "help") => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        _ => ui::run(),
    }
}
