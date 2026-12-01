//! Overlay surface via `gtk4-layer-shell` (feature `layer-shell`): no taskbar / Alt-Tab entry.

use gtk4_layer_shell::{KeyboardMode, Layer, LayerShell};

pub fn init(window: &gtk::ApplicationWindow) {
    window.init_layer_shell();
    window.set_namespace(Some("cosmic-app-organizer"));
    window.set_layer(Layer::Overlay);
    window.set_keyboard_mode(KeyboardMode::OnDemand);
}

/// Centered (unanchored) overlay that grabs the keyboard on open.
pub fn init_menu(window: &gtk::ApplicationWindow) {
    window.init_layer_shell();
    window.set_namespace(Some("cosmic-app-organizer-menu"));
    window.set_layer(Layer::Overlay);
    window.set_keyboard_mode(KeyboardMode::Exclusive);
}
