//! `pop-osk` — touch virtual keyboard for COSMIC (Pop!_OS), native Wayland
//! (input method v2 + virtual keyboard + layer-shell), no GTK.

mod app;
mod dbus;
mod doctor;
mod dump;
mod ime;
mod keymap;
mod layout;
mod mods;
mod proto;
mod render;
mod theme;
mod ui;
mod vis;

use std::process::ExitCode;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

const APPLET_ID: &str = "com.github.poposk.PanelButton";

const USAGE: &str = "\
pop-osk — touch virtual keyboard for COSMIC

USAGE:
    pop-osk                 starts the daemon (same as `daemon`)
    pop-osk daemon [--show] resident daemon: the keyboard appears on text fields
                               (osk_show setting); --show shows it right away
    pop-osk show|hide|toggle|status
                               drives the daemon (show/toggle start it when needed)
    pop-osk quit            stops the daemon
    pop-osk panel add|remove|status
                               button in the COSMIC top bar
    pop-osk doctor             diagnostics: protocols, IM variables, layout, daemon
    pop-osk dump FILE.png [page] [theme] [WxH] [shift]
                               renders the keyboard to a PNG (no Wayland)

OPTIONS:
    -h, --help     help
    -V, --version  version

SETTINGS (config shared with tablet mode, optional keys):
    ~/.config/cosmic-tablet-mode/config.json
    osk_show    tablet | always | never   automatic appearance (default: tablet)
    osk_layout  auto | fr | us | fr:azerty  layout (default: COSMIC's)
    osk_height  25-60                     height in % of the screen (default: 38)
    osk_opacity 40-100                    opacity in % (default: 100)
";

fn daemon(show_now: bool) -> ExitCode {
    let (tx, rx) = smithay_client_toolkit::reexports::calloop::channel::channel::<app::Cmd>();
    let visible = Arc::new(AtomicBool::new(false));
    // Single instance: if the name is taken, another daemon is already running.
    let _conn = match dbus::serve(tx, visible.clone()) {
        Ok(c) => c,
        Err(e) => {
            if dbus::is_running() {
                eprintln!("[pop-osk] already running");
                return ExitCode::SUCCESS;
            }
            eprintln!("[pop-osk] D-Bus : {e}");
            return ExitCode::FAILURE;
        }
    };
    match app::run(show_now, rx, visible) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("[pop-osk] {e}");
            ExitCode::FAILURE
        }
    }
}

fn control(cmd: &str) -> ExitCode {
    let needs_daemon = matches!(cmd, "show" | "toggle");
    if needs_daemon {
        if let Err(e) = dbus::start_daemon() {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    } else if !dbus::is_running() {
        println!("stopped");
        return ExitCode::SUCCESS;
    }
    let method = match cmd {
        "show" => "Show",
        "hide" => "Hide",
        "toggle" => "Toggle",
        _ => "Quit",
    };
    match dbus::call(method) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn tap(label: &str) -> ExitCode {
    match dbus::call_with("DebugTap", label) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn status() -> ExitCode {
    println!(
        "{}",
        match dbus::visible() {
            Some(true) => "visible",
            Some(false) => "hidden",
            None => "stopped",
        }
    );
    ExitCode::SUCCESS
}

fn panel(sub: Option<&str>) -> ExitCode {
    use common::panel::{self, Added, Removed};
    let file = panel::wing_file();
    match sub {
        Some("add") => match panel::add(&file, APPLET_ID) {
            Ok(Added::Done { backup }) => {
                if let Some(b) = backup {
                    println!("✓ Backup created: {}", b.display());
                }
                println!("✓ Button added to the top bar (restart cosmic-panel to show it).");
                ExitCode::SUCCESS
            }
            Ok(Added::AlreadyThere) => {
                println!("✓ Already present in the top bar.");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("!! {e}");
                ExitCode::FAILURE
            }
        },
        Some("remove") => match panel::remove(&file, APPLET_ID) {
            Ok(Removed::Done) => {
                println!("✓ Button removed.");
                ExitCode::SUCCESS
            }
            Ok(Removed::NotThere) => {
                println!("The button was not present.");
                ExitCode::SUCCESS
            }
            Ok(Removed::NoConfig) => {
                println!("Nothing to do (panel config missing).");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("!! {e}");
                ExitCode::FAILURE
            }
        },
        _ => {
            println!(
                "{}",
                if panel::is_present(&file, APPLET_ID) {
                    "present"
                } else {
                    "absent"
                }
            );
            ExitCode::SUCCESS
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("daemon") => daemon(args.iter().any(|a| a == "--show")),
        Some("show" | "hide" | "toggle" | "quit") => control(&args[0]),
        Some("status") => status(),
        Some("tap") if args.len() == 2 => tap(&args[1]),
        Some("panel") => panel(args.get(1).map(String::as_str)),
        Some("doctor") => match doctor::run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        },
        Some("dump") => match dump::run(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        },
        Some("-h" | "--help") => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        Some("-V" | "--version") => {
            println!("pop-osk {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("unknown argument: {other}\n");
            eprint!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
