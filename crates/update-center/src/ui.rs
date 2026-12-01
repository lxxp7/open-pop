//! "Update center" window.
//!
//! The scan (`apt list --upgradable`, `flatpak remote-ls`) runs on a **worker thread** (`async-channel` +
//! `glib::spawn_future_local`). Update commands go through `pop-tools-ui::dialogs::run_steps` (live output,
//! one system command at a time, list refreshed at the end). At startup the summary first shows the last
//! periodic check (`~/.cache/cosmic-update-center-rs/state`), then the fresh scan replaces it.

use gtk::glib;
use gtk::prelude::*;
use pop_tools_ui::dialogs;
use pop_tools_ui::widgets::ButtonKind;
use pop_tools_ui::widgets::{card, footer, footer_button, group, margins, row, style_window};
use pop_tools_ui::{apply, Appearance};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::check;
use crate::updates::{self, Item, APT_REFRESH, APT_UPGRADE, FLATPAK_UPDATE};
use pop_tools_ui::i18n::tf;

pub const APP_ID: &str = "com.github.cosmicupdatecenter.rs";

thread_local! {
    static WINDOW: RefCell<Option<Rc<Ui>>> = const { RefCell::new(None) };
}

struct Ui {
    window: gtk::ApplicationWindow,
    summary: gtk::Label,
    hint: gtk::Label,
    spinner: gtk::Spinner,
    refresh: gtk::Button,
    content: gtk::Box,
    scroller: gtk::ScrolledWindow,
    empty: gtk::Box,
    update_btn: gtk::Button,
    apt: RefCell<Vec<Item>>,
    flat: RefCell<Vec<Item>>,
    loading: Cell<bool>,
}

pub fn run() -> glib::ExitCode {
    pop_tools_ui::prefer_software_renderer();
    let app = gtk::Application::builder().application_id(APP_ID).build();
    app.connect_startup(|_| {
        if let Some(display) = gtk::gdk::Display::default() {
            apply(&Appearance::shared(), &display);
        }
    });
    app.connect_activate(|app| {
        if let Some(w) = app.windows().first() {
            w.present();
            return;
        }
        let ui = Ui::new(app);
        WINDOW.with(|w| *w.borrow_mut() = Some(ui.clone()));
        ui.window.present();
    });
    app.run_with_args::<&str>(&[])
}

fn apt_detail(item: &Item) -> String {
    format!("{} → {}", item.old, item.new)
}

fn flatpak_detail(item: &Item) -> String {
    if item.old.is_empty() {
        item.new.clone()
    } else {
        format!("{} ({})", item.new, item.old)
    }
}

impl Ui {
    fn new(app: &gtk::Application) -> Rc<Ui> {
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title("Update Center".to_string())
            .build();
        window.set_default_size(560, 640);
        style_window(&window);

        let refresh = gtk::Button::from_icon_name("view-refresh-symbolic");
        refresh.set_tooltip_text(Some("Refresh"));
        if let Some(header) = window.titlebar().and_downcast::<gtk::HeaderBar>() {
            header.pack_end(&refresh);
        }

        let outer = gtk::Box::new(gtk::Orientation::Vertical, 12);
        margins(&outer, 20);

        // Title + status line + activity indicator.
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let titles = gtk::Box::new(gtk::Orientation::Vertical, 2);
        titles.set_hexpand(true);
        let summary = gtk::Label::new(None);
        summary.set_xalign(0.0);
        summary.add_css_class("dialog-title");
        let hint = gtk::Label::new(None);
        hint.set_xalign(0.0);
        hint.add_css_class("dim-label");
        hint.set_visible(false);
        titles.append(&summary);
        titles.append(&hint);
        let spinner = gtk::Spinner::new();
        spinner.set_valign(gtk::Align::Center);
        spinner.set_visible(false);
        head.append(&titles);
        head.append(&spinner);
        outer.append(&head);

        let content = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_hexpand(true);
        scroller.set_vexpand(true);
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroller.set_child(Some(&content));
        outer.append(&scroller);

        // Empty state: a check mark and "No updates".
        let empty = gtk::Box::new(gtk::Orientation::Vertical, 10);
        empty.set_vexpand(true);
        empty.set_valign(gtk::Align::Center);
        empty.set_visible(false);
        let tick = gtk::Image::from_icon_name("emblem-ok-symbolic");
        tick.set_pixel_size(48);
        tick.set_opacity(0.6);
        let none = gtk::Label::new(Some("No updates"));
        none.add_css_class("dim-label");
        empty.append(&tick);
        empty.append(&none);
        outer.append(&empty);

        let check_btn = footer_button("Check for updates", ButtonKind::Normal);
        let update_btn = footer_button("Update everything", ButtonKind::Suggested);
        outer.append(&footer(&[&check_btn, &update_btn]));

        window.set_child(Some(&outer));

        let ui = Rc::new(Ui {
            window: window.clone(),
            summary,
            hint,
            spinner,
            refresh: refresh.clone(),
            content,
            scroller,
            empty,
            update_btn: update_btn.clone(),
            apt: RefCell::new(Vec::new()),
            flat: RefCell::new(Vec::new()),
            loading: Cell::new(false),
        });

        // Instant summary since the last periodic check.
        if let Some((a, f)) = check::last_counts() {
            ui.set_summary(a + f);
        }

        let weak = Rc::downgrade(&ui);
        refresh.connect_clicked(move |_| {
            if let Some(o) = weak.upgrade() {
                o.reload();
            }
        });
        let weak = Rc::downgrade(&ui);
        check_btn.connect_clicked(move |_| {
            if let Some(o) = weak.upgrade() {
                o.refresh_sources();
            }
        });
        let weak = Rc::downgrade(&ui);
        update_btn.connect_clicked(move |_| {
            if let Some(o) = weak.upgrade() {
                o.update_all();
            }
        });

        let key = gtk::EventControllerKey::new();
        let win = window.downgrade();
        key.connect_key_pressed(move |_, keyval, _, _| {
            if keyval == gtk::gdk::Key::Escape {
                if let Some(win) = win.upgrade() {
                    win.close();
                }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        window.add_controller(key);

        window.connect_close_request(|_| {
            WINDOW.with(|w| w.borrow_mut().take());
            glib::Propagation::Proceed
        });

        ui.reload();
        ui
    }

    fn set_summary(&self, total: usize) {
        if total == 0 {
            self.summary.set_text("Everything is up to date ✓");
            self.update_btn.set_sensitive(false);
        } else {
            self.summary
                .set_text(&tf("{n} update(s) available", &[("n", &total.to_string())]));
            self.update_btn.set_sensitive(true);
        }
    }

    /// Scan in progress: activity indicator + "Searching...".
    fn set_loading(&self, loading: bool) {
        self.loading.set(loading);
        self.spinner.set_visible(loading);
        if loading {
            self.spinner.start();
        } else {
            self.spinner.stop();
        }
        self.refresh.set_sensitive(!loading);
        if loading {
            // The title already says "Searching..." as long as no summary is known.
            self.hint.set_text("Checking…");
            self.hint.set_visible(self.summary.text() != "Checking…");
            self.update_btn.set_sensitive(false);
        } else {
            self.hint.set_visible(false);
        }
    }

    fn clear_content(&self) {
        while let Some(child) = self.content.first_child() {
            self.content.remove(&child);
        }
    }

    /// Rescans APT + Flatpak (off the main thread) and rebuilds the list.
    fn reload(self: &Rc<Self>) {
        if self.loading.get() {
            return;
        }
        if self.summary.text().is_empty() {
            self.summary.set_text("Checking…");
        }
        self.set_loading(true);

        let (tx, rx) = async_channel::bounded::<(Vec<Item>, Vec<Item>)>(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking((updates::list_apt(), updates::list_flatpak()));
        });

        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = rx.recv().await.ok();
            let Some(o) = weak.upgrade() else { return };
            o.set_loading(false);
            let Some((apt, flat)) = result else {
                // Scan lost (dead thread): do not leave "Searching...".
                o.set_summary(o.apt.borrow().len() + o.flat.borrow().len());
                return;
            };
            o.rebuild(apt, flat);
        });
    }

    fn rebuild(&self, apt: Vec<Item>, flat: Vec<Item>) {
        let total = apt.len() + flat.len();
        self.clear_content();
        self.set_summary(total);
        self.scroller.set_visible(total > 0);
        self.empty.set_visible(total == 0);

        if !apt.is_empty() {
            let rows: Vec<(String, String)> = apt
                .iter()
                .map(|i| (i.name.clone(), apt_detail(i)))
                .collect();
            section(&self.content, "System (APT)", &rows);
        }
        if !flat.is_empty() {
            let rows: Vec<(String, String)> = flat
                .iter()
                .map(|i| (i.name.clone(), flatpak_detail(i)))
                .collect();
            section(&self.content, "Applications (Flatpak)", &rows);
        }

        *self.apt.borrow_mut() = apt;
        *self.flat.borrow_mut() = flat;
    }

    fn refresh_sources(self: &Rc<Self>) {
        self.run_steps(vec![(APT_REFRESH.to_vec(), "apt-get update")], "Checking…");
    }

    fn update_all(self: &Rc<Self>) {
        let mut steps: Vec<(Vec<&str>, &str)> = Vec::new();
        if !self.apt.borrow().is_empty() {
            steps.push((APT_UPGRADE.to_vec(), "apt-get upgrade"));
        }
        if !self.flat.borrow().is_empty() {
            steps.push((FLATPAK_UPDATE.to_vec(), "flatpak update"));
        }
        if !steps.is_empty() {
            self.run_steps(steps, "Updating…");
        }
    }

    /// Live output window (non-modal, one system command at a time);
    /// the list is rescanned at the end, success or not.
    fn run_steps(self: &Rc<Self>, steps: Vec<(Vec<&str>, &str)>, title: &str) {
        let steps: Vec<(Vec<String>, String)> = steps
            .into_iter()
            .map(|(argv, label)| {
                (
                    argv.iter().map(|s| s.to_string()).collect(),
                    label.to_string(),
                )
            })
            .collect();
        let weak = Rc::downgrade(self);
        dialogs::run_steps(Some(self.window.upcast_ref()), steps, title, move || {
            if let Some(o) = weak.upgrade() {
                o.reload();
            }
        });
    }
}

/// Title "… (N)" then a rounded card, one `name | detail` row per item.
fn section(into: &gtk::Box, title: &str, rows: &[(String, String)]) {
    group(into, &format!("{title} ({})", rows.len()));
    let card = card(into);
    for (name, detail) in rows {
        let d = gtk::Label::new(Some(detail));
        d.set_xalign(1.0);
        d.add_css_class("dim-label");
        d.set_ellipsize(gtk::pango::EllipsizeMode::End);
        d.set_tooltip_text(Some(detail));
        row(&card, name, &d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str, new: &str, old: &str) -> Item {
        Item {
            name: name.into(),
            new: new.into(),
            old: old.into(),
        }
    }

    #[test]
    fn apt_detail_shows_old_then_new() {
        assert_eq!(
            apt_detail(&item("firefox", "128.0", "127.0")),
            "127.0 → 128.0"
        );
    }

    #[test]
    fn flatpak_detail_adds_the_branch_only_when_known() {
        assert_eq!(
            flatpak_detail(&item("org.x.App", "1.2", "stable")),
            "1.2 (stable)"
        );
        assert_eq!(flatpak_detail(&item("org.x.App", "1.2", "")), "1.2");
    }
}
