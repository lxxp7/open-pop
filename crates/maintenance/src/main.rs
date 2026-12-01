//! Maintenance — disk cleanup for COSMIC / Pop!_OS (GTK4-rs). A window that **analyses and shows sizes
//! BEFORE acting**, then removes only what is ticked: APT cache, systemd journals, orphan packages,
//! unused Flatpak runtimes, user cache, trash. Root operations are grouped in a single `pkexec`.
//!
//! The window opens only **without arguments**. `--version` / `--help` are the only options; any other
//! argument is an error (`ExitCode::from(2)`).

mod clean;
mod measure;
mod tasks;
mod ui;

use gtk::glib::ExitCode;

const HELP: &str = "\
COSMIC maintenance (Rust version): disk cleanup

Usage :
  cosmic-maintenance            opens the window
  cosmic-maintenance --version | --help
";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        None => ui::run(),
        Some("--version" | "-V") => {
            println!("cosmic-maintenance {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("--help" | "-h") => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("cosmic-maintenance: unknown argument \"{other}\"");
            eprint!("{HELP}");
            ExitCode::from(2)
        }
    }
}
