//! Resource optimizer (GTK4-rs): a window that **measures** where memory goes and **proposes** to reclaim
//! it — nothing is applied without a click: inert shims for COSMIC components, idle-quit of resident tools
//! (`idle_quit_minutes`), system-service memory with a copyable `sudo` command, read-only essential bricks.
//!
//! ```text
//! cosmic-resources                       opens the window
//! cosmic-resources status                state of each component
//! cosmic-resources disable NAME...       neutralize
//! cosmic-resources enable  NAME...       restore
//! cosmic-resources apply                 neutralize now, without restarting
//! cosmic-resources --version | --help
//! ```

mod catalog;
mod cli;
mod config;
mod measure;
mod shim;
mod ui;

use gtk::glib::ExitCode;

const HELP: &str = "\
COSMIC resource optimizer (Rust version)

Usage :
  cosmic-resources                 opens the window
  cosmic-resources status          state + memory of each component
  cosmic-resources disable NAME... neutralize (effective at the next session)
  cosmic-resources enable  NAME... restore
  cosmic-resources apply           neutralize now, without restarting
  cosmic-resources --version | --help
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--version" | "-V") => {
            println!("cosmic-resources {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("--help" | "-h" | "help") => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        _ => match cli::dispatch(&args) {
            Some(0) => ExitCode::SUCCESS,
            Some(_) => ExitCode::FAILURE,
            None => ui::run(),
        },
    }
}
