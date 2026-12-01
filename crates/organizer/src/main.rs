//! COSMIC app organizer (GTK4-rs): pages, folders, manual drag-and-drop placement.
//!
//! ```text
//! cosmic-app-organizer                      open the window
//! cosmic-app-organizer --menu               system menu (Super+Space), on demand
//! cosmic-app-organizer panel    add|remove|status
//! cosmic-app-organizer shortcut add|remove|status
//! cosmic-app-organizer shortcut menu-add|menu-remove|menu-status
//! cosmic-app-organizer update   check|update
//! cosmic-app-organizer --version
//! ```

mod appscan;
mod config;
mod layout;
mod menu;
mod paneltool;
mod shortcut;
mod theme;
mod ui;
mod updater;

use gtk::glib::ExitCode;

const HELP: &str = "\
COSMIC app organizer

Usage:
  cosmic-app-organizer                       open the window
  cosmic-app-organizer panel    add|remove|status
  cosmic-app-organizer shortcut add|remove|status
  cosmic-app-organizer shortcut menu-add|menu-remove|menu-status
  cosmic-app-organizer --menu                system menu (on-demand process)
  cosmic-app-organizer update   check|update
  cosmic-app-organizer --version | --help

Environment variables:
  ORGANIZER_APPLET=1   applet mode (launcher: no window buttons,
                       hides on click elsewhere, resident process)
";

fn main() -> ExitCode {
    let start = std::time::Instant::now();
    let args: Vec<String> = std::env::args().collect();
    // Handled before GTK init so they work without a graphical session.
    match args.get(1).map(String::as_str) {
        Some("--version" | "-V") => {
            println!("cosmic-app-organizer {}", updater::local_version());
            return ExitCode::SUCCESS;
        }
        Some("--help" | "-h") => {
            print!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Some("--menu" | "menu") => return menu::run(start),
        Some("panel") => {
            return exit_code(paneltool::cli(&args[2..]));
        }
        Some("shortcut") => {
            return exit_code(shortcut::cli(&args[2..]));
        }
        Some("update") => {
            return exit_code(updater::cli(&args[2..]));
        }
        _ => {}
    }
    ui::run(start)
}

fn exit_code(code: i32) -> ExitCode {
    if code == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
