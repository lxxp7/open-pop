//! Window lifecycle: dismissal, teardown, popover tracking and config accessors.

use super::*;

/// Returns the free pages of the glibc heap to the system: without it a close did not
/// lower the RSS (measured: -6 to -9 MB per close with `malloc_trim`).
fn trim_heap() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        extern "C" {
            fn malloc_trim(pad: usize) -> i32;
        }
        // SAFETY: `malloc_trim` has no precondition; it only touches
        // pages the allocator already freed.
        unsafe {
            malloc_trim(0);
        }
    }
}

/// Takes the window out of the [`WINDOWS`] registry and cuts what would outlive it.
/// No effect if it is no longer there (multiple calls) or if the registry is
/// already destroyed (process end).
pub(super) fn release(w: &gtk::ApplicationWindow) {
    // The reference is taken out of the registry BEFORE being dropped: the `Drop` of
    // `Organizer` must not run while the `RefCell` is borrowed.
    let removed = WINDOWS
        .try_with(|list| {
            let mut list = list.borrow_mut();
            let idx = list.iter().position(|o| o.window == *w);
            idx.map(|i| list.remove(i))
        })
        .ok()
        .flatten();
    if let Some(organizer) = removed {
        organizer.teardown();
    }
}

pub fn dismiss_all() {
    let all: Vec<Rc<Organizer>> = WINDOWS.with(|list| list.borrow().clone());
    for organizer in all {
        organizer.dismiss();
    }
}

pub(super) fn origin_expires(closed: u64, latest: u64) -> bool {
    closed == latest
}

impl Organizer {
    fn teardown(&self) {
        let mut st = self.st.borrow_mut();
        if let Some((monitor, handler)) = st.monitor.take() {
            monitor.disconnect(handler);
        }
        if let Some(id) = st.icon_timer.take() {
            id.remove();
        }
        if let Some(id) = st.rescan_timer.take() {
            id.remove();
        }
        if let Some(id) = st.tick.take() {
            id.remove();
        }
        if let Some(id) = st.hover_timer.take() {
            id.remove();
        }
        st.tiles.clear();
        st.folders_ui.clear();
        st.frequents_ui = None;
        st.freq_scroller = None;
        st.pages_ui.clear();
        st.apps.clear();
    }

    /// We destroy instead of hiding: a Wayland compositor only places a
    /// window on its first appearance, so a window merely
    /// shown again would stay where it was. The grid is therefore rebuilt
    /// on every open (~70 ms measured to render, resident process).
    ///
    /// `destroy()` alone is not enough: GTK only emits "destroy" when the
    /// last reference is released, and the [`WINDOWS`] registry holds
    /// one. Without an explicit [`release`] every open left a
    /// window (and its 180 tiles) alive, ~6 MB lost per open.
    ///
    /// Destruction is deferred by [`DESTROY_DELAY_MS`] after
    /// hiding: with Cairo rendering (`wl_shm` buffers) GDK only frees a
    /// buffer on the compositor's `release` event; destroying the surface
    /// while still displayed left ~6 MB of buffers per open (3 MB with this
    /// delay, measured), never returned. Once the window is destroyed, the heap is
    /// returned to the system ([`trim_heap`]).
    pub fn dismiss(&self) {
        if self.dismissed.replace(true) {
            return;
        }
        let app = self.window.application();
        // Inputs and confirmations that modify the grid: cancelled with it.
        // (System command confirmations outlive it.)
        dialogs::close_bound_to(self.window.upcast_ref());
        self.window.set_visible(false);
        let window = self.window.clone();
        glib::timeout_add_local_once(Duration::from_millis(DESTROY_DELAY_MS), move || {
            window.destroy();
            release(&window);
            glib::timeout_add_local_once(Duration::from_millis(TRIM_DELAY_MS), trim_heap);
        });
        // Applet mode: the idle shutdown runs from the close, whatever
        // the cause (Escape, click elsewhere, app launch), and
        // not only on the second press of the Super key.
        if self.applet {
            if let Some(app) = app {
                self.ctx.schedule_idle_quit(&app);
            }
        }
    }

    /// Shows a context menu, closing the one that was open. The menu
    /// does not auto-close (see `new`): the window closes it
    /// (press elsewhere, Escape, focus loss). Keyboard focus goes to its
    /// first item, as with a grabbing popover.
    pub(super) fn show_menu(&self, pop: &gtk::Popover) {
        self.close_menu();
        pop.set_autohide(false);
        *self.menu.borrow_mut() = Some(pop.downgrade());
        pop.popup();
        let mut item = pop.child().and_then(|c| c.first_child());
        while let Some(w) = item {
            if w.is::<gtk::Button>() {
                w.grab_focus();
                break;
            }
            item = w.next_sibling();
        }
    }

    pub(super) fn close_menu(&self) -> bool {
        let open = self.menu.borrow_mut().take().and_then(|w| w.upgrade());
        match open {
            Some(pop) if pop.is_visible() => {
                pop.popdown();
                true
            }
            _ => false,
        }
    }

    pub(super) fn hide_if_unfocused(&self) {
        if !self.st.borrow().cfg.close_on_unfocus {
            return;
        }
        // An app dialog (settings, command output…) or the
        // window has focus: dialogs are not in `app.windows()`.
        if gtk::Window::list_toplevels().iter().any(|w| {
            w.downcast_ref::<gtk::Window>()
                .is_some_and(|w| w.is_active())
        }) {
            return;
        }
        self.dismiss();
    }

    pub fn config(&self) -> Config {
        self.st.borrow().cfg.clone()
    }

    pub fn ctx(&self) -> &Rc<AppCtx> {
        &self.ctx
    }

    pub fn set_cfg<F: FnOnce(&mut Config)>(self: &Rc<Self>, rebuild: bool, f: F) {
        {
            let mut st = self.st.borrow_mut();
            f(&mut st.cfg);
            st.cfg.save();
        }
        if rebuild {
            self.rebuild();
        }
    }

    pub fn set_icon_size(self: &Rc<Self>, size: i32) {
        let mut st = self.st.borrow_mut();
        st.cfg.icon_size = size;
        if let Some(id) = st.icon_timer.take() {
            id.remove();
        }
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(std::time::Duration::from_millis(250), move || {
            if let Some(o) = weak.upgrade() {
                o.st.borrow_mut().icon_timer = None;
                let cfg = o.st.borrow().cfg.clone();
                cfg.save();
                o.rebuild();
            }
        });
        st.icon_timer = Some(id);
    }

    pub fn hidden_apps(&self) -> Vec<(String, String)> {
        let st = self.st.borrow();
        let mut out: Vec<(String, String)> = st
            .hidden
            .iter()
            .filter_map(|id| st.apps.get(id).map(|e| (id.clone(), e.name.clone())))
            .collect();
        out.sort_by_key(|(_, name)| name.to_lowercase());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_latest_menu_clears_the_origin() {
        assert!(origin_expires(3, 3));
        // A second menu opened since: the first one's idle touches nothing.
        assert!(!origin_expires(3, 4));
    }
}
