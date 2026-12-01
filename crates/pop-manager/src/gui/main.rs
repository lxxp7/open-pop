mod text;
mod ui;

use gtk::glib::ExitCode;

const HELP: &str = "\
Pop Manager (graphical interface, Rust version)

Usage:
  cosmic-pop-manager-gui              opens the window
  cosmic-pop-manager-gui --version | --help

The equivalent command line is \"cosmic-pop-manager\" (see its --help).
The source repository is set with POP_MANAGER_REPO.
";

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some("--version" | "-V") => {
            println!("cosmic-pop-manager-gui {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("--help" | "-h" | "help") => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        _ => ui::run(),
    }
}
