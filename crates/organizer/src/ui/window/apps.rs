//! Per-app actions: launch, tile context menu, hide, add, uninstall, system update.

use super::*;

/// Command that deletes `path` with administrator rights. `--`: a
/// path starting with `-` must not be taken for an option.
fn pkexec_rm_argv(path: &str) -> Vec<String> {
    ["pkexec", "rm", "-f", "--", path]
        .map(String::from)
        .to_vec()
}

/// Direct deletion if the file is under `$HOME`,
/// otherwise `pkexec rm -f`. Independent of the grid (see [`win_weak`]).
fn remove_local(path: &str, parent: &glib::WeakRef<gtk::Window>, reload: &Weak<Organizer>) {
    let parent_win = dialogs::live_parent(parent);
    let home = std::fs::canonicalize(common::xdg::home()).unwrap_or_else(|_| common::xdg::home());
    let real = std::fs::canonicalize(path).unwrap_or_else(|_| std::path::PathBuf::from(path));
    let reload = reload.clone();
    if !path.is_empty() && real.starts_with(&home) {
        match std::fs::remove_file(&real) {
            Ok(()) => {
                if let Some(o) = reload.upgrade() {
                    o.reload();
                }
            }
            Err(e) => {
                let msg = tf("Deletion failed:\n{e}", &[("e", &e.to_string())]);
                match &parent_win {
                    Some(win) => dialogs::error(win, &msg),
                    None => eprintln!("{msg}"),
                }
            }
        }
        return;
    }
    dialogs::run_process(
        parent_win.as_ref(),
        pkexec_rm_argv(path),
        &format!("rm {path}"),
        "Uninstalling…",
        move || {
            if let Some(o) = reload.upgrade() {
                o.reload();
            }
        },
    );
}

impl Organizer {
    pub(super) fn maybe_launch(self: &Rc<Self>, app_id: &str) {
        let (info, name) = {
            let st = self.st.borrow();
            if st.dragging {
                return;
            }
            match st.apps.get(app_id) {
                Some(e) => (e.info.clone(), e.name.clone()),
                None => return,
            }
        };
        // Display launch context: provides the Wayland activation token, else the
        // launched app's window may not take focus.
        let launch_ctx = WidgetExt::display(&self.window).app_launch_context();
        // No `GSK_RENDERER=cairo` (set for the grid only) for the launched app.
        crate::menu::exec::apply_launch_env(&launch_ctx);
        match info.launch(&[], Some(&launch_ctx)) {
            Ok(()) => {
                {
                    let mut st = self.st.borrow_mut();
                    *st.usage.entry(app_id.to_string()).or_insert(0) += 1;
                    config::save_usage(&st.usage);
                }
                if self.applet {
                    // Like a launcher: hide after launching.
                    self.dismiss();
                }
            }
            Err(e) => {
                dialogs::error(
                    &self.window,
                    &tf(
                        "Could not launch {name}:\n{msg}",
                        &[("name", &name), ("msg", e.message())],
                    ),
                );
            }
        }
    }

    pub(super) fn tile_menu(
        self: &Rc<Self>,
        anchor: &gtk::Box,
        app_id: &str,
        location: Option<(Uid, Uid)>,
        x: f64,
        y: f64,
    ) {
        let pop = gtk::Popover::new();
        pop.set_parent(anchor);
        // Detach on close so right-clicks do not accumulate popovers.
        pop.connect_closed(|p| {
            if p.parent().is_some() {
                p.unparent();
            }
        });
        pop.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        let menu = gtk::Box::new(gtk::Orientation::Vertical, 2);
        margins(&menu, 4);

        let id = app_id.to_string();
        let weak = Rc::downgrade(self);
        let launch_id = id.clone();
        menu_item(&menu, &pop, "Launch", false, move || {
            if let Some(o) = weak.upgrade() {
                o.maybe_launch(&launch_id);
            }
        });

        let current_page = location.map(|(p, _)| p);
        let others: Vec<(Uid, String)> = {
            let st = self.st.borrow();
            st.layout
                .pages
                .iter()
                .enumerate()
                .filter(|(_, p)| Some(p.uid) != current_page)
                .map(|(i, p)| (p.uid, page_label(&p.name, i)))
                .collect()
        };
        if !others.is_empty() {
            let sep = gtk::Label::new(Some("Move to:"));
            sep.set_xalign(0.0);
            sep.add_css_class("dim-label");
            sep.set_margin_top(4);
            menu.append(&sep);
            for (uid, name) in others {
                let label = format!("  {name}");
                let weak = Rc::downgrade(self);
                let move_id = id.clone();
                menu_item(&menu, &pop, &label, false, move || {
                    if let Some(o) = weak.upgrade() {
                        o.move_to_page(&move_id, uid);
                    }
                });
            }
        }

        let weak = Rc::downgrade(self);
        let hide_id = id.clone();
        menu_item(&menu, &pop, "Hide", false, move || {
            if let Some(o) = weak.upgrade() {
                o.hide_app(&hide_id);
            }
        });

        let source = self
            .st
            .borrow()
            .apps
            .get(&id)
            .map(|e| e.source.label())
            .unwrap_or("apt");
        let weak = Rc::downgrade(self);
        let uninstall_id = id.clone();
        menu_item(
            &menu,
            &pop,
            &format!("Uninstall  ({source})"),
            true,
            move || {
                if let Some(o) = weak.upgrade() {
                    o.confirm_uninstall(&uninstall_id);
                }
            },
        );
        pop.set_child(Some(&menu));
        self.show_menu(&pop);
    }

    fn hide_app(self: &Rc<Self>, app_id: &str) {
        {
            let mut st = self.st.borrow_mut();
            st.hidden.insert(app_id.to_string());
            st.cfg.hidden = st.hidden.iter().cloned().collect();
            st.cfg.save();
        }
        self.rebuild();
    }

    /// absent from the layout.
    pub fn unhide_app(self: &Rc<Self>, app_id: &str) {
        {
            let mut st = self.st.borrow_mut();
            st.hidden.remove(app_id);
            st.cfg.hidden = st.hidden.iter().cloned().collect();
            st.cfg.save();
        }
        self.reload();
    }

    fn move_to_page(self: &Rc<Self>, app_id: &str, page: Uid) {
        self.st.borrow_mut().drag_src = None;
        let Some(folder) = self.folder_for_app_category(app_id, page) else {
            return;
        };
        self.move_app(app_id, (page, folder), None);
    }

    pub(super) fn add_app(self: &Rc<Self>) {
        let dialog = gtk::FileDialog::new();
        dialog.set_title("Add an app (.deb, .flatpak…)");
        let filt = gtk::FileFilter::new();
        filt.set_name(Some("Paquets (.deb, .flatpak, .snap)"));
        for pat in ["*.deb", "*.flatpak", "*.flatpakref", "*.snap"] {
            filt.add_pattern(pat);
        }
        let store = gio::ListStore::new::<gtk::FileFilter>();
        store.append(&filt);
        dialog.set_filters(Some(&store));
        dialog.set_default_filter(Some(&filt));

        let weak = Rc::downgrade(self);
        dialog.open(Some(&self.window), gio::Cancellable::NONE, move |res| {
            let Some(o) = weak.upgrade() else { return };
            let Ok(file) = res else { return }; // cancelled by the user
            let Some(path) = file.path() else { return };
            let path = path.to_string_lossy().into_owned();
            match appscan::install_plan(&path) {
                None => dialogs::error(
                    &o.window,
                    &tf(
                        "Unsupported format ({ext}).",
                        &[("ext", &appscan::display_extension(&path))],
                    ),
                ),
                Some((argv, desc)) => {
                    let parent = win_weak(&o);
                    let reload = Rc::downgrade(&o);
                    let desc2 = desc.clone();
                    dialogs::ask_detached(
                        &o.window,
                        &tf("Install this package?\n\n$ {desc}", &[("desc", &desc)]),
                        move || {
                            let reload = reload.clone();
                            dialogs::run_process(
                                dialogs::live_parent(&parent).as_ref(),
                                argv.clone(),
                                &desc2,
                                "Installing…",
                                move || {
                                    if let Some(o) = reload.upgrade() {
                                        o.reload();
                                    }
                                },
                            );
                        },
                    );
                }
            }
        });
    }

    fn confirm_uninstall(self: &Rc<Self>, app_id: &str) {
        let Some(entry) = self.st.borrow().apps.get(app_id).cloned() else {
            return;
        };
        if entry.source != Source::Apt {
            // Flatpak / Snap: the plan is deduced without running a command.
            self.on_uninstall_plan(&entry.name, entry.uninstall_plan(), &[]);
            return;
        }
        // APT: `dpkg -S` (file owner) then `apt-get -s remove`
        // (up to 20 s). `apt-get remove -y` also removes dependents without
        // asking: simulate first (unprivileged) to show them in the
        // confirmation. Both run off the UI thread; meanwhile a
        // "Checking…" window stays shown; a second click on the
        // same app brings it back to front instead of starting a second simulation.
        let Some(busy) = dialogs::busy(
            &self.window,
            &format!("verify:{app_id}"),
            "Uninstall",
            "Checking affected packages…",
        ) else {
            return; // already running for this app: its window is brought to front
        };
        let (source, source_ref, filename) = (
            entry.source,
            entry.source_ref.clone(),
            entry.filename.clone(),
        );
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let plan = appscan::uninstall_plan_for(source, source_ref.as_deref(), &filename);
            let extra = match &plan {
                UninstallPlan::Command { argv, .. } => {
                    appscan::apt_extra_removals(argv.last().map(String::as_str).unwrap_or_default())
                }
                UninstallPlan::LocalFile(_) => Vec::new(),
            };
            let _ = tx.send_blocking((plan, extra));
        });
        let weak = Rc::downgrade(self);
        let name = entry.name.clone();
        glib::spawn_future_local(async move {
            let result = rx.recv().await;
            if busy.is_closed() {
                return; // cancelled by the user during the check
            }
            busy.close();
            if let (Ok((plan, extra)), Some(o)) = (result, weak.upgrade()) {
                o.on_uninstall_plan(&name, plan, &extra);
            }
        });
    }

    fn on_uninstall_plan(self: &Rc<Self>, name: &str, plan: UninstallPlan, extra: &[String]) {
        match plan {
            UninstallPlan::LocalFile(path) if path.is_empty() => {
                dialogs::error(
                    &self.window,
                    "No .desktop file is associated with this application.",
                );
            }
            UninstallPlan::LocalFile(path) => {
                let parent = win_weak(self);
                let reload = Rc::downgrade(self);
                let p = path.clone();
                dialogs::ask_detached(
                    &self.window,
                    &tf(
                        "\"{name}\" is not managed by any package.\n\n\
                         Delete the launcher file?\n{path}",
                        &[("name", name), ("path", &path)],
                    ),
                    move || remove_local(&p, &parent, &reload),
                );
            }
            UninstallPlan::Command { argv, desc } => {
                self.ask_uninstall(name, argv, desc, extra);
            }
        }
    }

    /// "Uninstall … ?" confirmation with the exact command, then execution
    /// with live output. `extra`: other packages that would be removed.
    fn ask_uninstall(
        self: &Rc<Self>,
        name: &str,
        argv: Vec<String>,
        desc: String,
        extra: &[String],
    ) {
        const SHOWN: usize = 15;
        let mut body = tf(
            "Uninstall \"{name}\"?\n\nCommand:\n$ {desc}",
            &[("name", name), ("desc", &desc)],
        );
        if !extra.is_empty() {
            let mut list = extra
                .iter()
                .take(SHOWN)
                .map(|p| format!("• {p}"))
                .collect::<Vec<_>>()
                .join("\n");
            if extra.len() > SHOWN {
                list.push_str("\n…");
            }
            body.push_str(&tf(
                "\n\nWarning: this will also remove {n} other package(s):\n{list}",
                &[("n", &extra.len().to_string()), ("list", &list)],
            ));
        }
        // The confirmation outlives the grid closing: the action does not
        // depend on it (output parent and reload are optional).
        let parent = win_weak(self);
        let reload = Rc::downgrade(self);
        dialogs::ask_detached(&self.window, &body, move || {
            let reload = reload.clone();
            dialogs::run_process(
                dialogs::live_parent(&parent).as_ref(),
                argv.clone(),
                &desc,
                "Uninstalling…",
                move || {
                    if let Some(o) = reload.upgrade() {
                        o.reload();
                    }
                },
            );
        });
    }

    pub fn update_system(self: &Rc<Self>) {
        let parent = win_weak(self);
        let reload = Rc::downgrade(self);
        dialogs::ask_detached(
            &self.window,
            &String::from(
                "Check for and install system updates?\n\n\
                $ apt-get update\n$ apt-get upgrade\n$ flatpak update",
            ),
            move || {
                let reload = reload.clone();
                dialogs::run_steps(
                    dialogs::live_parent(&parent).as_ref(),
                    appscan::system_update_steps(),
                    "Updating the system…",
                    move || {
                        if let Some(o) = reload.upgrade() {
                            o.reload();
                        }
                    },
                );
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkexec_rm_guards_against_option_like_paths() {
        assert_eq!(
            pkexec_rm_argv("/usr/share/applications/-x.desktop"),
            [
                "pkexec",
                "rm",
                "-f",
                "--",
                "/usr/share/applications/-x.desktop"
            ]
        );
        let argv = pkexec_rm_argv("-rf");
        assert_eq!(argv[argv.len() - 2..], ["--", "-rf"]);
    }
}
