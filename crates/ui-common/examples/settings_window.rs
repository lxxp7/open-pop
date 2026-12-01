//! Minimal settings window in the suite's style.
//! `cargo run -p pop-tools-ui --example settings_window`

use gtk::prelude::*;
use pop_tools_ui::widgets::{footer_button, row, ButtonKind, SettingsWindow};
use pop_tools_ui::{apply, Appearance};

fn main() -> gtk::glib::ExitCode {
    let app = gtk::Application::builder()
        .application_id("org.example.UiDemo")
        .build();
    app.connect_startup(|_| {
        if let Some(display) = gtk::gdk::Display::default() {
            apply(&Appearance::shared(), &display);
        }
    });
    app.connect_activate(|app| {
        let page = SettingsWindow::new(None, "Demo", (440, 360));
        page.window.set_application(Some(app));
        let card = page.section("General");
        row(&card, "Activer", &gtk::Switch::new());
        row(&card, "Nom", &gtk::Entry::new());
        let close = footer_button("Close", ButtonKind::Suggested);
        let win = page.window.downgrade();
        close.connect_clicked(move |_| {
            if let Some(win) = win.upgrade() {
                win.destroy();
            }
        });
        page.footer(&[&close]);
        page.present();
    });
    app.run()
}
