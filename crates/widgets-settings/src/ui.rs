//! The window: sidebar (one widget per page, Appearance, General), pages built on demand, deferred saving, menu and daemon state.

use gtk::glib;
use gtk::prelude::*;
use pop_tools_ui::dialogs::{self, Confirmation};
use pop_tools_ui::widgets::{chip, ButtonKind, ChipKind};
use pop_tools_ui::{apply, Appearance};
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use crate::pages;
use crate::spec;
use crate::store::{Origin, Store};
use crate::system::{self, Daemon, Paths};
use pop_tools_ui::i18n::tf;

pub const APP_ID: &str = "com.github.cosmicwidgets.rs.Settings";

const SAVE_DELAY: Duration = Duration::from_millis(150);

static REAL: system::Real = system::Real;

pub const APPEARANCE: &str = "appearance";
pub const GENERAL: &str = "general";

thread_local! {
    static CTX: RefCell<Option<Rc<Ctx>>> = const { RefCell::new(None) };
}

struct Page {
    name: String,
    holder: glib::WeakRef<gtk::Box>,
    built: Cell<bool>,
}

/// Shared window state. Holds only **weak** references to the widgets: control callbacks hold a `Weak<Ctx>`, no cycle.
pub struct Ctx {
    store: RefCell<Store>,
    pending: RefCell<Option<glib::SourceId>>,
    window: glib::WeakRef<gtk::Window>,
    status: glib::WeakRef<gtk::Label>,
    banner: glib::WeakRef<gtk::Box>,
    chip: glib::WeakRef<gtk::Label>,
    stack: glib::WeakRef<gtk::Stack>,
    pages: RefCell<Vec<Page>>,
    nav: RefCell<Vec<(String, glib::WeakRef<gtk::Label>)>>,
    /// The last save failed and the user was told.
    save_failed: Cell<bool>,
}

fn clear(holder: &gtk::Box) {
    while let Some(child) = holder.first_child() {
        holder.remove(&child);
    }
}

pub fn background<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(T) + 'static,
) {
    let (tx, rx) = async_channel::bounded::<T>(1);
    std::thread::spawn(move || {
        let _ = tx.send_blocking(work());
    });
    glib::spawn_future_local(async move {
        if let Ok(value) = rx.recv().await {
            done(value);
        }
    });
}

pub fn with_daemon<T>(f: impl FnOnce(&Daemon) -> T) -> T {
    f(&Daemon {
        sys: &REAL,
        paths: Paths::from_env(),
    })
}

pub fn set_chip(label: &gtk::Label, text: &str, kind: ChipKind) {
    label.set_text(text);
    label.remove_css_class("accent");
    label.remove_css_class("danger");
    match kind {
        ChipKind::Neutral => {}
        ChipKind::Accent => label.add_css_class("accent"),
        ChipKind::Danger => label.add_css_class("danger"),
    }
}

impl Ctx {
    pub fn set(self: &Rc<Self>, path: &[&str], value: Value) {
        if let ["widgets", name, "enabled"] = path {
            self.mark_enabled(name, value.as_bool().unwrap_or(false));
        }
        self.store.borrow_mut().set(path, value);
        self.schedule_save();
    }

    pub fn store(&self) -> std::cell::Ref<'_, Store> {
        self.store.borrow()
    }

    pub fn window(&self) -> Option<gtk::Window> {
        self.window.upgrade()
    }

    fn mark_enabled(&self, widget: &str, enabled: bool) {
        for (name, label) in self.nav.borrow().iter() {
            if name == widget {
                if let Some(label) = label.upgrade() {
                    if enabled {
                        label.remove_css_class("dim-label");
                    } else {
                        label.add_css_class("dim-label");
                    }
                }
            }
        }
    }

    fn schedule_save(self: &Rc<Self>) {
        if let Some(id) = self.pending.borrow_mut().take() {
            id.remove();
        }
        self.set_status("Modified…");
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(SAVE_DELAY, move || {
            if let Some(ctx) = weak.upgrade() {
                // The source is already finished: do not remove it again.
                ctx.pending.borrow_mut().take();
                ctx.save_now();
            }
        });
        *self.pending.borrow_mut() = Some(id);
    }

    fn set_status(&self, text: &str) {
        if let Some(label) = self.status.upgrade() {
            label.set_text(text);
        }
    }

    /// Writes pending changes now. `false`: the write failed.
    pub fn save_now(self: &Rc<Self>) -> bool {
        if let Some(id) = self.pending.borrow_mut().take() {
            id.remove();
        }
        let result = self.store.borrow_mut().flush();
        match result {
            Ok(()) => {
                self.save_failed.set(false);
                self.set_status("Saved ✓ — the daemon reloads right away.");
                if let Some(banner) = self.banner.upgrade() {
                    banner.set_visible(false);
                }
                true
            }
            Err(e) => {
                self.set_status("Could not save.");
                if !self.save_failed.replace(true) {
                    if let Some(win) = self.window() {
                        dialogs::error(
                            &win,
                            &tf(
                                "Could not write the configuration: {error}",
                                &[("error", &e)],
                            ),
                        );
                    }
                }
                false
            }
        }
    }

    fn ensure_built(self: &Rc<Self>, name: &str) {
        let holder = {
            let pages = self.pages.borrow();
            match pages.iter().find(|p| p.name == name) {
                Some(p) if !p.built.get() => {
                    p.built.set(true);
                    p.holder.upgrade()
                }
                _ => None,
            }
        };
        if let Some(holder) = holder {
            holder.append(&pages::build(self, name));
        }
    }

    /// Rebuilds an already built page (preset applied...). Deferred: we are often in a button callback of this page.
    pub fn rebuild(self: &Rc<Self>, name: &'static str) {
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            let Some(ctx) = weak.upgrade() else { return };
            let holder = ctx
                .pages
                .borrow()
                .iter()
                .find(|p| p.name == name)
                .and_then(|p| {
                    p.built.set(false);
                    p.holder.upgrade()
                });
            if let Some(holder) = holder {
                clear(&holder);
            }
            let visible = ctx
                .stack
                .upgrade()
                .and_then(|s| s.visible_child_name())
                .map(|n| n.to_string());
            if visible.as_deref() == Some(name) {
                ctx.ensure_built(name);
            }
        });
    }

    fn rebuild_all(self: &Rc<Self>) {
        let names: Vec<String> = self.pages.borrow().iter().map(|p| p.name.clone()).collect();
        for page in self.pages.borrow().iter() {
            page.built.set(false);
            if let Some(holder) = page.holder.upgrade() {
                clear(&holder);
            }
        }
        if let Some(visible) = self.stack.upgrade().and_then(|s| s.visible_child_name()) {
            if names.iter().any(|n| *n == visible.as_str()) {
                self.ensure_built(visible.as_str());
            }
        }
        self.refresh_nav();
    }

    fn refresh_nav(&self) {
        let enabled: Vec<(String, bool)> = {
            let store = self.store.borrow();
            spec::WIDGETS
                .iter()
                .map(|(name, _)| (name.to_string(), store.bool(&["widgets", name, "enabled"])))
                .collect()
        };
        for (name, on) in enabled {
            self.mark_enabled(&name, on);
        }
    }

    fn refresh_daemon(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        background(
            || with_daemon(|d| d.running()),
            move |running| {
                let Some(ctx) = weak.upgrade() else { return };
                if let Some(chip) = ctx.chip.upgrade() {
                    if running {
                        set_chip(&chip, "Daemon running", ChipKind::Accent);
                    } else {
                        set_chip(&chip, "Daemon stopped", ChipKind::Danger);
                    }
                }
            },
        );
    }

    pub fn restart_daemon(self: &Rc<Self>) {
        self.set_status("Restarting the widgets…");
        let weak = Rc::downgrade(self);
        background(
            || with_daemon(|d| d.restart()),
            move |result| {
                let Some(ctx) = weak.upgrade() else { return };
                ctx.refresh_daemon();
                let Some(win) = ctx.window() else { return };
                match result {
                    Ok(_) => ctx.set_status("Widgets restarted ✓"),
                    Err(e) => {
                        ctx.set_status("Could not restart.");
                        dialogs::error(
                            &win,
                            &tf("Could not restart the widgets: {error}", &[("error", &e)]),
                        );
                    }
                }
            },
        );
    }

    fn reset(self: &Rc<Self>) {
        let Some(win) = self.window() else { return };
        let weak = Rc::downgrade(self);
        dialogs::confirm(
            &win,
            &Confirmation {
                heading: "Restore the original settings?",
                body: "Positions, colors, fonts and the sticky note text will be reset.",
                cancel: "Cancel",
                yes: "Reset",
                kind: ButtonKind::Destructive,
            },
            move || {
                let Some(ctx) = weak.upgrade() else { return };
                if let Some(id) = ctx.pending.borrow_mut().take() {
                    id.remove();
                }
                let result = ctx.store.borrow_mut().reset();
                match result {
                    Ok(()) => {
                        ctx.rebuild_all();
                        ctx.set_status("Settings reset ✓");
                    }
                    Err(e) => {
                        if let Some(win) = ctx.window() {
                            dialogs::error(
                                &win,
                                &tf(
                                    "Could not write the configuration: {error}",
                                    &[("error", &e)],
                                ),
                            );
                        }
                    }
                }
            },
        );
    }

    pub fn uninstall(self: &Rc<Self>) {
        let Some(win) = self.window() else { return };
        let dir = common::xdg::tilde(&common::layout::apps_dir("widgets"));
        let weak_win = win.downgrade();
        let confirm_win = win.clone();
        dialogs::confirm(
            &confirm_win,
            &Confirmation {
                heading: "Completely remove the desktop widgets?",
                body: &tf(
                    "Will be removed:\n  • {dir}\n  • the systemd service\n  • the menu launchers\n  • the launch at startup\n\nYour settings (~/.config/cosmic-widgets) are kept. No system package was installed, so there is nothing to undo on that side.",
                    &[("dir", &dir)],
                ),
                cancel: "Cancel",
                yes: "Remove everything",
                kind: ButtonKind::Destructive,
            },
            move || {
                let weak_win = weak_win.clone();
                dialogs::run_work(
                    weak_win.upgrade().as_ref(),
                    "uninstall-widgets",
                    "Removing the widgets",
                    None,
                    |log| with_daemon(|d| d.uninstall(log)),
                    move |ok| {
                        if ok {
                            if let Some(win) = weak_win.upgrade() {
                                win.close();
                            }
                        }
                    },
                );
            },
        );
    }
}

struct MenuItem {
    label: &'static str,
    action: fn(&Rc<Ctx>),
    destructive: bool,
}

const NAV_CSS: &str = "
list.wset-nav { background: transparent; }
list.wset-nav > row { border-radius: 10px; margin: 2px 8px; padding: 8px 10px; }
list.wset-nav > row:hover { background-color: alpha(currentColor, 0.07); }
list.wset-nav > row:selected { background-color: alpha(currentColor, 0.16); color: inherit; }
";

fn nav_label(title: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(title));
    label.set_xalign(0.0);
    label
}

pub fn run() -> glib::ExitCode {
    pop_tools_ui::prefer_software_renderer();
    let app = gtk::Application::builder().application_id(APP_ID).build();
    app.connect_startup(|_| {
        if let Some(display) = gtk::gdk::Display::default() {
            apply(&Appearance::shared(), &display);
            let provider = gtk::CssProvider::new();
            provider.load_from_string(NAV_CSS);
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }
    });
    app.connect_activate(|app| {
        if let Some(w) = app.windows().first() {
            w.present();
            return;
        }
        let ctx = Ctx::build(app);
        CTX.with(|c| *c.borrow_mut() = Some(ctx.clone()));
        if let Some(win) = ctx.window() {
            win.present();
        }
    });
    app.run_with_args::<&str>(&[])
}

impl Ctx {
    fn build(app: &gtk::Application) -> Rc<Ctx> {
        let store = Store::open();
        let origin = store.origin();

        let window = gtk::Window::builder()
            .title("Desktop widgets".to_string())
            .default_width(780)
            .default_height(600)
            .build();
        window.set_application(Some(app));
        pop_tools_ui::widgets::style_window(&window);
        dialogs::close_on_escape(&window);

        let daemon_chip = chip("Daemon…", ChipKind::Neutral);
        let menu = gtk::MenuButton::new();
        menu.set_icon_name("open-menu-symbolic");
        if let Some(header) = window.titlebar().and_downcast::<gtk::HeaderBar>() {
            header.pack_start(&daemon_chip);
            header.pack_end(&menu);
        }

        let nav = gtk::ListBox::new();
        nav.add_css_class("wset-nav");
        nav.set_selection_mode(gtk::SelectionMode::Single);
        let mut names: Vec<(String, String)> = spec::WIDGETS
            .iter()
            .map(|(n, title)| (n.to_string(), title.to_string()))
            .collect();
        names.push((APPEARANCE.to_string(), "Appearance".to_string()));
        names.push((GENERAL.to_string(), "General".to_string()));
        let mut nav_labels = Vec::new();
        for (name, title) in &names {
            let label = nav_label(title);
            nav.append(&label);
            nav_labels.push((name.clone(), label.downgrade()));
        }
        let side = gtk::ScrolledWindow::new();
        side.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        side.set_min_content_width(190);
        side.set_child(Some(&nav));

        let stack = gtk::Stack::new();
        stack.set_vexpand(true);
        stack.set_hexpand(true);
        let mut pages = Vec::new();
        for (name, _) in &names {
            let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
            stack.add_named(&holder, Some(name));
            pages.push(Page {
                name: name.clone(),
                holder: holder.downgrade(),
                built: Cell::new(false),
            });
        }

        let banner = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        banner.add_css_class("setting-card");
        banner.set_margin_start(20);
        banner.set_margin_end(20);
        banner.set_margin_top(12);
        let banner_text = gtk::Label::new(None);
        banner_text.set_wrap(true);
        banner_text.set_xalign(0.0);
        banner_text.set_margin_start(14);
        banner_text.set_margin_end(14);
        banner_text.set_margin_top(10);
        banner_text.set_margin_bottom(10);
        banner.append(&banner_text);
        let banner_message = match origin {
            Origin::Loaded => None,
            Origin::Missing => Some("No configuration yet: the defaults apply. The file will be created with your first change.".to_string()),
            Origin::Unreadable => Some("The configuration file is unreadable: the defaults are shown. On your first change it will be set aside as config.json.bak and replaced.".to_string()),
        };
        if let Some(text) = &banner_message {
            banner_text.set_text(text);
        }
        banner.set_visible(banner_message.is_some());

        let status = gtk::Label::new(Some("Settings apply to the desktop right away: the daemon reloads the file on every change."));
        status.set_xalign(0.0);
        status.set_wrap(true);
        status.add_css_class("dim-label");
        status.add_css_class("caption");
        status.set_margin_start(20);
        status.set_margin_end(20);
        status.set_margin_top(6);
        status.set_margin_bottom(10);

        let right = gtk::Box::new(gtk::Orientation::Vertical, 0);
        right.append(&banner);
        right.append(&stack);
        right.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        right.append(&status);

        let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        body.append(&side);
        body.append(&gtk::Separator::new(gtk::Orientation::Vertical));
        body.append(&right);
        window.set_child(Some(&body));

        let ctx = Rc::new(Ctx {
            store: RefCell::new(store),
            pending: RefCell::new(None),
            window: window.downgrade(),
            status: status.downgrade(),
            banner: banner.downgrade(),
            chip: daemon_chip.downgrade(),
            stack: stack.downgrade(),
            pages: RefCell::new(pages),
            nav: RefCell::new(nav_labels),
            save_failed: Cell::new(false),
        });
        ctx.refresh_nav();
        ctx.build_menu(&menu);
        ctx.connect(&window, &nav, &stack);

        if let Some(first) = nav.row_at_index(0) {
            nav.select_row(Some(&first));
        }
        stack.set_visible_child_name(&names[0].0);
        ctx.ensure_built(&names[0].0);
        ctx.refresh_daemon();
        ctx
    }

    fn build_menu(self: &Rc<Self>, menu: &gtk::MenuButton) {
        let pop = gtk::Popover::new();
        let col = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let items: [MenuItem; 3] = [
            MenuItem {
                label: "Restart the widgets",
                action: Ctx::restart_daemon,
                destructive: false,
            },
            MenuItem {
                label: "Reset all settings",
                action: Ctx::reset,
                destructive: false,
            },
            MenuItem {
                label: "Uninstall everything…",
                action: Ctx::uninstall,
                destructive: true,
            },
        ];
        for MenuItem {
            label,
            action,
            destructive,
        } in items
        {
            let btn = gtk::Button::with_label(label);
            btn.add_css_class("flat");
            if destructive {
                btn.add_css_class("destructive-action");
            }
            let weak = Rc::downgrade(self);
            let pop_weak = pop.downgrade();
            btn.connect_clicked(move |_| {
                if let Some(pop) = pop_weak.upgrade() {
                    pop.popdown();
                }
                if let Some(ctx) = weak.upgrade() {
                    action(&ctx);
                }
            });
            col.append(&btn);
        }
        pop.set_child(Some(&col));
        menu.set_popover(Some(&pop));
    }

    fn connect(self: &Rc<Self>, window: &gtk::Window, nav: &gtk::ListBox, stack: &gtk::Stack) {
        let weak = Rc::downgrade(self);
        let stack_weak = stack.downgrade();
        nav.connect_row_selected(move |_, row| {
            let (Some(row), Some(ctx), Some(stack)) = (row, weak.upgrade(), stack_weak.upgrade())
            else {
                return;
            };
            let name = ctx
                .pages
                .borrow()
                .get(row.index() as usize)
                .map(|p| p.name.clone());
            if let Some(name) = name {
                stack.set_visible_child_name(&name);
                ctx.ensure_built(&name);
            }
        });

        let weak = Rc::downgrade(self);
        window.connect_is_active_notify(move |w| {
            if w.is_active() {
                if let Some(ctx) = weak.upgrade() {
                    ctx.refresh_daemon();
                }
            }
        });

        // Closing: pending changes are written; if the write fails we stay (the error is shown), the next close goes through.
        let weak = Rc::downgrade(self);
        let retry = Cell::new(false);
        window.connect_close_request(move |_| {
            let Some(ctx) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if !ctx.store.borrow().is_dirty() || ctx.save_now() || retry.replace(true) {
                CTX.with(|c| c.borrow_mut().take());
                glib::Propagation::Proceed
            } else {
                glib::Propagation::Stop
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_names_do_not_collide_with_widget_names() {
        assert!(!spec::WIDGETS
            .iter()
            .any(|(n, _)| *n == APPEARANCE || *n == GENERAL));
    }
}
