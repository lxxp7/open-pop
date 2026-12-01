//! `pop-osk doctor`: what the compositor and the session offer the virtual keyboard (protocols, environment variables, layout, daemon).

use smithay_client_toolkit::reexports::client::{
    globals::{registry_queue_init, GlobalListContents},
    protocol::wl_registry,
    Connection, Dispatch, QueueHandle,
};

use crate::{dbus, keymap};

struct Probe;

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Probe {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

fn mark(ok: bool) -> &'static str {
    if ok {
        "oui"
    } else {
        "NON"
    }
}

pub fn run() -> Result<(), String> {
    println!("pop-osk {}", env!("CARGO_PKG_VERSION"));
    let conn = Connection::connect_to_env().map_err(|e| format!("Wayland : {e}"))?;
    let (globals, _queue) =
        registry_queue_init::<Probe>(&conn).map_err(|e| format!("registre Wayland : {e}"))?;
    let names: Vec<String> = globals
        .contents()
        .clone_list()
        .into_iter()
        .map(|g| g.interface)
        .collect();
    let has = |n: &str| names.iter().any(|g| g == n);
    println!("Compositor protocols:");
    for (n, why) in [
        ("zwlr_layer_shell_v1", "keyboard window (required)"),
        ("zwp_input_method_manager_v2", "appearing on text fields"),
        (
            "zwp_text_input_manager_v3",
            "application side (text fields)",
        ),
        (
            "zwp_virtual_keyboard_manager_v1",
            "control keys and apps without text-input",
        ),
    ] {
        println!("  {n:<34} {:<4} {why}", mark(has(n)));
    }
    println!("Session :");
    for v in ["GTK_IM_MODULE", "QT_IM_MODULE", "XMODIFIERS"] {
        println!("  {v}={}", std::env::var(v).unwrap_or_default());
    }
    if std::env::var("GTK_IM_MODULE").is_ok_and(|v| v == "ibus") {
        println!(
            "  -> GTK_IM_MODULE=ibus : GTK apps do not use text-input-v3, the keyboard \n     does not open by itself for them (\"im-config -n none\" then log out and in); the button works."
        );
    }
    let names_x = keymap::system_names();
    println!(
        "COSMIC layout: {} {} (options: {})",
        names_x.layout,
        names_x.variant,
        if names_x.options.is_empty() {
            "none"
        } else {
            &names_x.options
        }
    );
    let cfg = tabletd::config::Config::load();
    let layouts: Vec<String> = keymap::layout_list(&names_x, &cfg.osk_layout)
        .iter()
        .map(keymap::LayoutId::label)
        .collect();
    println!("Offered layouts: {}", layouts.join(", "));
    println!(
        "Settings: osk_show={} osk_layout={} osk_height={} osk_opacity={}",
        cfg.osk_show, cfg.osk_layout, cfg.osk_height, cfg.osk_opacity
    );
    println!("Tablet mode: {}", mark(tabletd::mode::is_active()));
    println!(
        "Daemon: {}",
        match dbus::visible() {
            Some(true) => "running (keyboard visible)",
            Some(false) => "running (keyboard hidden)",
            None => "stopped",
        }
    );
    Ok(())
}
