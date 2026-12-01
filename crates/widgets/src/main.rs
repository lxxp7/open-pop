// `config::defaults()` builds the whole tree through `serde_json::json!` in a
// single expression : the macro exceeds the default expansion limit.
#![recursion_limit = "512"]

mod app;
mod audio;
mod daemon;
mod mpris;
mod render;
mod sysinfo;
mod text;
mod widgets;

use widgets_core::{config, theme};

use std::fs::OpenOptions;
use std::process::ExitCode;

const USAGE: &str = "\
cosmic-widgets — desktop widgets placed with layer-shell (COSMIC)

USAGE:
    cosmic-widgets [OPTIONS]

OPTIONS:
    -h, --help       Show this help
    -V, --version    Show the version

CONFIG:
    ~/.config/cosmic-widgets/config.json (SCHEMA_VERSION = 3)
";

fn main() -> ExitCode {
    if let Some(arg) = std::env::args().nth(1) {
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "-V" | "--version" => {
                println!("cosmic-widgets {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("unknown argument: {other}\n");
                print!("{USAGE}");
                return ExitCode::from(2);
            }
        }
    }

    let lock_path = common::xdg::runtime_dir().join("cosmic-widgets.lock");
    let lock = match OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
    {
        Ok(f) => f,
        Err(e) => {
            eprintln!("[cosmic-widgets] lock {}: {e}", lock_path.display());
            return ExitCode::FAILURE;
        }
    };
    if rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive).is_err() {
        eprintln!("cosmic-widgets is already running.");
        return ExitCode::SUCCESS;
    }

    match app::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("[cosmic-widgets] {e}");
            ExitCode::FAILURE
        }
    }
}
