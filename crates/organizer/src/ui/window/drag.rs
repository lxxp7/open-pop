//! Drag and drop: drag lifecycle, hover-open, autoscroll and drop handlers.

use super::*;

/// Drop target for a string (app id, folder or page token):
/// `on_drop` is only called if the window is still alive. The closure only captures
/// the weak reference: the target belongs to the widget, no cycle.
pub(super) fn string_drop_target(
    this: &Rc<Organizer>,
    on_drop: impl Fn(&Rc<Organizer>, &str) -> bool + 'static,
) -> gtk::DropTarget {
    let target = gtk::DropTarget::new(glib::Type::STRING, gdk::DragAction::MOVE);
    let weak = Rc::downgrade(this);
    target.connect_drop(move |_, value, _, _| {
        let (Some(o), Ok(payload)) = (weak.upgrade(), value.get::<String>()) else {
            return false;
        };
        // The drag is over: an accepted drop rebuilds the grid itself,
        // a refused drop undoes hover-open (unfolded folders, changed
        // page) and catches up on the rebuild it delayed.
        let end = o.finish_drag();
        let accepted = on_drop(&o, &payload);
        if !accepted {
            o.revert_hover(&end);
            if end.rebuild_pending {
                o.rebuild();
            }
        }
        accepted
    });
    target
}

struct DragEnd {
    rebuild_pending: bool,
    expanded: Vec<(Uid, Uid)>,
    origin_page: Option<Uid>,
}

/// Page to show again at the end of a drag without a drop: the original one, if
/// hover-open changed it (and if one was known).
pub(super) fn page_to_restore(origin: Option<Uid>, current: Option<Uid>) -> Option<Uid> {
    origin.filter(|o| Some(*o) != current)
}

fn end_drag_of(weak: &Weak<Organizer>) {
    if let Some(o) = weak.upgrade() {
        o.end_drag();
    }
}

fn clear_dragging_later(weak: &Weak<Organizer>) {
    let weak = weak.clone();
    glib::timeout_add_local_once(std::time::Duration::from_millis(120), move || {
        if let Some(o) = weak.upgrade() {
            o.st.borrow_mut().dragging = false;
        }
    });
}

fn hover_now_ms() -> u64 {
    u64::try_from(glib::monotonic_time() / 1000).unwrap_or(0)
}

impl Organizer {
    /// The `dragging` flag keeps the mouse release that ends a drag from launching
    /// the app; it clears 120 ms after the drag ends.
    pub(super) fn connect_drag_lifecycle(
        self: &Rc<Self>,
        source: &gtk::DragSource,
        kind: DragKind,
    ) {
        let weak = Rc::downgrade(self);
        source.connect_drag_begin(move |_, drag| {
            if let Some(o) = weak.upgrade() {
                o.st.borrow_mut().dragging = true;
                o.begin_drag(drag, kind);
            }
        });
        // The end of the drag is not signaled here: a drop rebuilds the grid
        // and destroys the source first. The `gdk::Drag` always announces
        // its own (see `begin_drag`).
        let weak = Rc::downgrade(self);
        source.connect_drag_end(move |_, _, _| clear_dragging_later(&weak));
        let weak = Rc::downgrade(self);
        source.connect_drag_cancel(move |_, _, _| {
            clear_dragging_later(&weak);
            false
        });
    }

    fn begin_drag(self: &Rc<Self>, drag: &gdk::Drag, kind: DragKind) {
        let origin = self.current_page_uid();
        {
            let mut st = self.st.borrow_mut();
            st.drag = Some((drag.downgrade(), kind));
            st.drag_origin_page = origin;
        }
        self.start_autoscroll();
        let weak = Rc::downgrade(self);
        drag.connect_dnd_finished(move |_| end_drag_of(&weak));
        let weak = Rc::downgrade(self);
        drag.connect_cancel(move |_, _| end_drag_of(&weak));
    }

    pub(super) fn drag_in_progress(&self) -> bool {
        self.st
            .borrow()
            .drag
            .as_ref()
            .is_some_and(|(drag, _)| drag.upgrade().is_some())
    }

    fn drag_kind(&self) -> Option<DragKind> {
        self.st.borrow().drag.as_ref().map(|(_, kind)| *kind)
    }

    /// Marks the drag finished, whatever the cause (idempotent): stops
    /// auto-scroll and hover-open, leaves no
    /// GLib source alive. Returns what hover-open changed and what
    /// the caller undoes if the drag does not complete ([`Self::revert_hover`]),
    /// and whether a rebuild requested during the drag is pending.
    fn finish_drag(&self) -> DragEnd {
        let mut st = self.st.borrow_mut();
        st.drag = None;
        st.pointer = None;
        st.last_frame_us = None;
        if let Some(id) = st.tick.take() {
            id.remove();
        }
        if let Some(id) = st.hover_timer.take() {
            id.remove();
        }
        st.hover.cancel();
        DragEnd {
            rebuild_pending: std::mem::take(&mut st.rebuild_pending),
            expanded: std::mem::take(&mut st.auto_expanded),
            origin_page: st.drag_origin_page.take(),
        }
    }

    /// The drag dropped nothing (cancellation, release off target, refused
    /// drop): folds the folders hover unfolded and goes back to the
    /// original page if hover changed it.
    fn revert_hover(&self, end: &DragEnd) {
        for &(page, folder) in &end.expanded {
            self.set_folder_revealed(page, folder, false);
        }
        let current = self.current_page_uid();
        if let Some(back) = page_to_restore(end.origin_page, current) {
            let index = self.st.borrow().layout.page_index(back);
            if let Some(index) = index {
                self.show_page(index as u32);
            }
        }
    }

    /// End without a drop (cancellation, release off target): deferred
    /// rebuild if one was requested during the drag.
    fn end_drag(self: &Rc<Self>) {
        let end = self.finish_drag();
        self.revert_hover(&end);
        if end.rebuild_pending {
            self.rebuild();
        }
    }

    fn set_folder_revealed(&self, page: Uid, folder: Uid, open: bool) {
        let st = self.st.borrow();
        if let Some(ui) = st
            .folders_ui
            .iter()
            .find(|u| u.folder == folder && u.section.page == page)
        {
            ui.revealer.set_reveal_child(open);
            ui.arrow.set_icon_name(fold_icon(open));
        }
    }

    /// Hover controller of an element that can open: "enter" arms the
    /// delay, "leave" disarms it (see [`Self::hover_enter`]). Does nothing
    /// outside an organizer drag.
    pub(super) fn hover_controller(
        self: &Rc<Self>,
        target: HoverTarget,
    ) -> gtk::DropControllerMotion {
        let ctl = gtk::DropControllerMotion::new();
        let weak = Rc::downgrade(self);
        ctl.connect_enter(move |_, _, _| {
            if let Some(o) = weak.upgrade() {
                o.hover_enter(target);
            }
        });
        let weak = Rc::downgrade(self);
        ctl.connect_leave(move |_| {
            if let Some(o) = weak.upgrade() {
                o.hover_leave(target);
            }
        });
        ctl
    }

    /// The pointer enters `target`: a single one-shot timer
    /// is armed for the hover delay. It only exists during a drag.
    fn hover_enter(self: &Rc<Self>, target: HoverTarget) {
        if !self.drag_in_progress() {
            return;
        }
        let mut st = self.st.borrow_mut();
        if let Some(id) = st.hover_timer.take() {
            id.remove();
        }
        st.hover.enter(target, hover_now_ms());
        if st.hover.is_hovering() {
            let weak = Rc::downgrade(self);
            let id = glib::timeout_add_local_once(
                Duration::from_millis(dragview::HOVER_OPEN_MS),
                move || {
                    if let Some(o) = weak.upgrade() {
                        o.st.borrow_mut().hover_timer = None;
                        o.on_hover_due();
                    }
                },
            );
            st.hover_timer = Some(id);
        }
    }

    fn hover_leave(&self, target: HoverTarget) {
        let mut st = self.st.borrow_mut();
        st.hover.leave(target);
        if !st.hover.is_hovering() {
            if let Some(id) = st.hover_timer.take() {
                id.remove();
            }
        }
    }

    fn on_hover_due(self: &Rc<Self>) {
        // `drag_kind` alone would stay true if the `gdk::Drag` vanished without a signal.
        if !self.drag_in_progress() {
            return;
        }
        let Some(kind) = self.drag_kind() else { return };
        let action = {
            let mut st = self.st.borrow_mut();
            let Some(target) = st.hover.due(hover_now_ms()) else {
                return;
            };
            let collapsed = match target {
                HoverTarget::Folder(page, folder) => st
                    .layout
                    .page(page)
                    .and_then(|p| p.folders.iter().find(|f| f.uid == folder))
                    .is_some_and(|f| f.collapsed),
                HoverTarget::Page(_) => false,
            };
            dragview::hover_action(kind, target, self.current_page_uid(), collapsed)
        };
        match action {
            Some(HoverAction::ShowPage(page)) => {
                let index = self.st.borrow().layout.page_index(page);
                if let Some(index) = index {
                    self.show_page(index as u32);
                }
            }
            Some(HoverAction::Expand(page, folder)) => {
                self.set_folder_revealed(page, folder, true);
                self.st.borrow_mut().auto_expanded.push((page, folder));
            }
            None => {}
        }
    }

    pub(super) fn on_drag_motion(&self, x: f64, y: f64) {
        if self.drag_in_progress() {
            self.st.borrow_mut().pointer = Some((x, y));
        }
    }

    /// Hooks up the frame callback that scrolls the areas near which
    /// the pointer is. It only exists for the duration of the drag: `finish_drag`
    /// removes it, and it stops by itself if the drag vanished.
    fn start_autoscroll(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let id = self.window.add_tick_callback(move |_, clock| {
            let Some(o) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if !o.drag_in_progress() {
                // Already removed by `finish_drag`, or drag vanished without a signal:
                // in that case close it for real (delayed rebuild,
                // unfolded folders, page). The id is dropped without
                // removing it: the return value takes care of that.
                let vanished = o.st.borrow_mut().tick.take().is_some();
                if vanished {
                    o.end_drag();
                }
                return glib::ControlFlow::Break;
            }
            let now = clock.frame_time();
            let last = o.st.borrow_mut().last_frame_us.replace(now);
            // Capped: a late frame must not make the grid jump.
            let dt = last.map_or(0.0, |l| ((now - l) as f64 / 1e6).clamp(0.0, 0.05));
            o.autoscroll(dt);
            glib::ControlFlow::Continue
        });
        self.st.borrow_mut().tick = Some(id);
    }

    fn autoscroll(&self, dt: f64) {
        let (Some((x, y)), true) = (self.st.borrow().pointer, dt > 0.0) else {
            return;
        };
        let at = gtk::graphene::Point::new(x as f32, y as f32);
        let local = |w: &gtk::ScrolledWindow| {
            let p = self.window.compute_point(w, &at)?;
            Some((f64::from(p.x()), f64::from(p.y()), w.width(), w.height()))
        };
        let speed = |pos: f64, extent: i32| {
            dragview::edge_scroll_speed(
                pos,
                f64::from(extent),
                dragview::EDGE_ZONE,
                dragview::MAX_SCROLL_SPEED,
            )
        };
        let step = |adj: gtk::Adjustment, v: f64| {
            if v != 0.0 {
                let to = adj.value() + v * dt;
                adj.set_value(dragview::clamp_scroll(to, adj.upper(), adj.page_size()));
            }
        };
        let st = self.st.borrow();
        // Scrollable areas: page grid, rail (vertical), "Frequents"
        // (horizontal). The pointer must be within the width (resp. height)
        // of the area; beyond the top edge (title bar) the speed stays
        // maximal.
        let page = self
            .current_page_uid()
            .and_then(|uid| st.pages_ui.iter().find(|p| p.uid == uid));
        if let Some(page) = page {
            if let Some((px, py, w, h)) = local(&page.scroller) {
                if (0.0..=f64::from(w)).contains(&px) {
                    step(page.scroller.vadjustment(), speed(py, h));
                }
            }
        }
        if let Some((px, py, w, h)) = local(&self.rail) {
            if (0.0..=f64::from(w)).contains(&px) {
                step(self.rail.vadjustment(), speed(py, h));
            }
        }
        if let Some(freq) = &st.freq_scroller {
            if let Some((px, py, w, h)) = local(freq) {
                if (0.0..=f64::from(h)).contains(&py) && freq.is_mapped() {
                    step(freq.hadjustment(), speed(px, w));
                }
            }
        }
    }

    pub(super) fn move_app(
        self: &Rc<Self>,
        app_id: &str,
        dest: (Uid, Uid),
        before: Option<&str>,
    ) -> bool {
        {
            let mut st = self.st.borrow_mut();
            if app_id.is_empty() || !st.apps.contains_key(app_id) {
                return false;
            }
            let hint = st
                .drag_src
                .as_ref()
                .and_then(|(p, f, id)| (id == app_id).then_some((*p, *f)));
            st.layout.remove_app(hint, app_id);
            let Some(folder) = st.layout.folder_mut(dest.0, dest.1) else {
                return false;
            };
            folder.collapsed = false;
            if let Some(i) = folder.apps.iter().position(|a| a == app_id) {
                folder.apps.remove(i);
            }
            match before.and_then(|b| folder.apps.iter().position(|a| a == b)) {
                Some(i) => folder.apps.insert(i, app_id.to_string()),
                None => folder.apps.push(app_id.to_string()),
            }
            st.drag_src = None;
            layout::save(&st.layout);
        }
        self.rebuild();
        true
    }

    pub(super) fn drop_on_tile(
        self: &Rc<Self>,
        payload: &str,
        location: Option<(Uid, Uid)>,
        target_id: &str,
    ) -> bool {
        let Some(dest) = location else { return false };
        if payload == FOLDER_TOKEN || payload == target_id {
            return false;
        }
        self.move_app(payload, dest, Some(target_id))
    }

    pub(super) fn drop_on_folder(self: &Rc<Self>, payload: &str, page: Uid, folder: Uid) -> bool {
        if payload == FOLDER_TOKEN {
            return self.reorder_folder(page, folder);
        }
        self.move_app(payload, (page, folder), None)
    }

    pub(super) fn drop_on_page(self: &Rc<Self>, payload: &str, page: Uid) -> bool {
        if payload == FOLDER_TOKEN {
            return false;
        }
        let Some(dest) = self.folder_for_app_category(payload, page) else {
            return false;
        };
        self.move_app(payload, (page, dest), None)
    }

    pub(super) fn drop_on_rail_page(self: &Rc<Self>, payload: &str, page: Uid) -> bool {
        if let Some(src) = parse_page_payload(payload) {
            return self.reorder_page(src, page);
        }
        if payload == FOLDER_TOKEN {
            return self.move_folder_to_page(page);
        }
        let Some(dest) = self.folder_for_app_category(payload, page) else {
            return false;
        };
        self.move_app(payload, (page, dest), None)
    }

    pub(super) fn folder_for_app_category(&self, app_id: &str, page: Uid) -> Option<Uid> {
        let mut st = self.st.borrow_mut();
        let category = st.apps.get(app_id)?.category.clone();
        st.layout.folder_for_category(page, &category, true)
    }

    fn reorder_page(self: &Rc<Self>, src: Uid, dest: Uid) -> bool {
        {
            let mut st = self.st.borrow_mut();
            if !st.layout.reorder_page(src, dest) {
                return false;
            }
            layout::save(&st.layout);
        }
        self.rebuild();
        true
    }

    fn reorder_folder(self: &Rc<Self>, dest_page: Uid, dest_folder: Uid) -> bool {
        {
            let mut st = self.st.borrow_mut();
            let Some(src) = st.drag_folder.take() else {
                return false;
            };
            if !st.layout.reorder_folder(src, (dest_page, dest_folder)) {
                return false;
            }
            layout::save(&st.layout);
        }
        self.rebuild();
        true
    }

    fn move_folder_to_page(self: &Rc<Self>, dest_page: Uid) -> bool {
        {
            let mut st = self.st.borrow_mut();
            let Some(src) = st.drag_folder.take() else {
                return false;
            };
            if !st.layout.move_folder_to_page(src, dest_page) {
                return false;
            }
            layout::save(&st.layout);
        }
        self.rebuild();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_abandoned_drag_returns_to_the_page_it_started_on() {
        assert_eq!(page_to_restore(Some(1), Some(2)), Some(1));
        assert_eq!(page_to_restore(Some(1), Some(1)), None);
        assert_eq!(page_to_restore(None, Some(2)), None);
        assert_eq!(page_to_restore(Some(1), None), Some(1));
    }
}
