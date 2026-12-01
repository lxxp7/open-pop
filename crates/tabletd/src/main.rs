//! `cosmic-tabletd` — automatic screen-rotation daemon for COSMIC (Pop!_OS). No GTK; ~0 CPU at rest.

mod daemon;
mod sensor;

use tabletd::config;

use std::process::ExitCode;
use std::sync::mpsc;

const USAGE: &str = "\
cosmic-tabletd: automatic screen rotation (COSMIC)

USAGE :
    cosmic-tabletd [OPTIONS]

OPTIONS :
    -h, --help       Show this help
    -V, --version    Show the version

CONFIG :
    ~/.config/cosmic-tablet-mode/config.json (same schema as v1)
";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    if let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "-V" | "--version" => {
                println!("cosmic-tabletd {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("argument inconnu : {other}\n");
                print!("{USAGE}");
                return ExitCode::from(2);
            }
        }
    }

    config::ensure();

    let sensor = match sensor::Sensor::claim() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[error] {e}");
            return ExitCode::FAILURE;
        }
    };

    let (tx, rx) = mpsc::channel();
    let _watcher = sensor.watch(tx);

    println!("[tabletd] started, listening to the accelerometer");
    match daemon::Daemon::run(rx) {
        // Abnormal loss of the sensor stream: exit with failure so that
        // `Restart=on-failure` restarts the service (a deliberate SIGTERM from
        // systemd never goes through this path).
        daemon::Stop::SensorLost => {
            eprintln!("[tabletd] stopping with failure (sensor lost)");
            ExitCode::FAILURE
        }
    }
}
