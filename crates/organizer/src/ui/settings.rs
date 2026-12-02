//! Settings window and hidden-apps management.

use gtk::gio;
use gtk::glib;
use gtk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

use crate::config::Config;
use crate::theme;
use crate::ui::dialogs;
use crate::ui::window::Organizer;
use crate::ui::HAVE_LAYER_SHELL;
use crate::updater;
use pop_tools_ui::i18n::tf;
use pop_tools_ui::widgets::{card, group, margins, row, scrolled_page};

/// Delay before applying a setting that rebuilds the grid or reloads the
/// CSS, so it does not run on every step of a numeric field or the slider.
const APPLY_DELAY_MS: u64 = 200;

fn debounce(slot: &Rc<RefCell<Option<glib::SourceId>>>, f: impl FnOnce() + 'static) {
    if let Some(id) = slot.borrow_mut().take() {
        id.remove();
    }
    let done = slot.clone();
    let id = glib::timeout_add_local_once(
        std::time::Duration::from_millis(APPLY_DELAY_MS),
        move || {
            done.borrow_mut().take();
            f();
        },
    );
    *slot.borrow_mut() = Some(id);
}

fn spin_row(
    this: &Rc<Organizer>,
    card: &gtk::Box,
    label: &str,
    (min, max, step): (f64, f64, f64),
    value: i32,
    set: impl Fn(&mut crate::config::Config, i32) + Copy + 'static,
) {
    let spin = gtk::SpinButton::with_range(min, max, step);
    spin.set_value(value as f64);
    let weak = Rc::downgrade(this);
    let slot = Rc::new(RefCell::new(None));
    spin.connect_value_changed(move |s| {
        let v = s.value() as i32;
        let weak = weak.clone();
        debounce(&slot, move || {
            if let Some(o) = weak.upgrade() {
                o.set_cfg(true, |cfg| set(cfg, v));
            }
        });
    });
    row(card, label, &spin);
}

fn layer_shell_note() -> gtk::Label {
    let note = gtk::Label::new(Some(&String::from(
        "Tip: install gtk4-layer-shell to get out of the \
         taskbar (see README).",
    )));
    note.set_xalign(0.0);
    note.set_wrap(true);
    note.add_css_class("dim-label");
    note
}

impl Organizer {
    /// Non-modal (it coexists with the other windows) and unique: reopening it
    /// brings the existing window back. It closes with the main window,
    /// on which all its buttons depend.
    pub fn open_settings(self: &Rc<Self>) {
        if dialogs::present_existing("settings") {
            return;
        }
        let cfg = self.config();
        let win = dialogs::dialog_window(&self.window, "Settings");
        win.set_destroy_with_parent(true);
        dialogs::register("settings", &win);
        win.set_default_size(460, 640);
        let boxed = gtk::Box::new(gtk::Orientation::Vertical, 8);
        margins(&boxed, 20);
        self.theme_section(&boxed, &cfg);
        self.grid_section(&boxed, &cfg);
        self.frequent_section(&boxed, &cfg);
        self.behavior_section(&boxed, &cfg);
        self.system_section(&boxed);
        self.update_section(&boxed);
        if !HAVE_LAYER_SHELL {
            boxed.append(&layer_shell_note());
        }
        boxed.append(&self.footer_buttons(&win));

        win.set_child(Some(&scrolled_page(&boxed)));
        dialogs::close_on_escape(&win);
        win.present();
    }

    fn theme_section(self: &Rc<Self>, boxed: &gtk::Box, cfg: &Config) {
        group(boxed, "Theme");
        let c = card(boxed);
        let dd = gtk::DropDown::from_strings(&[
            "System",
            "Dark",
            "Light",
            "OLED",
            "OLED Nebula",
            "Transparent",
        ]);
        dd.set_selected(
            theme::THEME_KEYS
                .iter()
                .position(|k| *k == cfg.theme)
                .unwrap_or(0) as u32,
        );
        let ts = gtk::DropDown::from_strings(&["Small", "Normal", "Large"]);
        ts.set_selected(
            theme::TextSize::KEYS
                .iter()
                .position(|k| *k == cfg.text_size)
                .unwrap_or(1) as u32,
        );
        let opacity = gtk::Scale::with_range(
            gtk::Orientation::Horizontal,
            theme::GLASS_OPACITY_MIN as f64,
            theme::GLASS_OPACITY_MAX as f64,
            1.0,
        );
        opacity.set_value(cfg.glass_opacity as f64);
        opacity.set_draw_value(false);
        opacity.set_size_request(170, -1);
        row(&c, "Appearance", &dd);
        row(&c, "Text size", &ts);
        let opacity_row = row(&c, "Glass opacity", &opacity);
        opacity_row.set_visible(cfg.theme == "transparent");

        let weak = Rc::downgrade(self);
        let opacity_row_ref = opacity_row.downgrade();
        dd.connect_selected_notify(move |d| {
            let Some(o) = weak.upgrade() else { return };
            let name = theme::THEME_KEYS
                .get(d.selected() as usize)
                .copied()
                .unwrap_or("system");
            o.set_cfg(false, |cfg| cfg.theme = name.to_string());
            o.ctx().apply_look(&o.config());
            if let Some(r) = opacity_row_ref.upgrade() {
                r.set_visible(name == "transparent");
            }
        });
        let weak = Rc::downgrade(self);
        ts.connect_selected_notify(move |d| {
            let Some(o) = weak.upgrade() else { return };
            let key = theme::TextSize::KEYS
                .get(d.selected() as usize)
                .copied()
                .unwrap_or("normal");
            o.set_cfg(false, |cfg| cfg.text_size = key.to_string());
            o.ctx().apply_look(&o.config());
        });
        let weak = Rc::downgrade(self);
        let slot = Rc::new(RefCell::new(None));
        opacity.connect_value_changed(move |s| {
            let v = s.value().round() as i32;
            let weak = weak.clone();
            debounce(&slot, move || {
                if let Some(o) = weak.upgrade() {
                    o.set_cfg(false, |cfg| cfg.glass_opacity = v);
                    o.ctx().apply_look(&o.config());
                }
            });
        });
    }

    fn grid_section(self: &Rc<Self>, boxed: &gtk::Box, cfg: &Config) {
        group(boxed, "Grid");
        let c = card(boxed);
        let adj = gtk::Adjustment::new(cfg.icon_size as f64, 24.0, 96.0, 2.0, 8.0, 0.0);
        let spin = gtk::SpinButton::new(Some(&adj), 1.0, 0);
        let weak = Rc::downgrade(self);
        spin.connect_value_changed(move |s| {
            if let Some(o) = weak.upgrade() {
                o.set_icon_size(s.value() as i32);
            }
        });
        row(&c, "Icon size (px)", &spin);
        spin_row(
            self,
            &c,
            "Tile width (px)",
            (64.0, 180.0, 4.0),
            cfg.tile_width,
            |cfg, v| cfg.tile_width = v,
        );
        spin_row(
            self,
            &c,
            "Name lines",
            (1.0, 3.0, 1.0),
            cfg.tile_label_lines,
            |cfg, v| cfg.tile_label_lines = v,
        );
        spin_row(
            self,
            &c,
            "Max columns",
            (2.0, 40.0, 1.0),
            cfg.max_columns,
            |cfg, v| cfg.max_columns = v,
        );
    }

    fn frequent_section(self: &Rc<Self>, boxed: &gtk::Box, cfg: &Config) {
        group(boxed, "Frequent");
        let c = card(boxed);
        let sw = gtk::Switch::new();
        sw.set_active(cfg.show_frequents);
        let weak = Rc::downgrade(self);
        sw.connect_state_set(move |_, state| {
            if let Some(o) = weak.upgrade() {
                o.set_cfg(true, |cfg| cfg.show_frequents = state);
            }
            glib::Propagation::Proceed
        });
        row(&c, "Show frequent apps", &sw);
        spin_row(
            self,
            &c,
            "Number of frequent apps",
            (1.0, 20.0, 1.0),
            cfg.frequents_count as i32,
            |cfg, v| cfg.frequents_count = v.max(1) as usize,
        );
    }

    fn behavior_section(self: &Rc<Self>, boxed: &gtk::Box, cfg: &Config) {
        group(boxed, "Behavior (applet mode)");
        let c = card(boxed);
        let sw = gtk::Switch::new();
        sw.set_active(cfg.close_on_unfocus);
        let weak = Rc::downgrade(self);
        sw.connect_state_set(move |_, state| {
            if let Some(o) = weak.upgrade() {
                o.set_cfg(false, |cfg| cfg.close_on_unfocus = state);
            }
            glib::Propagation::Proceed
        });
        row(&c, "Hide when clicking away", &sw);

        let hidden_btn = gtk::Button::with_label("Manage hidden apps");
        let weak = Rc::downgrade(self);
        hidden_btn.connect_clicked(move |_| {
            if let Some(o) = weak.upgrade() {
                o.manage_hidden();
            }
        });
        row(&c, "Hidden apps", &hidden_btn);
    }

    fn system_section(self: &Rc<Self>, boxed: &gtk::Box) {
        group(boxed, "System");
        let c = card(boxed);
        let sysbtn = gtk::Button::with_label("Update the system");
        sysbtn.add_css_class("suggested-action");
        let weak = Rc::downgrade(self);
        sysbtn.connect_clicked(move |_| {
            if let Some(o) = weak.upgrade() {
                o.update_system();
            }
        });
        row(
            &c,
            "Updates APT packages and Flatpak applications.",
            &sysbtn,
        );
    }

    fn update_section(self: &Rc<Self>, boxed: &gtk::Box) {
        group(boxed, "Update");
        let c = card(boxed);
        let upbtn = gtk::Button::with_label("Check for updates");
        let weak = Rc::downgrade(self);
        upbtn.connect_clicked(move |b| {
            if let Some(o) = weak.upgrade() {
                o.check_update(b);
            }
        });
        let vrow = row(
            &c,
            &tf("Version {v}", &[("v", updater::local_version())]),
            &upbtn,
        );
        if let Some(label) = vrow.first_child() {
            label.add_css_class("dim-label");
        }
    }

    fn footer_buttons(self: &Rc<Self>, win: &gtk::Window) -> gtk::Box {
        let btns = dialogs::button_row();
        btns.set_margin_top(10);
        let quit_btn = gtk::Button::with_label("Quit organizer");
        quit_btn.add_css_class("destructive-action");
        let weak = Rc::downgrade(self);
        let win_quit = win.downgrade();
        quit_btn.connect_clicked(move |_| {
            let Some(o) = weak.upgrade() else { return };
            let quit = {
                let win_quit = win_quit.clone();
                move || {
                    if let Some(win) = win_quit.upgrade() {
                        win.destroy();
                    }
                    if let Some(app) = gio::Application::default() {
                        app.quit();
                    }
                }
            };
            // Quitting would take an ongoing update or uninstall with it.
            if dialogs::jobs_active() {
                dialogs::ask_detached(
                    &o.window,
                    &String::from(
                        "Operations are in progress: quitting will interrupt them.\n\n\
                        Quit anyway?",
                    ),
                    quit,
                );
            } else {
                quit();
            }
        });
        let close_btn = gtk::Button::with_label("Close");
        close_btn.add_css_class("suggested-action");
        let win_close = win.downgrade();
        close_btn.connect_clicked(move |_| {
            if let Some(win) = win_close.upgrade() {
                win.destroy();
            }
        });
        btns.append(&quit_btn);
        btns.append(&close_btn);
        btns
    }

    pub fn manage_hidden(self: &Rc<Self>) {
        if dialogs::present_existing("hidden") {
            return;
        }
        let win = dialogs::dialog_window(&self.window, "Hidden apps");
        win.set_destroy_with_parent(true);
        dialogs::register("hidden", &win);
        win.set_default_size(400, 440);
        let boxed = gtk::Box::new(gtk::Orientation::Vertical, 12);
        margins(&boxed, 18);

        let hidden = self.hidden_apps();
        if hidden.is_empty() {
            let lbl = gtk::Label::new(Some("No hidden app."));
            lbl.set_xalign(0.0);
            lbl.add_css_class("dim-label");
            boxed.append(&lbl);
        } else {
            let listbox = gtk::ListBox::new();
            listbox.add_css_class("boxed-list");
            listbox.set_selection_mode(gtk::SelectionMode::None);
            for (id, name) in hidden {
                let r = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                margins(&r, 6);
                let lbl = gtk::Label::new(Some(&name));
                lbl.set_xalign(0.0);
                lbl.set_hexpand(true);
                lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
                r.append(&lbl);
                let btn = gtk::Button::with_label("Show");
                let weak = Rc::downgrade(self);
                let win_row = win.downgrade();
                btn.connect_clicked(move |_| {
                    if let Some(o) = weak.upgrade() {
                        o.unhide_app(&id);
                        if let Some(win) = win_row.upgrade() {
                            win.destroy();
                        }
                        o.manage_hidden();
                    }
                });
                r.append(&btn);
                listbox.append(&r);
            }
            let sc = gtk::ScrolledWindow::new();
            sc.set_hexpand(true);
            sc.set_vexpand(true);
            sc.set_child(Some(&listbox));
            boxed.append(&sc);
        }
        let btns = dialogs::button_row();
        let close = gtk::Button::with_label("Close");
        close.add_css_class("suggested-action");
        let win_close = win.downgrade();
        close.connect_clicked(move |_| {
            if let Some(win) = win_close.upgrade() {
                win.destroy();
            }
        });
        btns.append(&close);
        boxed.append(&btns);
        win.set_child(Some(&boxed));
        dialogs::close_on_escape(&win);
        win.present();
    }

    fn check_update(self: &Rc<Self>, btn: &gtk::Button) {
        btn.set_sensitive(false);
        btn.set_label("Checking…");

        let (tx, rx) = async_channel::bounded::<Option<String>>(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(updater::remote_version());
        });

        let weak = Rc::downgrade(self);
        let btn = btn.clone();
        glib::spawn_future_local(async move {
            let remote = rx.recv().await.unwrap_or(None);
            btn.set_sensitive(true);
            btn.set_label("Check for updates");
            let Some(o) = weak.upgrade() else { return };
            let local = updater::local_version();
            match remote {
                None => dialogs::error(&o.window, "Could not reach the repository (network?)."),
                Some(remote) if !updater::is_newer(&remote, local) => dialogs::info(
                    &o.window,
                    &tf("The application is up to date ({v}).", &[("v", local)]),
                ),
                Some(remote) => {
                    let parent = o.window.clone().upcast::<gtk::Window>().downgrade();
                    dialogs::ask_detached(
                        &o.window,
                        &tf(
                            "Version {new} available (you have {old}).\n\n\
                             Download and install now?",
                            &[("new", &remote), ("old", local)],
                        ),
                        move || start_update(&parent),
                    );
                }
            }
        });
    }
}

/// Starts the update. Independent of the `Organizer` (the confirmation may
/// have outlived the grid): the progress window attaches to `parent`
/// if it is still there, and its "Restart" button only depends on the app.
fn start_update(parent: &glib::WeakRef<gtk::Window>) {
    let win = dialogs::live_parent(parent);
    let parent = parent.clone();
    dialogs::run_update(win.as_ref(), move || restart(&parent));
}

/// Free function: the "Restart now" button must work even if the grid
/// was closed (applet mode) and its `Organizer` freed. Only
/// `gio::Application::default()` is used, not the window. If system commands
/// are still running, ask first: quitting would kill them.
fn restart(parent: &glib::WeakRef<gtk::Window>) {
    if !dialogs::jobs_active() {
        restart_now(parent);
        return;
    }
    let message = String::from(
        "Operations are in progress: restarting will interrupt them.\n\n\
        Restart anyway?",
    );
    match dialogs::live_parent(parent) {
        Some(win) => {
            let parent = parent.clone();
            dialogs::ask_detached(&win, &message, move || restart_now(&parent));
        }
        // No window to ask in: do not cut the commands.
        None => eprintln!("restart postponed: operations are in progress"),
    }
}

fn restart_now(parent: &glib::WeakRef<gtk::Window>) {
    let installed = crate::shortcut::install_dir().join("cosmic-app-organizer");
    let exe = if installed.exists() {
        installed
    } else {
        std::env::current_exe().unwrap_or(installed)
    };
    let mut cmd = std::process::Command::new(exe);
    cmd.stdin(std::process::Stdio::null());
    // The new binary must see the original environment, otherwise it would take
    // the `GSK_RENDERER=cairo` set by this instance for a user choice
    // and pass it on to the applications it launches.
    crate::menu::exec::apply_child_env(&mut cmd);
    // The new binary must not receive the SIGHUP that comes with the death of the
    // resident instance. `process_group(0)` moves it out of the current process group.
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    match cmd.spawn() {
        Ok(_) => {
            if let Some(app) = gio::Application::default() {
                app.quit();
            }
        }
        Err(e) => match dialogs::live_parent(parent) {
            Some(win) => dialogs::error(&win, &e.to_string()),
            None => eprintln!("restart failed: {e}"),
        },
    }
}
