use gtk::gdk;
use gtk::glib;
use gtk::prelude::*;

use crate::{apply, prefer_software_renderer, Appearance};

/// Runs a single-window GTK application: software renderer, shared appearance on
/// startup, and a second activation presents the existing window instead of
/// calling `build`. `build` creates and presents the window.
pub fn run_single_window(
    app_id: &str,
    on_startup: fn(&gdk::Display),
    build: impl Fn(&gtk::Application) + 'static,
) -> glib::ExitCode {
    prefer_software_renderer();
    let app = gtk::Application::builder().application_id(app_id).build();
    app.connect_startup(move |_| {
        if let Some(display) = gdk::Display::default() {
            apply(&Appearance::shared(), &display);
            on_startup(&display);
        }
    });
    app.connect_activate(move |app| {
        if let Some(w) = app.windows().first() {
            w.present();
            return;
        }
        build(app);
    });
    app.run_with_args::<&str>(&[])
}
