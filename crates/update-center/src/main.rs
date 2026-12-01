//! Update center (GTK4-rs): APT + Flatpak update detection, periodic checker, top-bar button.
//!
//! ```text
//! cosmic-update-center                     opens the window
//! cosmic-update-center check               counts updates, notifies (systemd timer)
//! cosmic-update-center panel add|remove|status   top bar button
//! cosmic-update-center --version | --help
//! ```

mod check;
mod notify;
mod paneltool;
mod ui;
mod updates;

use gtk::glib::ExitCode;

const HELP: &str = "\
COSMIC update center (Rust version)

Usage :
  cosmic-update-center                    opens the window
  cosmic-update-center check              counts updates and notifies
  cosmic-update-center panel add|remove|status
  cosmic-update-center --version | --help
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
            println!("cosmic-update-center {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("--help" | "-h" | "help") => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        Some("check") => exit(check::run()),
        Some("panel") => exit(paneltool::cli(&args[1..])),
        _ => ui::run(),
    }
}
