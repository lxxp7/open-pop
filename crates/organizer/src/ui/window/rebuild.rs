//! Keeping the view in sync: app rescans, layout reconciliation and full rebuilds.

use super::*;

impl Organizer {
    pub(super) fn on_apps_changed(self: &Rc<Self>) {
        // The signal can arrive in bursts during an install: batch them.
        if let Some(id) = self.st.borrow_mut().rescan_timer.take() {
            id.remove();
        }
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_seconds_local_once(2, move || {
            if let Some(o) = weak.upgrade() {
                o.st.borrow_mut().rescan_timer = None;
                o.reload();
            }
        });
        self.st.borrow_mut().rescan_timer = Some(id);
    }

    fn seed_layout(apps: &BTreeMap<String, AppEntry>) -> Layout {
        let mut by_cat: BTreeMap<String, Vec<&AppEntry>> = BTreeMap::new();
        for e in apps.values() {
            by_cat.entry(e.category.clone()).or_default().push(e);
        }
        let mut labels: Vec<String> = appscan::CATEGORY_ORDER
            .iter()
            .map(|(_, label)| label.to_string())
            .collect();
        labels.push(String::from(appscan::OTHER_LABEL));

        let mut page = Page::new("Home".to_string());
        for label in labels {
            let Some(entries) = by_cat.get(&label) else {
                continue;
            };
            let mut sorted: Vec<&AppEntry> = entries.clone();
            sorted.sort_by(|a, b| a.name_lower.cmp(&b.name_lower));
            let mut folder = Folder::new(label);
            folder.apps = sorted.iter().map(|e| e.id.clone()).collect();
            page.folders.push(folder);
        }
        Layout {
            pages: vec![page],
            extra: serde_json::Map::new(),
        }
    }

    fn reconcile(
        layout: &mut Layout,
        apps: &BTreeMap<String, AppEntry>,
        hidden: &BTreeSet<String>,
    ) {
        for page in &mut layout.pages {
            for folder in &mut page.folders {
                folder.apps.retain(|a| apps.contains_key(a));
            }
        }
        if layout.pages.is_empty() {
            layout.pages.push(Page::new("Home".to_string()));
        }
        let placed = layout.placed();
        let mut new_ids: Vec<&AppEntry> = apps
            .values()
            .filter(|e| !placed.contains(&e.id) && !hidden.contains(&e.id))
            .collect();
        if new_ids.is_empty() {
            return;
        }
        new_ids.sort_by(|a, b| a.name_lower.cmp(&b.name_lower));
        let first = layout.pages[0].uid;
        let plan: Vec<(String, String)> = new_ids
            .into_iter()
            .map(|e| (e.category.clone(), e.id.clone()))
            .collect();
        for (category, id) in plan {
            if let Some(uid) = layout.folder_for_category(first, &category, true) {
                if let Some(f) = layout.folder_mut(first, uid) {
                    f.apps.push(id);
                }
            }
        }
    }

    pub fn reload(self: &Rc<Self>) {
        {
            let mut st = self.st.borrow_mut();
            st.apps = appscan::scan();
            // An unchanged launch writes nothing.
            let dirty = match layout::load() {
                // No app found (broken XDG environment, empty GIO cache
                // during an install): keep the layout as it
                // is rather than emptying and rewriting it.
                Some(l) if st.apps.is_empty() => {
                    st.layout = l;
                    false
                }
                None => {
                    st.layout = Self::seed_layout(&st.apps);
                    true
                }
                Some(l) => {
                    let loaded = l.clone();
                    st.layout = l;
                    // Disjoint borrows of three fields of the same `State`.
                    let State {
                        layout,
                        apps,
                        hidden,
                        ..
                    } = &mut *st;
                    Self::reconcile(layout, apps, hidden);
                    *layout != loaded
                }
            };
            if dirty && !st.apps.is_empty() {
                layout::save(&st.layout);
            }
        }
        self.rebuild();
    }

    /// Texts of the rail and top bar, to reapply when needed.
    pub(super) fn apply_texts(&self) {
        self.pages_title.set_text("PAGES");
        self.folders_title.set_text("FOLDERS");
        self.add_page_row.set_label("＋ New page");
        self.empty_hint.set_text("Press Esc to show everything.");
    }

    /// Never during a drag: the widgets taking part (source, drop
    /// targets) would be destroyed under the pointer. The request is remembered and
    /// honored at the end of the drag (see [`Self::end_drag`]). Shown page,
    /// rail selection and focus, scroll positions, focused tile, search and
    /// collapsed folders are preserved.
    pub fn rebuild(self: &Rc<Self>) {
        if self.drag_in_progress() {
            self.st.borrow_mut().rebuild_pending = true;
            return;
        }
        let current = self.current_page_uid();
        // Rail widgets are destroyed then recreated: the focus they
        // had (for example on the row a menu was just opened from)
        // would be lost, and the arrows would lead nowhere.
        let rail_focus = self.rail_focus().or_else(|| self.menu_origin.take());
        // A still-open context menu is attached to a tile or rail row
        // about to be destroyed: it would stay floating (and GTK
        // would warn about a widget "still has children"). After computing the
        // focus, which may depend on it.
        self.close_menu();
        self.capture_view();
        self.rebuilding.set(true);
        while let Some(child) = self.stack.first_child() {
            self.stack.remove(&child);
        }
        self.pages_list.remove_all();
        {
            let mut st = self.st.borrow_mut();
            st.folders_ui.clear();
            st.frequents_ui = None;
            st.freq_scroller = None;
            st.tiles.clear();
            st.pages_ui.clear();
        }

        let pages: Vec<Uid> = self
            .st
            .borrow()
            .layout
            .pages
            .iter()
            .map(|p| p.uid)
            .collect();
        for (idx, uid) in pages.iter().enumerate() {
            let page_ui = self.build_page(*uid, idx == 0);
            self.stack
                .add_named(&page_ui.scroller, Some(&page_name(*uid)));
            self.st.borrow_mut().pages_ui.push(page_ui);
            self.pages_list.append(&self.build_page_row(*uid, idx));
        }
        let target = dragview::page_index_after_rebuild(current, &pages);
        if let Some(uid) = pages.get(target) {
            self.stack.set_visible_child_name(&page_name(*uid));
        }
        if let Some(row) = self.pages_list.row_at_index(target as i32) {
            self.pages_list.select_row(Some(&row));
        }
        self.rebuilding.set(false);
        self.refresh_folder_rail();
        if !self.st.borrow().filter.is_empty() {
            self.apply_filter();
        }
        if let Some(focus) = rail_focus {
            self.restore_rail_focus(focus);
        } else {
            self.restore_tile_focus();
        }
        self.st.borrow_mut().memo = ViewMemo::default();
        crate::menu::bench::grid_built();
    }

    fn capture_view(&self) {
        let focus = gtk::prelude::GtkWindowExt::focus(&self.window);
        let mut st = self.st.borrow_mut();
        let page_scroll = st
            .pages_ui
            .iter()
            .map(|p| (p.uid, p.scroller.vadjustment().value()))
            .collect();
        let freq_scroll = st
            .freq_scroller
            .as_ref()
            .map_or(0.0, |s| s.hadjustment().value());
        let tile_focus = focus.and_then(|f| {
            st.tiles
                .iter()
                .find(|t| t.child == f)
                .map(|t| (t.app_id.clone(), t.location.is_none()))
        });
        st.memo = ViewMemo {
            page_scroll,
            freq_scroll,
            tile_focus,
        };
    }

    fn restore_tile_focus(&self) {
        let st = self.st.borrow();
        let Some((id, chip)) = &st.memo.tile_focus else {
            return;
        };
        let current = self.current_page_uid();
        if let Some(tile) = st
            .tiles
            .iter()
            .find(|t| t.app_id == *id && t.location.is_none() == *chip && Some(t.page) == current)
        {
            tile.child.grab_focus();
        }
    }
}
