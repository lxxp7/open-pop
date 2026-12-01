use gtk::glib;
use gtk::prelude::*;
use pop_manager::actions::{outdated_count, row_actions, RowAction};
use pop_manager::job::{self, Job, Snapshot};
use pop_manager::manifest::{Gen, Tool};
use pop_manager::paths::Paths;
use pop_manager::state::ToolStatus;
use pop_manager::system::System;
use pop_tools_ui::dialogs::{self, Confirmation};
use pop_tools_ui::widgets::{
    card, chip, footer, footer_button, group, margins, row, style_window, ButtonKind,
};
use pop_tools_ui::{apply, scrub_child_env, software_renderer_forced, Appearance};
use std::cell::{Cell, RefCell};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::rc::Rc;

use crate::text;
use pop_tools_ui::i18n::tf;

pub const APP_ID: &str = "com.github.popmanager.rs";

const SELF_KEY: &str = "pop-manager";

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
    pane: Pane,
    update_all: gtk::Button,
    migrate: gtk::Button,
    relocate: gtk::Button,
    snapshot: RefCell<Snapshot>,
    loading: Cell<bool>,
    again: Cell<Option<bool>>,
}

struct Pane {
    root: gtk::Box,
    icon: gtk::Image,
    title: gtk::Label,
    detail: gtk::Label,
    retry: gtk::Button,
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

fn system() -> Result<System, String> {
    let system = System::from_env()?;
    Ok(if software_renderer_forced() {
        system.without_env(&["GSK_RENDERER"])
    } else {
        system
    })
}

fn scan(refresh: bool) -> Snapshot {
    match system() {
        Ok(system) => job::scan(&system.ctx(), refresh),
        Err(e) => Snapshot {
            error: Some(e),
            ..Snapshot::default()
        },
    }
}

fn run_job(job: &Job, log: &mut dyn FnMut(&str)) -> bool {
    match system() {
        Ok(system) => job::run_with(&system.ctx(), job, log),
        Err(e) => {
            log(&format!("!! {e}\n"));
            false
        }
    }
}

fn icon_button(icon: &str, tooltip: &str) -> gtk::Button {
    let b = gtk::Button::from_icon_name(icon);
    b.set_tooltip_text(Some(tooltip));
    b
}

impl Pane {
    fn new() -> Pane {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 10);
        root.set_vexpand(true);
        root.set_valign(gtk::Align::Center);
        root.set_visible(false);
        let icon = gtk::Image::new();
        icon.set_pixel_size(48);
        icon.set_opacity(0.6);
        let title = gtk::Label::new(None);
        title.add_css_class("dialog-title");
        let detail = gtk::Label::new(None);
        detail.add_css_class("dim-label");
        detail.set_wrap(true);
        detail.set_max_width_chars(60);
        detail.set_justify(gtk::Justification::Center);
        detail.set_selectable(true);
        let retry = footer_button("Retry", ButtonKind::Normal);
        retry.set_halign(gtk::Align::Center);
        for w in [
            icon.upcast_ref::<gtk::Widget>(),
            title.upcast_ref(),
            detail.upcast_ref(),
            retry.upcast_ref(),
        ] {
            root.append(w);
        }
        Pane {
            root,
            icon,
            title,
            detail,
            retry,
        }
    }

    fn show(&self, icon: &str, title: &str, detail: &str, retry: bool) {
        self.icon.set_icon_name(Some(icon));
        self.title.set_text(title);
        self.detail.set_text(detail);
        self.detail.set_visible(!detail.is_empty());
        self.retry.set_visible(retry);
        self.root.set_visible(true);
    }
}

impl Ui {
    fn new(app: &gtk::Application) -> Rc<Ui> {
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title("Pop Manager".to_string())
            .build();
        window.set_default_size(700, 660);
        style_window(&window);

        let refresh = icon_button("view-refresh-symbolic", "Refresh");
        if let Some(header) = window.titlebar().and_downcast::<gtk::HeaderBar>() {
            header.pack_end(&refresh);
        }

        let outer = gtk::Box::new(gtk::Orientation::Vertical, 12);
        margins(&outer, 20);

        let head = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let titles = gtk::Box::new(gtk::Orientation::Vertical, 2);
        titles.set_hexpand(true);
        let summary = gtk::Label::new(Some("Checking…"));
        summary.set_xalign(0.0);
        summary.add_css_class("dialog-title");
        let hint = gtk::Label::new(None);
        hint.set_xalign(0.0);
        hint.add_css_class("dim-label");
        hint.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        hint.set_visible(false);
        titles.append(&summary);
        titles.append(&hint);
        let spinner = gtk::Spinner::new();
        spinner.set_valign(gtk::Align::Center);
        spinner.set_visible(false);
        head.append(&titles);
        head.append(&spinner);
        outer.append(&head);

        let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_hexpand(true);
        scroller.set_vexpand(true);
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroller.set_child(Some(&content));
        outer.append(&scroller);
        let pane = Pane::new();
        outer.append(&pane.root);

        let close = footer_button("Close", ButtonKind::Normal);
        let update_all = footer_button("Update everything", ButtonKind::Suggested);
        update_all.set_sensitive(false);
        let migrate = footer_button("Migrate to v2…", ButtonKind::Normal);
        migrate.set_visible(false);
        let relocate = footer_button("Tidy up the installation…", ButtonKind::Normal);
        relocate.set_visible(false);
        outer.append(&footer(&[&close, &relocate, &migrate, &update_all]));
        window.set_child(Some(&outer));

        let ui = Rc::new(Ui {
            window: window.clone(),
            summary,
            hint,
            spinner,
            refresh: refresh.clone(),
            content,
            scroller,
            pane,
            update_all: update_all.clone(),
            migrate: migrate.clone(),
            relocate: relocate.clone(),
            snapshot: RefCell::new(Snapshot::default()),
            loading: Cell::new(false),
            again: Cell::new(None),
        });

        let weak = Rc::downgrade(&ui);
        refresh.connect_clicked({
            let weak = weak.clone();
            move |_| {
                if let Some(ui) = weak.upgrade() {
                    ui.reload(true);
                }
            }
        });
        ui.pane.retry.connect_clicked({
            let weak = weak.clone();
            move |_| {
                if let Some(ui) = weak.upgrade() {
                    ui.reload(true);
                }
            }
        });
        update_all.connect_clicked({
            let weak = weak.clone();
            move |_| {
                if let Some(ui) = weak.upgrade() {
                    ui.update_all();
                }
            }
        });
        migrate.connect_clicked({
            let weak = weak.clone();
            move |_| {
                if let Some(ui) = weak.upgrade() {
                    ui.migrate();
                }
            }
        });
        relocate.connect_clicked({
            let weak = weak.clone();
            move |_| {
                if let Some(ui) = weak.upgrade() {
                    ui.relocate();
                }
            }
        });
        let win = window.downgrade();
        close.connect_clicked(move |_| {
            if let Some(win) = win.upgrade() {
                win.close();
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

        ui.reload(true);
        ui
    }

    fn set_loading(&self, loading: bool) {
        self.loading.set(loading);
        self.spinner.set_visible(loading);
        if loading {
            self.spinner.start();
            self.hint.set_text("Checking…");
            self.hint.set_visible(self.snapshot.borrow().repo.is_some());
        } else {
            self.spinner.stop();
        }
        self.refresh.set_sensitive(!loading);
    }

    fn reload(self: &Rc<Self>, remote: bool) {
        if self.loading.get() {
            self.again
                .set(Some(remote || self.again.get().unwrap_or(false)));
            return;
        }
        self.set_loading(true);
        let (tx, rx) = async_channel::bounded::<Snapshot>(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(scan(remote));
        });
        let weak = Rc::downgrade(self);
        // Idle priority: the list is built after the window's first paint
        // (a dozen rows cost ~30 ms before the window could paint).
        glib::MainContext::default().spawn_local_with_priority(
            glib::Priority::DEFAULT_IDLE,
            async move {
                let snapshot = rx.recv().await.ok();
                let Some(ui) = weak.upgrade() else { return };
                match snapshot {
                    Some(snapshot) => ui.rebuild(snapshot),
                    None => ui.set_loading(false),
                }
                if let Some(remote) = ui.again.take() {
                    ui.reload(remote);
                }
            },
        );
    }

    fn clear_content(&self) {
        while let Some(child) = self.content.first_child() {
            self.content.remove(&child);
        }
    }

    fn rebuild(self: &Rc<Self>, snap: Snapshot) {
        self.set_loading(false);
        self.summary.set_text(&text::status_title(&snap));
        let hint = text::hint(&snap);
        self.hint.set_text(hint.as_deref().unwrap_or(""));
        self.hint.set_visible(hint.is_some());
        self.update_all
            .set_sensitive(snap.repo.is_some() && outdated_count(&snap.tools) > 0);
        self.migrate
            .set_visible(snap.repo.is_some() && !snap.migratable.is_empty());
        self.relocate.set_visible(!snap.relocate.is_empty());
        self.clear_content();

        if let Some(error) = &snap.error {
            self.scroller.set_visible(false);
            self.pane.show(
                "dialog-warning-symbolic",
                "The catalogue could not be read",
                error,
                true,
            );
        } else if snap.tools.is_empty() {
            self.scroller.set_visible(false);
            self.pane
                .show("view-list-symbolic", "No tool in the catalogue.", "", true);
        } else {
            self.pane.root.set_visible(false);
            self.scroller.set_visible(true);
            if snap.repo.is_none() {
                self.missing_repo_card();
            }
            self.fill(&snap);
        }
        *self.snapshot.borrow_mut() = snap;
    }

    fn missing_repo_card(self: &Rc<Self>) {
        let boxed = card(&self.content);
        let clone = footer_button("Clone the repository", ButtonKind::Suggested);
        row(
            &boxed,
            "Pop Manager needs a copy of the repository to install and update the tools. Clone it with the GitHub CLI (gh) or set its location in POP_MANAGER_REPO.",
            &clone,
        );
        let weak = Rc::downgrade(self);
        clone.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.launch(
                    "clone".to_string(),
                    "Cloning the repository".to_string(),
                    Job::CloneRepo,
                    false,
                );
            }
        });
    }

    fn fill(self: &Rc<Self>, snap: &Snapshot) {
        let Some(manifest) = &snap.manifest else {
            return;
        };
        let mut categories: Vec<&str> = Vec::new();
        for st in &snap.tools {
            if !categories.contains(&st.category.as_str()) {
                categories.push(&st.category);
            }
        }
        let repo_found = snap.repo.is_some();
        for category in categories {
            group(&self.content, &text::category_title(category));
            let boxed = card(&self.content);
            for st in snap.tools.iter().filter(|s| s.category == category) {
                if let Some(tool) = manifest.tools.iter().find(|t| t.key == st.key) {
                    boxed.append(&self.tool_row(tool, st, repo_found));
                }
            }
        }
    }

    fn tool_row(self: &Rc<Self>, tool: &Tool, st: &ToolStatus, repo_found: bool) -> gtk::Box {
        let r = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        r.add_css_class("setting-row");

        let txt = gtk::Box::new(gtk::Orientation::Vertical, 3);
        txt.set_hexpand(true);
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let name = gtk::Label::new(Some(&st.name));
        name.set_xalign(0.0);
        name.add_css_class("heading");
        top.append(&name);
        for (label, kind) in text::chips(st) {
            top.append(&chip(&label, kind));
        }
        let desc = gtk::Label::new(Some(&st.description));
        desc.set_xalign(0.0);
        desc.set_wrap(true);
        desc.add_css_class("dim-label");
        let state = gtk::Label::new(Some(&text::state_line(st)));
        state.set_xalign(0.0);
        state.set_wrap(true);
        state.add_css_class("dim-label");
        txt.append(&top);
        txt.append(&desc);
        txt.append(&state);
        if let Some(line) = text::install_line(st) {
            let dir = gtk::Label::new(Some(&line));
            dir.set_xalign(0.0);
            dir.set_wrap(true);
            dir.set_selectable(true);
            dir.add_css_class("dim-label");
            txt.append(&dir);
        }
        r.append(&txt);

        let actions = row_actions(tool, st, repo_found);
        if let Some(primary) = actions.primary {
            let b = footer_button(&text::primary_label(primary), ButtonKind::Suggested);
            b.set_valign(gtk::Align::Center);
            let (weak, tool) = (Rc::downgrade(self), tool.clone());
            b.connect_clicked(move |_| {
                if let Some(ui) = weak.upgrade() {
                    ui.act(&tool, primary);
                }
            });
            r.append(&b);
        }
        if !actions.menu.is_empty() {
            r.append(&self.menu_button(tool, actions.menu));
        }
        r
    }

    fn menu_button(self: &Rc<Self>, tool: &Tool, items: Vec<RowAction>) -> gtk::MenuButton {
        let mb = gtk::MenuButton::new();
        mb.set_icon_name("view-more-symbolic");
        mb.set_tooltip_text(Some("More actions"));
        mb.set_valign(gtk::Align::Center);
        let (weak, tool) = (Rc::downgrade(self), tool.clone());
        mb.set_create_popup_func(move |mb| {
            let popover = gtk::Popover::new();
            let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
            for action in &items {
                let item = gtk::Button::with_label(&text::menu_label(&tool, *action));
                item.add_css_class("flat");
                if action.destructive() {
                    item.add_css_class("destructive-action");
                }
                if let Some(label) = item.child().and_downcast::<gtk::Label>() {
                    label.set_xalign(0.0);
                }
                let (weak, tool, action, popover) =
                    (weak.clone(), tool.clone(), *action, popover.downgrade());
                item.connect_clicked(move |_| {
                    if let Some(popover) = popover.upgrade() {
                        popover.popdown();
                    }
                    if let Some(ui) = weak.upgrade() {
                        ui.act(&tool, action);
                    }
                });
                list.append(&item);
            }
            popover.set_child(Some(&list));
            mb.set_popover(Some(&popover));
        });
        mb
    }

    fn act(self: &Rc<Self>, tool: &Tool, action: RowAction) {
        let key = format!("{}:{action:?}", tool.key);
        let title = text::job_title(tool, action);
        let job = Job::Tool {
            tool: tool.key.clone(),
            action,
        };
        let self_update = tool.key == SELF_KEY
            && matches!(
                action,
                RowAction::Update | RowAction::Reinstall(Gen::V2) | RowAction::Install(Gen::V2)
            );
        let weak = Rc::downgrade(self);
        let start = move || {
            if let Some(ui) = weak.upgrade() {
                ui.launch(key.clone(), title.clone(), job.clone(), self_update);
            }
        };
        if !action.needs_confirmation() {
            start();
            return;
        }
        let body = text::confirm_text(tool, action);
        let (heading, cancel) = ("Confirmation".to_string(), "Annuler".to_string());
        let (yes, kind) = if action.destructive() {
            ("Remove".to_string(), ButtonKind::Destructive)
        } else {
            ("Confirmer".to_string(), ButtonKind::Suggested)
        };
        dialogs::confirm(
            &self.window,
            &Confirmation {
                heading: &heading,
                body: &body,
                cancel: &cancel,
                yes: &yes,
                kind,
            },
            start,
        );
    }

    fn update_all(self: &Rc<Self>) {
        let self_update = self
            .snapshot
            .borrow()
            .tools
            .iter()
            .find(|t| t.key == SELF_KEY)
            .and_then(|t| t.v2.as_ref())
            .is_some_and(|v2| v2.installed && v2.outdated);
        self.launch(
            "update-all".to_string(),
            "Updating the tools".to_string(),
            Job::UpdateAll,
            self_update,
        );
    }

    fn migrate(self: &Rc<Self>) {
        let names: Vec<String> = {
            let snap = self.snapshot.borrow();
            snap.tools
                .iter()
                .filter(|t| snap.migratable.contains(&t.key))
                .map(|t| t.name.clone())
                .collect()
        };
        let weak = Rc::downgrade(self);
        dialogs::run_work(
            Some(self.window.upcast_ref()),
            "migrate-preview",
            "Migration to v2 — preview",
            None,
            |log| run_job(&Job::Migrate { preview: true }, log),
            move |ok| {
                let Some(ui) = weak.upgrade() else { return };
                if !ok {
                    return;
                }
                let body = tf("Migrate to v2?\n\nFor: {tools}.\n\nThe Rust version is installed and checked, then the Python version is DELETED (launchers, services, panel button). Your settings are kept and a backup is made in ~/pop-tools/backups/. The details of what will be removed are in the previous window.", &[("tools", &names.join(", "))]);
                let (heading, cancel, yes) = (
                    "Confirmation".to_string(),
                    "Annuler".to_string(),
                    "Migrate".to_string(),
                );
                let weak = Rc::downgrade(&ui);
                let self_migrates = names.iter().any(|n| n == "Pop Manager");
                dialogs::confirm(
                    &ui.window,
                    &Confirmation {
                        heading: &heading,
                        body: &body,
                        cancel: &cancel,
                        yes: &yes,
                        kind: ButtonKind::Destructive,
                    },
                    move || {
                        if let Some(ui) = weak.upgrade() {
                            ui.launch(
                                "migrate".to_string(),
                                "Migration to v2".to_string(),
                                Job::Migrate { preview: false },
                                self_migrates,
                            );
                        }
                    },
                );
            },
        );
    }

    fn relocate(self: &Rc<Self>) {
        let (moves, home) = {
            let snap = self.snapshot.borrow();
            (
                snap.relocate.join("\n"),
                common::xdg::tilde(&snap.tools_home),
            )
        };
        let weak = Rc::downgrade(self);
        dialogs::run_work(
            Some(self.window.upcast_ref()),
            "relocate-preview",
            "Tidying up — preview",
            None,
            |log| run_job(&Job::Relocate { preview: true }, log),
            move |ok| {
                let Some(ui) = weak.upgrade() else { return };
                if !ok {
                    return;
                }
                let body = tf(
                    "Tidy up the installation in {home}?\n\nWill be moved:\n{moves}\n\nA backup of the rewritten files is made first; nothing is deleted before the check, and everything is put back if it fails. No service is restarted. A link is left at the old location.",
                    &[("home", &home), ("moves", &moves)],
                );
                let (heading, cancel, yes) = (
                    "Confirmation".to_string(),
                    "Annuler".to_string(),
                    "Tidy up".to_string(),
                );
                let weak = Rc::downgrade(&ui);
                dialogs::confirm(
                    &ui.window,
                    &Confirmation {
                        heading: &heading,
                        body: &body,
                        cancel: &cancel,
                        yes: &yes,
                        kind: ButtonKind::Suggested,
                    },
                    move || {
                        if let Some(ui) = weak.upgrade() {
                            ui.launch(
                                "relocate".to_string(),
                                "Tidying up the installation".to_string(),
                                Job::Relocate { preview: false },
                                false,
                            );
                        }
                    },
                );
            },
        );
    }

    fn launch(self: &Rc<Self>, key: String, title: String, job: Job, self_update: bool) {
        let weak = Rc::downgrade(self);
        dialogs::run_work(
            Some(self.window.upcast_ref()),
            &key,
            &title,
            None,
            move |log| run_job(&job, log),
            move |ok| {
                let Some(ui) = weak.upgrade() else { return };
                ui.reload(false);
                if ok && self_update {
                    ui.offer_restart();
                }
            },
        );
    }

    fn offer_restart(self: &Rc<Self>) {
        let (heading, body) = (
            "Pop Manager has been updated".to_string(),
            "Restart it to use the new version.".to_string(),
        );
        let (cancel, yes) = ("Later".to_string(), "Restart".to_string());
        let weak = Rc::downgrade(self);
        dialogs::confirm(
            &self.window,
            &Confirmation {
                heading: &heading,
                body: &body,
                cancel: &cancel,
                yes: &yes,
                kind: ButtonKind::Suggested,
            },
            move || {
                if let Some(ui) = weak.upgrade() {
                    ui.restart();
                }
            },
        );
    }

    /// Relaunches the installed version, then quits. The new instance waits for
    /// **this process to end** (`tail --pid`, no polling or sleeping): the application
    /// is unique, so while this one holds its bus name the new one would hand over
    /// the request and exit. Without `tail`, falls back to one second.
    fn restart(&self) {
        let installed = Paths::from_env().ok().and_then(|paths| {
            let snap = self.snapshot.borrow();
            job::installed_binary(snap.manifest.as_ref()?, &paths, SELF_KEY)
        });
        let Some(exe) = installed.or_else(|| std::env::current_exe().ok()) else {
            return;
        };
        let mut cmd = Command::new("sh");
        cmd.arg("-c")
            .arg(
                r#"if command -v tail >/dev/null 2>&1; then tail --pid="$1" -f /dev/null; else sleep 1; fi; exec "$0""#,
            )
            .arg(exe)
            .arg(std::process::id().to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        scrub_child_env(&mut cmd);
        match cmd.spawn() {
            Ok(_) => {
                if let Some(app) = self.window.application() {
                    app.quit();
                }
            }
            Err(e) => dialogs::error(
                &self.window,
                &tf("Could not restart: {error}", &[("error", &e.to_string())]),
            ),
        }
    }
}
