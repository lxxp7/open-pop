//! "Tablet mode" window: rotation and on-screen keyboard settings.
//!
//! No timer: state is read on open, after each action, on focus and via the "Refresh" button; the sensor
//! rotation follows the `iio-sensor-proxy` D-Bus signal (one subscription, no polling). `cosmic-randr`
//! runs on a **worker thread**; the daemon is detected in `/proc`, without `pgrep`.

use gtk::gio;
use gtk::glib;
use gtk::prelude::*;
use pop_tools_ui::dialogs;
use pop_tools_ui::widgets::{footer_button, ButtonKind, SettingsWindow};
use pop_tools_ui::{apply, scrub_child_env, Appearance};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::Path;
use std::process::Command;
use std::rc::Rc;
use tabletd::config::Config;
use tabletd::{osk, randr};

use crate::logic;
use pop_tools_ui::i18n::tf;

pub const APP_ID: &str = "com.github.cosmictabletmode.rs";

const SENSOR_BUS: &str = "net.hadess.SensorProxy";
const SENSOR_PATH: &str = "/net/hadess/SensorProxy";

thread_local! {
    static WINDOW: RefCell<Option<Rc<Ui>>> = const { RefCell::new(None) };
}

struct Ui {
    page: SettingsWindow,
    auto_rotate: gtk::Switch,
    manual: Vec<gtk::Button>,
    osk_entry: gtk::Entry,
    osk_launch: gtk::Button,
    osk_auto: gtk::Switch,
    osk_hint: gtk::Label,
    osk_show: gtk::DropDown,
    osk_layout: gtk::DropDown,
    osk_height: gtk::Scale,
    osk_opacity: gtk::Scale,
    /// Deferred writes of the sliders (a single one per slider, 350 ms after the
    /// last movement).
    pending: RefCell<HashMap<&'static str, glib::SourceId>>,
    sensor: gtk::Label,
    display: gtk::Label,
    daemon: gtk::Label,
    /// The controls are being updated from the file: do not rewrite it.
    syncing: Cell<bool>,
    refreshing: Cell<bool>,
    /// A manual rotation is in progress (buttons frozen).
    rotating: Cell<bool>,
    proxy: RefCell<Option<gio::DBusProxy>>,
}

pub fn run() -> glib::ExitCode {
    pop_tools_ui::prefer_software_renderer();
    tabletd::config::ensure();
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
        ui.page.present();
    });
    app.run_with_args::<&str>(&[])
}

fn titled_row(
    card: &gtk::Box,
    title: &str,
    subtitle: Option<&str>,
    control: &impl IsA<gtk::Widget>,
) {
    let r = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    r.add_css_class("setting-row");
    let txt = gtk::Box::new(gtk::Orientation::Vertical, 2);
    txt.set_hexpand(true);
    let head = gtk::Label::new(Some(title));
    head.set_xalign(0.0);
    head.set_wrap(true);
    head.add_css_class("heading");
    txt.append(&head);
    if let Some(sub) = subtitle {
        let s = gtk::Label::new(Some(sub));
        s.set_xalign(0.0);
        s.set_wrap(true);
        s.add_css_class("dim-label");
        txt.append(&s);
    }
    control.as_ref().set_valign(gtk::Align::Center);
    r.append(&txt);
    r.append(control);
    card.append(&r);
}

fn dropdown_of(choices: &[(&str, &str)]) -> gtk::DropDown {
    let labels: Vec<String> = choices.iter().map(|(_, l)| l.to_string()).collect();
    let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
    gtk::DropDown::from_strings(&refs)
}

fn dim(text: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.set_xalign(1.0);
    l.set_wrap(true);
    l.add_css_class("dim-label");
    l
}

fn state_row(card: &gtk::Box, label: &str) -> gtk::Label {
    let value = dim("…");
    value.set_selectable(true);
    pop_tools_ui::widgets::row(card, label, &value);
    value
}

impl Ui {
    fn new(app: &gtk::Application) -> Rc<Ui> {
        let page = SettingsWindow::new(None, "Tablet mode", (420, -1));
        page.window.set_application(Some(app));
        let cfg = Config::load();

        let refresh = gtk::Button::from_icon_name("view-refresh-symbolic");
        refresh.set_tooltip_text(Some("Refresh"));
        if let Some(header) = page.window.titlebar().and_downcast::<gtk::HeaderBar>() {
            header.pack_end(&refresh);
        }

        let card = page.section("Rotation");
        let auto_rotate = gtk::Switch::new();
        auto_rotate.set_active(cfg.auto_rotate);
        titled_row(
            &card,
            "Auto-rotation",
            Some("Follows the accelerometer"),
            &auto_rotate,
        );

        let card = page.section("Manual rotation");
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        buttons.set_homogeneous(true);
        buttons.add_css_class("setting-row");
        let manual: Vec<gtk::Button> = logic::MANUAL
            .iter()
            .map(|(label, _)| {
                let b = gtk::Button::with_label(label);
                buttons.append(&b);
                b
            })
            .collect();
        card.append(&buttons);

        let card = page.section("Direction fix");
        let swap = gtk::Button::with_label("Swap left/right");
        titled_row(&card, "Screen rotating the wrong way?", None, &swap);

        let card = page.section("On-screen keyboard");
        let osk_entry = gtk::Entry::new();
        osk_entry.set_text(&cfg.osk_command);
        osk_entry.set_placeholder_text(Some(&String::from(
            if osk::installed_pop_osk().is_some() {
                "default: pop-osk"
            } else {
                "e.g. onboard"
            },
        )));
        osk_entry.set_hexpand(true);
        osk_entry.set_width_chars(16);
        let osk_launch = gtk::Button::with_label("Launch");
        let entry_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        entry_row.append(&osk_entry);
        entry_row.append(&osk_launch);
        titled_row(&card, "Command", None, &entry_row);
        let osk_auto = gtk::Switch::new();
        osk_auto.set_active(cfg.osk_auto);
        titled_row(
            &card,
            "Launch automatically in tablet mode",
            None,
            &osk_auto,
        );
        let osk_hint = gtk::Label::new(Some(
            "No on-screen keyboard: install pop-osk (pop-manager) or enter a command.",
        ));
        osk_hint.set_xalign(0.0);
        osk_hint.set_wrap(true);
        osk_hint.add_css_class("dim-label");
        osk_hint.set_margin_start(4);
        page.content.append(&osk_hint);

        // pop-osk settings (optional `osk_*` keys of the same file).
        let osk_show = dropdown_of(&logic::SHOW_CHOICES);
        titled_row(
            &card,
            "Show on a text field",
            Some("For apps that support text-input (COSMIC apps, terminals…)"),
            &osk_show,
        );
        let osk_layout = dropdown_of(&logic::LAYOUT_CHOICES);
        titled_row(&card, "Layout", None, &osk_layout);
        let (lo, hi) = tabletd::config::OSK_HEIGHT_RANGE;
        let osk_height =
            gtk::Scale::with_range(gtk::Orientation::Horizontal, lo as f64, hi as f64, 1.0);
        osk_height.set_width_request(220);
        osk_height.set_value_pos(gtk::PositionType::Right);
        titled_row(&card, "Keyboard height", None, &osk_height);
        let (lo, hi) = tabletd::config::OSK_OPACITY_RANGE;
        let osk_opacity =
            gtk::Scale::with_range(gtk::Orientation::Horizontal, lo as f64, hi as f64, 1.0);
        osk_opacity.set_width_request(220);
        osk_opacity.set_value_pos(gtk::PositionType::Right);
        titled_row(&card, "Keyboard opacity", None, &osk_opacity);
        let im_hint = gtk::Label::new(Some("GTK/Qt apps: to have them open the keyboard by themselves, run “im-config -n none” then log in again (GTK_IM_MODULE=ibus prevents it). The manual button works everywhere."));
        im_hint.set_xalign(0.0);
        im_hint.set_wrap(true);
        im_hint.add_css_class("dim-label");
        im_hint.add_css_class("caption");
        im_hint.set_margin_start(4);
        page.content.append(&im_hint);

        let card = page.section("Status");
        let sensor = state_row(&card, "Sensor:");
        let display = state_row(&card, "Display:");
        let daemon = state_row(&card, "Daemon:");

        let close = footer_button("Close", ButtonKind::Suggested);
        page.footer(&[&close]);

        let ui = Rc::new(Ui {
            page,
            auto_rotate,
            manual,
            osk_entry,
            osk_launch,
            osk_auto,
            osk_hint,
            osk_show,
            osk_layout,
            osk_height,
            osk_opacity,
            pending: RefCell::new(HashMap::new()),
            sensor,
            display,
            daemon,
            syncing: Cell::new(false),
            refreshing: Cell::new(false),
            rotating: Cell::new(false),
            proxy: RefCell::new(None),
        });
        ui.sync_controls(&cfg);
        ui.connect(&refresh, &swap, &close);
        ui.refresh();
        ui.watch_sensor();
        ui
    }

    fn connect(self: &Rc<Self>, refresh: &gtk::Button, swap: &gtk::Button, close: &gtk::Button) {
        let weak = Rc::downgrade(self);
        let on = |f: fn(&Rc<Ui>)| {
            let weak = weak.clone();
            move |_: &gtk::Button| {
                if let Some(ui) = weak.upgrade() {
                    f(&ui);
                }
            }
        };
        refresh.connect_clicked(on(Ui::refresh));
        swap.connect_clicked(on(Ui::swap));
        self.osk_launch.connect_clicked(on(Ui::launch_osk));
        let win = self.page.window.downgrade();
        close.connect_clicked(move |_| {
            if let Some(win) = win.upgrade() {
                win.destroy();
            }
        });

        for (button, (_, transform)) in self.manual.iter().zip(logic::MANUAL) {
            let weak = weak.clone();
            button.connect_clicked(move |_| {
                if let Some(ui) = weak.upgrade() {
                    ui.rotate(transform);
                }
            });
        }

        let w = weak.clone();
        self.auto_rotate.connect_state_set(move |_, state| {
            if let Some(ui) = w.upgrade() {
                if !ui.syncing.get() {
                    ui.update_config(|c| c.auto_rotate = state);
                }
            }
            glib::Propagation::Proceed
        });
        let w = weak.clone();
        self.osk_auto.connect_state_set(move |_, state| {
            if let Some(ui) = w.upgrade() {
                if !ui.syncing.get() {
                    ui.update_config(|c| c.osk_auto = state);
                }
            }
            glib::Propagation::Proceed
        });
        let w = weak.clone();
        self.osk_show.connect_selected_notify(move |dd| {
            let Some(ui) = w.upgrade() else { return };
            if let Some((key, _)) = logic::SHOW_CHOICES.get(dd.selected() as usize) {
                if !ui.syncing.get() {
                    ui.update_config(|c| c.osk_show = key.to_string());
                }
            }
        });
        let w = weak.clone();
        self.osk_layout.connect_selected_notify(move |dd| {
            let Some(ui) = w.upgrade() else { return };
            if let Some((key, _)) = logic::LAYOUT_CHOICES.get(dd.selected() as usize) {
                if !ui.syncing.get() {
                    ui.update_config(|c| c.osk_layout = key.to_string());
                }
            }
        });
        let w = weak.clone();
        self.osk_height.connect_value_changed(move |s| {
            let Some(ui) = w.upgrade() else { return };
            if !ui.syncing.get() {
                let v = s.value() as u32;
                ui.debounced("osk_height", move |c| c.osk_height = v);
            }
        });
        let w = weak.clone();
        self.osk_opacity.connect_value_changed(move |s| {
            let Some(ui) = w.upgrade() else { return };
            if !ui.syncing.get() {
                let v = s.value() as u32;
                ui.debounced("osk_opacity", move |c| c.osk_opacity = v);
            }
        });
        // The keyboard command is saved on "Enter" and when leaving the field.
        let w = weak.clone();
        self.osk_entry.connect_activate(move |_| {
            if let Some(ui) = w.upgrade() {
                ui.save_osk_command();
            }
        });
        let focus = gtk::EventControllerFocus::new();
        let w = weak.clone();
        focus.connect_leave(move |_| {
            if let Some(ui) = w.upgrade() {
                ui.save_osk_command();
            }
        });
        self.osk_entry.add_controller(focus);

        // A change made elsewhere (the daemon, the bar button, an editor)
        // shows up when returning to the window: no timer.
        let w = weak;
        self.page.window.connect_is_active_notify(move |win| {
            if win.is_active() {
                if let Some(ui) = w.upgrade() {
                    ui.sync_controls(&Config::load());
                    ui.refresh();
                }
            }
        });
    }

    /// The controls reflect `cfg` (without rewriting the file). The command
    /// field is not touched while the user is typing in it.
    fn sync_controls(&self, cfg: &Config) {
        self.syncing.set(true);
        self.auto_rotate.set_active(cfg.auto_rotate);
        self.osk_auto.set_active(cfg.osk_auto);
        if !self.osk_entry.has_focus() && self.osk_entry.text() != cfg.osk_command {
            self.osk_entry.set_text(&cfg.osk_command);
        }
        self.osk_show.set_selected(
            logic::choice_index(&logic::SHOW_CHOICES, &cfg.osk_show)
                .unwrap_or(gtk::INVALID_LIST_POSITION),
        );
        self.osk_layout.set_selected(
            logic::choice_index(&logic::LAYOUT_CHOICES, &cfg.osk_layout)
                .unwrap_or(gtk::INVALID_LIST_POSITION),
        );
        self.osk_height.set_value(cfg.osk_height as f64);
        self.osk_opacity.set_value(cfg.osk_opacity as f64);
        self.syncing.set(false);
        let configured = logic::osk_configured(cfg, tabletd::osk::installed_pop_osk().as_deref());
        self.osk_launch.set_sensitive(configured);
        self.osk_auto.set_sensitive(configured);
        self.osk_hint.set_visible(!configured);
    }

    /// Rereads the file, applies `change`, rewrites atomically (the config is reread before each change
    /// so another writer's edits are not overwritten).
    fn update_config(self: &Rc<Self>, change: impl FnOnce(&mut Config)) {
        let mut cfg = Config::load();
        change(&mut cfg);
        if let Err(e) = cfg.save() {
            self.error(&tf(
                "Could not write the configuration: {error}",
                &[("error", &e.to_string())],
            ));
        }
        self.sync_controls(&cfg);
    }

    /// Like [`Ui::update_config`], 350 ms after the last call for `key`
    /// (a slider being dragged only writes the file once).
    fn debounced(self: &Rc<Self>, key: &'static str, change: impl FnOnce(&mut Config) + 'static) {
        if let Some(old) = self.pending.borrow_mut().remove(key) {
            old.remove();
        }
        let weak = Rc::downgrade(self);
        let mut change = Some(change);
        let id = glib::timeout_add_local_once(std::time::Duration::from_millis(350), move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.pending.borrow_mut().remove(key);
            if let Some(change) = change.take() {
                ui.update_config(change);
            }
        });
        self.pending.borrow_mut().insert(key, id);
    }

    fn save_osk_command(self: &Rc<Self>) {
        let text = self.osk_entry.text().to_string();
        if text != Config::load().osk_command {
            self.update_config(|c| c.osk_command = text);
        }
    }

    fn error(&self, msg: &str) {
        dialogs::error(&self.page.window, msg);
    }

    fn swap(self: &Rc<Self>) {
        self.update_config(logic::swap_left_right);
        self.refresh();
    }

    fn rotate(self: &Rc<Self>, transform: &'static str) {
        if self.rotating.get() {
            return;
        }
        self.rotating.set(true);
        for b in &self.manual {
            b.set_sensitive(false);
        }
        let (tx, rx) = async_channel::bounded::<Result<String, String>>(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(randr::apply_transform(transform, &Config::load()));
        });
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = rx.recv().await.ok();
            let Some(ui) = weak.upgrade() else { return };
            ui.rotating.set(false);
            for b in &ui.manual {
                b.set_sensitive(true);
            }
            if let Some(Err(msg)) = result {
                ui.error(&msg);
            }
            ui.refresh();
        });
    }

    fn launch_osk(self: &Rc<Self>) {
        let cfg = Config::load();
        let Some(command) = osk::effective_command(&cfg.osk_command) else {
            return;
        };
        match osk::spawn_with(&command, |c: &mut Command| {
            scrub_child_env(c);
        }) {
            // The keyboard is reaped when it closes (no zombie), without polling.
            Ok(mut child) => {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
            }
            Err(e) => self.error(&tf(
                "Could not launch: {error}",
                &[("error", &e.to_string())],
            )),
        }
    }

    fn refresh(self: &Rc<Self>) {
        if self.refreshing.get() {
            return;
        }
        self.refreshing.set(true);
        let (tx, rx) = async_channel::bounded::<(Option<(String, String)>, bool)>(1);
        std::thread::spawn(move || {
            let cfg = Config::load();
            let state = randr::state();
            let head = state
                .pick(&cfg)
                .map(|h| (h.name.clone(), h.transform.clone()));
            let _ = tx.send_blocking((head, logic::daemon_running(Path::new("/proc"))));
        });
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = rx.recv().await.ok();
            let Some(ui) = weak.upgrade() else { return };
            ui.refreshing.set(false);
            if let Some((head, daemon)) = result {
                let (name, transform) = match &head {
                    Some((n, tr)) => (Some(n.as_str()), Some(tr.as_str())),
                    None => (None, None),
                };
                ui.display.set_text(&logic::display_text(name, transform));
                ui.daemon
                    .set_text(&String::from(if daemon { "running" } else { "stopped" }));
            }
        });
    }

    /// Sensor orientation: read once, then followed through the D-Bus signal of
    /// `iio-sensor-proxy` (without starting it or claiming the accelerometer).
    fn watch_sensor(self: &Rc<Self>) {
        self.show_sensor(None);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let proxy = gio::DBusProxy::for_bus_future(
                gio::BusType::System,
                gio::DBusProxyFlags::DO_NOT_AUTO_START,
                None,
                SENSOR_BUS,
                SENSOR_PATH,
                SENSOR_BUS,
            )
            .await;
            let Some(ui) = weak.upgrade() else { return };
            match proxy {
                Ok(proxy) => {
                    let w = weak.clone();
                    // `connect_local`: the closure need not be `Send` (it runs
                    // on the main loop).
                    proxy.connect_local("g-properties-changed", false, move |args| {
                        let proxy = args.first()?.get::<gio::DBusProxy>().ok()?;
                        if let Some(ui) = w.upgrade() {
                            ui.show_sensor(Some(orientation(&proxy)));
                        }
                        None
                    });
                    ui.show_sensor(Some(orientation(&proxy)));
                    *ui.proxy.borrow_mut() = Some(proxy);
                }
                Err(_) => ui.show_sensor(None),
            }
        });
    }

    /// `None` : capteur indisponible.
    fn show_sensor(&self, orientation: Option<String>) {
        self.sensor
            .set_text(&orientation.unwrap_or_else(|| "unavailable".to_string()));
    }
}

/// Cached `AccelerometerOrientation`, or `?`.
fn orientation(proxy: &gio::DBusProxy) -> String {
    proxy
        .cached_property("AccelerometerOrientation")
        .and_then(|v| v.str().map(str::to_string))
        .unwrap_or_else(|| "?".to_string())
}
