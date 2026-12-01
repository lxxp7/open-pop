//! Page and folder management: add, move, delete and their context menus.

use super::*;

impl Organizer {
    pub(super) fn add_page(self: &Rc<Self>) {
        let next = self.st.borrow().layout.pages.len();
        let weak = Rc::downgrade(self);
        dialogs::prompt(
            &self.window,
            "New page",
            &page_label("", next),
            move |name| {
                let Some(o) = weak.upgrade() else { return };
                {
                    let mut st = o.st.borrow_mut();
                    st.layout.pages.push(Page::new(name));
                    layout::save(&st.layout);
                }
                o.rebuild();
                let last = o.st.borrow().layout.pages.len().saturating_sub(1);
                o.show_page(last as u32);
            },
        );
    }

    pub(super) fn tab_menu(self: &Rc<Self>, anchor: &impl IsA<gtk::Widget>, page: Uid) {
        let pop = gtk::Popover::new();
        pop.set_parent(anchor);
        // Detach on close so right-clicks do not accumulate popovers.
        // The detached menu no longer links focus to the rail: remember where it
        // came from, so a rebuild triggered by one of its items
        // gives focus back to the row (`rebuild`). Forgotten as soon as control returns
        // to the loop, so only after the clicked item's action.
        self.menu_origin.set(Some(RailFocus::Page(page)));
        // A second right click in the same gesture opens a new menu before the
        // previous one's idle runs: that idle must not clear the
        // new one's origin.
        let gen = self.menu_gen.get() + 1;
        self.menu_gen.set(gen);
        let weak = Rc::downgrade(self);
        pop.connect_closed(move |p| {
            if p.parent().is_some() {
                p.unparent();
            }
            let weak = weak.clone();
            glib::idle_add_local_once(move || {
                if let Some(o) = weak.upgrade() {
                    if origin_expires(gen, o.menu_gen.get()) {
                        o.menu_origin.set(None);
                    }
                }
            });
        });
        let menu = gtk::Box::new(gtk::Orientation::Vertical, 2);
        margins(&menu, 4);

        let (idx, count, name) = {
            let st = self.st.borrow();
            (
                st.layout.page_index(page).unwrap_or(0),
                st.layout.pages.len(),
                st.layout
                    .page(page)
                    .map(|p| p.name.clone())
                    .unwrap_or_default(),
            )
        };

        let weak = Rc::downgrade(self);
        menu_item(&menu, &pop, "Rename page", false, move || {
            let Some(o) = weak.upgrade() else { return };
            let inner = Rc::downgrade(&o);
            dialogs::prompt(&o.window, "Rename", &name, move |nm| {
                let Some(o) = inner.upgrade() else { return };
                {
                    let mut st = o.st.borrow_mut();
                    if let Some(p) = st.layout.page_mut(page) {
                        p.name = nm;
                    }
                    layout::save(&st.layout);
                }
                o.rebuild();
            });
        });
        if idx > 0 {
            let weak = Rc::downgrade(self);
            menu_item(&menu, &pop, "◀ Move left", false, move || {
                if let Some(o) = weak.upgrade() {
                    o.move_page(page, -1);
                }
            });
        }
        if idx + 1 < count {
            let weak = Rc::downgrade(self);
            menu_item(&menu, &pop, "Move right ▶", false, move || {
                if let Some(o) = weak.upgrade() {
                    o.move_page(page, 1);
                }
            });
        }
        if count > 1 {
            let weak = Rc::downgrade(self);
            menu_item(&menu, &pop, "Delete page", true, move || {
                if let Some(o) = weak.upgrade() {
                    o.confirm_delete_page(page);
                }
            });
        }
        pop.set_child(Some(&menu));
        self.show_menu(&pop);
    }

    fn move_page(self: &Rc<Self>, page: Uid, delta: isize) {
        let target = {
            let mut st = self.st.borrow_mut();
            let Some(i) = st.layout.page_index(page) else {
                return;
            };
            let j = i as isize + delta;
            if j < 0 || j as usize >= st.layout.pages.len() {
                return;
            }
            st.layout.pages.swap(i, j as usize);
            layout::save(&st.layout);
            j as usize
        };
        self.rebuild();
        self.show_page(target as u32);
    }

    fn confirm_delete_page(self: &Rc<Self>, page: Uid) {
        let (name, count) = {
            let st = self.st.borrow();
            let Some(p) = st.layout.page(page) else {
                return;
            };
            let count = p
                .folders
                .iter()
                .flat_map(|f| f.apps.iter())
                .filter(|a| st.apps.contains_key(*a))
                .count();
            (
                page_label(&p.name, st.layout.page_index(page).unwrap_or(0)),
                count,
            )
        };
        let message = tf(
            "Delete the page \"{name}\"?\n\n\
             Its folders will be deleted; its {n} apps will be sorted by \
             category onto the first page.",
            &[("name", &name), ("n", &count.to_string())],
        );
        self.confirm_delete(count, &message, move |o| o.delete_page(page));
    }

    fn confirm_delete(
        self: &Rc<Self>,
        count: usize,
        message: &str,
        delete: impl Fn(&Rc<Self>) + 'static,
    ) {
        if count == 0 {
            delete(self);
            return;
        }
        let weak = Rc::downgrade(self);
        dialogs::ask(&self.window, message, move || {
            if let Some(o) = weak.upgrade() {
                delete(&o);
            }
        });
    }

    fn delete_page(self: &Rc<Self>, page: Uid) {
        {
            let mut st = self.st.borrow_mut();
            if let Some(i) = st.layout.page_index(page) {
                st.layout.pages.remove(i);
            }
            layout::save(&st.layout);
        }
        self.reload();
    }

    pub(super) fn add_folder(self: &Rc<Self>, page: Uid) {
        let weak = Rc::downgrade(self);
        dialogs::prompt(&self.window, "New folder", "Folder", move |name| {
            let Some(o) = weak.upgrade() else { return };
            {
                let mut st = o.st.borrow_mut();
                if let Some(p) = st.layout.page_mut(page) {
                    p.folders.push(Folder::new(name));
                }
                layout::save(&st.layout);
            }
            o.rebuild();
        });
    }

    pub(super) fn folder_menu(
        self: &Rc<Self>,
        anchor: &impl IsA<gtk::Widget>,
        page: Uid,
        folder: Uid,
    ) {
        let pop = gtk::Popover::new();
        pop.set_parent(anchor);
        // Detached on close, like the other menus.
        pop.connect_closed(|p| {
            if p.parent().is_some() {
                p.unparent();
            }
        });
        let menu = gtk::Box::new(gtk::Orientation::Vertical, 2);
        margins(&menu, 4);

        let weak = Rc::downgrade(self);
        menu_item(&menu, &pop, "Rename", false, move || {
            let Some(o) = weak.upgrade() else { return };
            let current =
                o.st.borrow()
                    .layout
                    .page(page)
                    .and_then(|p| p.folders.iter().find(|f| f.uid == folder))
                    .map(|f| f.name.clone())
                    .unwrap_or_default();
            let inner = Rc::downgrade(&o);
            dialogs::prompt(&o.window, "Rename folder", &current, move |nm| {
                let Some(o) = inner.upgrade() else { return };
                {
                    let mut st = o.st.borrow_mut();
                    if let Some(f) = st.layout.folder_mut(page, folder) {
                        f.name = nm;
                    }
                    layout::save(&st.layout);
                }
                o.rebuild();
            });
        });
        let weak = Rc::downgrade(self);
        menu_item(&menu, &pop, "▲ Move up", false, move || {
            if let Some(o) = weak.upgrade() {
                o.move_folder(page, folder, -1);
            }
        });
        let weak = Rc::downgrade(self);
        menu_item(&menu, &pop, "▼ Move down", false, move || {
            if let Some(o) = weak.upgrade() {
                o.move_folder(page, folder, 1);
            }
        });
        let weak = Rc::downgrade(self);
        menu_item(&menu, &pop, "Delete folder", true, move || {
            if let Some(o) = weak.upgrade() {
                o.confirm_delete_folder(page, folder);
            }
        });
        pop.set_child(Some(&menu));
        self.show_menu(&pop);
    }

    fn move_folder(self: &Rc<Self>, page: Uid, folder: Uid, delta: isize) {
        {
            let mut st = self.st.borrow_mut();
            let Some(pi) = st.layout.page_index(page) else {
                return;
            };
            let p = &mut st.layout.pages[pi];
            let Some(i) = p.folder_index(folder) else {
                return;
            };
            let j = i as isize + delta;
            if j < 0 || j as usize >= p.folders.len() {
                return;
            }
            p.folders.swap(i, j as usize);
            layout::save(&st.layout);
        }
        self.rebuild();
    }

    fn confirm_delete_folder(self: &Rc<Self>, page: Uid, folder: Uid) {
        let (name, count) = {
            let st = self.st.borrow();
            let Some(f) = st
                .layout
                .page(page)
                .and_then(|p| p.folders.iter().find(|f| f.uid == folder))
            else {
                return;
            };
            let count = f.apps.iter().filter(|a| st.apps.contains_key(*a)).count();
            (f.name.clone(), count)
        };
        let message = tf(
            "Delete the folder \"{name}\"?\n\n\
             Its {n} apps will be sorted by category onto the first page.",
            &[("name", &name), ("n", &count.to_string())],
        );
        self.confirm_delete(count, &message, move |o| o.delete_folder(page, folder));
    }

    fn delete_folder(self: &Rc<Self>, page: Uid, folder: Uid) {
        {
            let mut st = self.st.borrow_mut();
            if let Some(pi) = st.layout.page_index(page) {
                if let Some(i) = st.layout.pages[pi].folder_index(folder) {
                    st.layout.pages[pi].folders.remove(i);
                }
            }
            layout::save(&st.layout);
        }
        self.reload();
    }
}
