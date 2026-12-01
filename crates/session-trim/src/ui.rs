//! "Resource optimizer" window. Nothing is applied without a click.
//!
//! Measurement (`pgrep` + `/proc` + `systemctl`, ~15 subprocesses every 5 s) runs on a **worker thread**, not
//! on the GLib loop: the thread sends a full snapshot over an `async_channel`, the loop applies it
//! (`glib::spawn_future_local`). The re-measure timer is disarmed when the window closes.

use gtk::glib;
use gtk::prelude::*;
use pop_tools_ui::widgets::{card, footer_button, group, margins, style_window, ButtonKind};
use pop_tools_ui::{apply, Appearance};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use crate::catalog::{ESSENTIAL, IDLE_CHOICES, RESIDENT_TOOLS, SERVICES, TRIMMABLE};
use crate::config;
use crate::measure::{self, human};
use crate::shim;
use pop_tools_ui::i18n::tf;

/// The periodic tick only measures while the window is active: otherwise we spend CPU
/// (about twenty subprocesses) for a display nobody sees.
fn tick_measures(active: bool) -> bool {
    active
}

/// On focus change: remeasure if it was gained after skipped ticks.
fn remeasure_on_focus(active: bool, stale: bool) -> bool {
    active && stale
}

pub const APP_ID: &str = "com.github.cosmicresources.rs";

thread_local! {
    static WINDOW: RefCell<Option<Rc<Ui>>> = const { RefCell::new(None) };
}

struct Ui {
    window: gtk::ApplicationWindow,
    notice: gtk::Box,
    banner: gtk::Label,
    total: gtk::Label,
    spinner: gtk::Spinner,
    refresh_btn: gtk::Button,
    mem_labels: RefCell<HashMap<String, gtk::Label>>,
    config: RefCell<serde_json::Map<String, serde_json::Value>>,
    refresh_timer: RefCell<Option<glib::SourceId>>,
    refreshing: Cell<bool>,
    /// Ticks were skipped (inactive window): remeasure when focus returns.
    stale: Cell<bool>,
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
        // Second activation: bring the existing window forward.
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

fn row(title: &str, subtitle: &str, widgets: &[&gtk::Widget]) -> gtk::Box {
    let boxed = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    boxed.add_css_class("setting-row");

    let texts = gtk::Box::new(gtk::Orientation::Vertical, 2);
    texts.set_hexpand(true);
    texts.set_valign(gtk::Align::Center);
    let label = gtk::Label::new(Some(title));
    label.set_xalign(0.0);
    label.add_css_class("heading");
    texts.append(&label);
    if !subtitle.is_empty() {
        let hint = gtk::Label::new(Some(subtitle));
        hint.set_xalign(0.0);
        hint.set_wrap(true);
        hint.add_css_class("dim-label");
        texts.append(&hint);
    }
    boxed.append(&texts);
    for w in widgets {
        w.set_valign(gtk::Align::Center);
        boxed.append(*w);
    }
    boxed
}

fn section(title: &str, subtitle: &str) -> (gtk::Box, gtk::Box) {
    let outer = gtk::Box::new(gtk::Orientation::Vertical, 6);
    group(&outer, title);
    if !subtitle.is_empty() {
        let hint = gtk::Label::new(Some(subtitle));
        hint.set_xalign(0.0);
        hint.set_wrap(true);
        hint.set_margin_start(4);
        hint.set_margin_end(4);
        hint.add_css_class("dim-label");
        outer.append(&hint);
    }
    let rows = card(&outer);
    (outer, rows)
}

fn mem_label(text: &str, min_width: i32) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.add_css_class("numeric");
    l.add_css_class("dim-label");
    if min_width > 0 {
        l.set_size_request(min_width, -1);
    }
    l
}

impl Ui {
    fn new(app: &gtk::Application) -> Rc<Ui> {
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title("Resource optimizer".to_string())
            .build();
        window.set_default_size(760, 820);
        style_window(&window);

        let refresh = gtk::Button::from_icon_name("view-refresh-symbolic");
        refresh.set_tooltip_text(Some("Measure again"));
        if let Some(header) = window.titlebar().and_downcast::<gtk::HeaderBar>() {
            header.pack_end(&refresh);
        }

        let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
        window.set_child(Some(&outer));

        let notice = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        notice.add_css_class("setting-card");
        notice.set_margin_top(14);
        notice.set_margin_start(20);
        notice.set_margin_end(20);
        notice.set_visible(false);
        let banner = gtk::Label::new(None);
        banner.set_xalign(0.0);
        banner.set_wrap(true);
        banner.set_hexpand(true);
        banner.set_margin_top(10);
        banner.set_margin_bottom(10);
        banner.set_margin_start(14);
        banner.set_margin_end(14);
        notice.append(&banner);
        outer.append(&notice);

        let scroller = gtk::ScrolledWindow::new();
        scroller.set_hexpand(true);
        scroller.set_vexpand(true);
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        outer.append(&scroller);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 18);
        margins(&content, 20);
        scroller.set_child(Some(&content));

        let bottom = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        bottom.set_margin_top(12);
        bottom.set_margin_start(20);
        bottom.set_margin_end(20);
        bottom.set_margin_bottom(16);
        let spinner = gtk::Spinner::new();
        spinner.set_visible(false);
        let total = gtk::Label::new(None);
        total.set_xalign(0.0);
        total.set_hexpand(true);
        total.set_wrap(true);
        let apply_btn = footer_button("Apply now", ButtonKind::Suggested);
        apply_btn.set_tooltip_text(Some(&String::from(
            "Restarts the neutralized components in their inert form, \
             without reopening the session",
        )));
        apply_btn.set_valign(gtk::Align::Center);
        bottom.append(&spinner);
        bottom.append(&total);
        bottom.append(&apply_btn);
        outer.append(&bottom);

        let ui = Rc::new(Ui {
            window: window.clone(),
            notice,
            banner,
            total,
            spinner,
            refresh_btn: refresh.clone(),
            mem_labels: RefCell::new(HashMap::new()),
            config: RefCell::new(config::load()),
            refresh_timer: RefCell::new(None),
            refreshing: Cell::new(false),
            stale: Cell::new(false),
        });

        ui.build_components(&content);
        ui.build_idle(&content);
        ui.build_services(&content);
        ui.build_essential(&content);

        let weak = Rc::downgrade(&ui);
        refresh.connect_clicked(move |_| {
            if let Some(o) = weak.upgrade() {
                o.refresh(true);
            }
        });
        let weak = Rc::downgrade(&ui);
        apply_btn.connect_clicked(move |_| {
            if let Some(o) = weak.upgrade() {
                o.on_apply();
            }
        });

        // Periodic re-measure: figures move; a frozen window misleads.
        let weak = Rc::downgrade(&ui);
        let id = glib::timeout_add_seconds_local(5, move || match weak.upgrade() {
            Some(o) => {
                if tick_measures(o.window.is_active()) {
                    o.refresh(false);
                } else {
                    // Window in the background: ~20 subprocesses avoided.
                    o.stale.set(true);
                }
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
        *ui.refresh_timer.borrow_mut() = Some(id);

        // Focus back: an immediate reading if ticks were skipped.
        let weak = Rc::downgrade(&ui);
        window.connect_is_active_notify(move |w| {
            if let Some(o) = weak.upgrade() {
                if remeasure_on_focus(w.is_active(), o.stale.get()) {
                    o.stale.set(false);
                    o.refresh(false);
                }
            }
        });

        window.connect_close_request(|_| {
            let removed = WINDOW.with(|w| w.borrow_mut().take());
            if let Some(ui) = removed {
                if let Some(id) = ui.refresh_timer.borrow_mut().take() {
                    id.remove();
                }
            }
            glib::Propagation::Proceed
        });

        ui.refresh(true);
        ui
    }

    fn register_mem(&self, key: &str, label: &gtk::Label) {
        self.mem_labels
            .borrow_mut()
            .insert(key.to_string(), label.clone());
    }

    fn build_components(self: &Rc<Self>, parent: &gtk::Box) {
        let (box_, rows) = section(
            "COSMIC components",
            &String::from(
                "cosmic-session hardcodes its list and invokes them by name. An \
                inert replacement in ~/.local/bin, which comes before /usr/bin, \
                is enough to stop them from starting, without touching the \
                system binaries.",
            ),
        );
        for (name, title, cost) in TRIMMABLE {
            let mem = mem_label("—", 70);
            self.register_mem(name, &mem);

            let sw = gtk::Switch::new();
            let shimmed = shim::is_shimmed(name);
            sw.set_active(!shimmed);
            sw.set_tooltip_text(Some(&String::from(if shimmed {
                "Neutralized"
            } else {
                "Active"
            })));

            let weak = Rc::downgrade(self);
            let name = name.to_string();
            sw.connect_active_notify(move |sw| {
                if let Some(o) = weak.upgrade() {
                    o.on_toggle(sw, &name);
                }
            });

            rows.append(&row(title, cost, &[mem.upcast_ref(), sw.upcast_ref()]));
        }
        parent.append(&box_);
    }

    fn build_idle(self: &Rc<Self>, parent: &gtk::Box) {
        let (box_, rows) = section(
            "Shutdown after inactivity",
            &String::from(
                "These tools stay in memory once closed, to reopen \
                instantly. After the chosen delay without being reopened, they \
                quit and give their memory back. Desktop widgets are \
                excluded: they must run all the time.",
            ),
        );

        let labels: Vec<String> = IDLE_CHOICES.iter().map(|(_, l)| l.to_string()).collect();
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let combo = gtk::DropDown::from_strings(&labels);
        let current = common::config::idle_quit_minutes(&self.config.borrow());
        let selected = IDLE_CHOICES
            .iter()
            .position(|(m, _)| *m == current)
            .unwrap_or(0);
        combo.set_selected(selected as u32);

        let weak = Rc::downgrade(self);
        combo.connect_selected_notify(move |c| {
            if let Some(o) = weak.upgrade() {
                o.on_idle_changed(c.selected());
            }
        });
        rows.append(&row(
            "Quit after",
            "Applies at the next launch of each tool",
            &[combo.upcast_ref()],
        ));

        for (proc, title) in RESIDENT_TOOLS {
            let mem = mem_label("—", 0);
            self.register_mem(proc, &mem);
            rows.append(&row(title, "Resident", &[mem.upcast_ref()]));
        }
        parent.append(&box_);
    }

    fn build_services(self: &Rc<Self>, parent: &gtk::Box) {
        let (box_, rows) = section(
            "System services",
            &String::from(
                "Changing a service requires administrator rights: the \
                window measures and provides the command, it does not run it.",
            ),
        );
        for (unit, title, desc) in SERVICES {
            let mem = mem_label("—", 0);
            self.register_mem(&format!("svc:{unit}"), &mem);

            let copy = gtk::Button::from_icon_name("edit-copy-symbolic");
            copy.set_tooltip_text(Some(&tf(
                "Copy \"sudo systemctl disable --now {unit}\"",
                &[("unit", unit)],
            )));
            let weak = Rc::downgrade(self);
            let unit = unit.to_string();
            copy.connect_clicked(move |_| {
                if let Some(o) = weak.upgrade() {
                    o.on_copy(&unit);
                }
            });

            rows.append(&row(title, desc, &[mem.upcast_ref(), copy.upcast_ref()]));
        }
        parent.append(&box_);
    }

    fn build_essential(self: &Rc<Self>, parent: &gtk::Box) {
        let (box_, rows) = section(
            "Essentials",
            &String::from(
                "Shown so you can see where the memory goes. Neutralizing them \
                would break the session, so they cannot be changed.",
            ),
        );
        for name in ESSENTIAL {
            let mem = mem_label("—", 0);
            self.register_mem(name, &mem);
            rows.append(&row(name, "", &[mem.upcast_ref()]));
        }
        parent.append(&box_);
    }

    fn on_toggle(self: &Rc<Self>, switch: &gtk::Switch, name: &str) {
        let active = switch.is_active();
        if let Err(e) = shim::set_shim(name, !active) {
            self.notify(&tf(
                "Failed on {name}: {err}",
                &[("name", name), ("err", &e.to_string())],
            ));
            return;
        }
        switch.set_tooltip_text(Some(&String::from(if active {
            "Active"
        } else {
            "Neutralized"
        })));
        self.notify(&String::from(
            "Effective at the next login, or right away \
             with \"Apply now\".",
        ));
    }

    fn on_idle_changed(self: &Rc<Self>, index: u32) {
        let minutes = IDLE_CHOICES
            .get(index as usize)
            .map(|(m, _)| *m)
            .unwrap_or(0);
        {
            let mut cfg = self.config.borrow_mut();
            config::set_idle_quit_minutes(&mut cfg, minutes);
        }
        self.notify(&String::from(
            "Tools already running keep the old delay until their \
             next start.",
        ));
    }

    fn on_copy(self: &Rc<Self>, unit: &str) {
        let cmd = format!("sudo systemctl disable --now {unit}");
        self.window.clipboard().set_text(&cmd);
        self.notify(&tf(
            "Command for {unit} copied: paste it into a terminal.",
            &[("unit", unit)],
        ));
    }

    fn on_apply(self: &Rc<Self>) {
        let names: Vec<&str> = TRIMMABLE
            .iter()
            .map(|(n, _, _)| *n)
            .filter(|n| shim::is_shimmed(n))
            .collect();
        if names.is_empty() {
            self.notify("No neutralized component.");
            return;
        }
        let count = shim::apply_now(&names);
        self.notify(&tf(
            "{count} process(es) restarted in inert form.",
            &[("count", &count.to_string())],
        ));
        let weak = Rc::downgrade(self);
        glib::timeout_add_seconds_local_once(3, move || {
            if let Some(o) = weak.upgrade() {
                o.refresh(false);
            }
        });
    }

    fn notify(&self, text: &str) {
        self.banner.set_text(text);
        self.notice.set_visible(true);
    }

    /// `visible`: shows activity (indicator); the silent periodic
    /// remeasure does not make the window blink every 5 s.
    fn refresh(self: &Rc<Self>, visible: bool) {
        if self.refreshing.replace(true) {
            return; // a reading is already in progress
        }
        if visible {
            self.spinner.set_visible(true);
            self.spinner.start();
            self.refresh_btn.set_sensitive(false);
        }
        let (tx, rx) = async_channel::bounded::<Snapshot>(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(Snapshot::measure());
        });
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let snap = rx.recv().await.ok();
            if let Some(o) = weak.upgrade() {
                if let Some(snap) = snap {
                    o.apply_snapshot(&snap);
                }
                o.refreshing.set(false);
                o.spinner.stop();
                o.spinner.set_visible(false);
                o.refresh_btn.set_sensitive(true);
            }
        });
    }

    fn apply_snapshot(&self, snap: &Snapshot) {
        let labels = self.mem_labels.borrow();
        let set = |key: &str, text: String| {
            if let Some(l) = labels.get(key) {
                l.set_text(&text);
            }
        };
        for (name, kb, shimmed) in &snap.trimmable {
            set(
                name,
                if *shimmed {
                    "inerte".to_string()
                } else {
                    human(*kb)
                },
            );
        }
        for (proc, kb) in &snap.resident {
            set(proc, human(*kb));
        }
        for (unit, kb, state) in &snap.services {
            let suffix = if state == "enabled" {
                String::new()
            } else {
                format!("  ({state})")
            };
            set(&format!("svc:{unit}"), format!("{}{}", human(*kb), suffix));
        }
        for (name, kb) in &snap.essential {
            set(name, human(*kb));
        }
        let mb = format!("<b>{:.0} MB</b>", snap.recoverable_kb as f64 / 1024.0);
        self.total.set_markup(&tf(
            "{mb} still reclaimable on the active COSMIC components",
            &[("mb", &mb)],
        ));
    }
}

/// Complete snapshot of the measurements, computed off the main thread.
struct Snapshot {
    trimmable: Vec<(String, u64, bool)>,
    resident: Vec<(String, u64)>,
    services: Vec<(String, u64, String)>,
    essential: Vec<(String, u64)>,
    recoverable_kb: u64,
}

impl Snapshot {
    fn measure() -> Snapshot {
        let mut recoverable_kb = 0;
        let trimmable = TRIMMABLE
            .iter()
            .map(|(name, _, _)| {
                let kb = measure::pss_of(name);
                let shimmed = shim::is_shimmed(name);
                if !shimmed {
                    recoverable_kb += kb;
                }
                (name.to_string(), kb, shimmed)
            })
            .collect();
        let resident = RESIDENT_TOOLS
            .iter()
            .map(|(proc, _)| (proc.to_string(), measure::pss_of(&format!(".*{proc}.*"))))
            .collect();
        let services = SERVICES
            .iter()
            .map(|(unit, _, _)| {
                let s = measure::service_memory(unit);
                (unit.to_string(), s.kb, s.state)
            })
            .collect();
        let essential = ESSENTIAL
            .iter()
            .map(|name| (name.to_string(), measure::pss_of(name)))
            .collect();
        Snapshot {
            trimmable,
            resident,
            services,
            essential,
            recoverable_kb,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn periodic_tick_skips_when_the_window_is_not_active() {
        assert!(tick_measures(true));
        assert!(!tick_measures(false));
    }

    #[test]
    fn focus_return_remeasures_only_after_skipped_ticks() {
        assert!(remeasure_on_focus(true, true));
        assert!(!remeasure_on_focus(true, false)); // nothing stale
        assert!(!remeasure_on_focus(false, true)); // focus lost
        assert!(!remeasure_on_focus(false, false));
    }
}
