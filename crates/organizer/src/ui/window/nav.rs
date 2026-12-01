//! Keyboard navigation across the tile grid and the side rail.

use super::*;

fn tile_bounds<'a>(
    t: &'a TileRef,
    root: &gtk::Window,
) -> Option<(&'a gtk::Widget, gtk::graphene::Rect)> {
    if !t.child.is_mapped() {
        return None;
    }
    Some((&t.child, t.child.compute_bounds(root)?))
}

pub(super) fn is_menu_key(keyval: gdk::Key, state: gdk::ModifierType) -> bool {
    keyval == gdk::Key::Menu
        || (keyval == gdk::Key::F10 && state.contains(gdk::ModifierType::SHIFT_MASK))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Dir {
    Up,
    Down,
    Left,
    Right,
}

impl Organizer {
    pub(super) fn focus_first_tile(&self) -> bool {
        let st = self.st.borrow();
        match st.tiles.iter().find(|t| t.child.is_mapped()) {
            Some(tile) => tile.child.grab_focus(),
            None => false,
        }
    }

    /// Enter / Space on the focused tile (or pill) launches it; the
    /// Menu / Shift+F10 key opens its context menu. Does nothing if focus is
    /// elsewhere (search, rail, menu, folder header button).
    pub(super) fn tile_key(
        self: &Rc<Self>,
        keyval: gdk::Key,
        state: gdk::ModifierType,
    ) -> glib::Propagation {
        let launch = matches!(
            keyval,
            gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::space
        );
        if !launch && !is_menu_key(keyval, state) {
            return glib::Propagation::Proceed;
        }
        let Some(focus) = gtk::prelude::GtkWindowExt::focus(&self.window) else {
            return glib::Propagation::Proceed;
        };
        let found = {
            let st = self.st.borrow();
            st.tiles
                .iter()
                .find(|t| t.child == focus)
                .map(|t| (t.app_id.clone(), t.location))
        };
        let Some((app_id, location)) = found else {
            return glib::Propagation::Proceed;
        };
        if launch {
            self.maybe_launch(&app_id);
            return glib::Propagation::Stop;
        }
        // The menu anchors on the tile body (the content of the `FlowBoxChild`),
        // centered.
        let anchor = focus
            .downcast_ref::<gtk::FlowBoxChild>()
            .and_then(|c| c.child())
            .unwrap_or_else(|| focus.clone());
        if let Some(anchor) = anchor.downcast_ref::<gtk::Box>() {
            self.tile_menu(
                anchor,
                &app_id,
                location,
                f64::from(anchor.width() / 2),
                f64::from(anchor.height() / 2),
            );
        }
        glib::Propagation::Stop
    }

    /// Arrows: moves focus from tile to tile by their position on
    /// screen, including from one folder to the next (native `FlowBox`
    /// navigation stops at each grid's edge and does not follow focus
    /// given programmatically). Up from the first row: the search.
    pub(super) fn grid_nav(self: &Rc<Self>, dir: Dir) -> glib::Propagation {
        let Some(focus) = gtk::prelude::GtkWindowExt::focus(&self.window) else {
            return glib::Propagation::Proceed;
        };
        // An open menu (anchored on a rail row or a tile) keeps its
        // arrows: otherwise → from a page menu would pass for a →
        // from the rail and steal focus from the menu.
        if focus.ancestor(gtk::Popover::static_type()).is_some() {
            return glib::Propagation::Proceed;
        }
        if focus.is_ancestor(&self.rail) {
            return self.rail_nav(dir, &focus);
        }
        let root: &gtk::Window = self.window.upcast_ref();
        let st = self.st.borrow();
        let Some(at) = st
            .tiles
            .iter()
            .position(|t| t.child.is_mapped() && t.child == focus)
        else {
            return glib::Propagation::Proceed;
        };
        let bounds = |t| tile_bounds(t, root);
        let Some((_, me)) = bounds(&st.tiles[at]) else {
            return glib::Propagation::Proceed;
        };
        let me = &me;
        // `tiles` is in reading order (page, section, folder, rank):
        // only neighboring rows matter, so positions are read
        // only for the current row and the two adjacent ones (a few dozen
        // tiles) instead of all 180, on every key. `ahead` goes down to the
        // end of the next row, `behind` goes up to the start of the
        // previous one.
        let eps = 1.0;
        let mut ahead = Vec::new();
        let mut next_row: Option<f32> = None;
        for (c, r) in st.tiles[at + 1..].iter().filter_map(bounds) {
            let y = r.y();
            if y > me.y() + eps {
                let row = *next_row.get_or_insert(y);
                if y > row + eps {
                    break;
                }
            }
            ahead.push((c, r));
        }
        let mut behind = Vec::new();
        let mut prev_row: Option<f32> = None;
        for (c, r) in st.tiles[..at].iter().rev().filter_map(bounds) {
            let y = r.y();
            if y < me.y() - eps {
                let row = *prev_row.get_or_insert(y);
                if y < row - eps {
                    break;
                }
            }
            behind.push((c, r));
        }
        let shown: Vec<(&gtk::Widget, gtk::graphene::Rect)> = behind
            .into_iter()
            .rev()
            .chain(std::iter::once((&st.tiles[at].child, *me)))
            .chain(ahead)
            .collect();
        let centre = |r: &gtk::graphene::Rect| r.x() + r.width() / 2.0;
        let same_row = |r: &gtk::graphene::Rect| (r.y() - me.y()).abs() < eps;
        let nearest_column = |rows: &[&(&gtk::Widget, gtk::graphene::Rect)]| {
            rows.iter()
                .min_by(|a, b| {
                    let da = (centre(&a.1) - centre(me)).abs();
                    let db = (centre(&b.1) - centre(me)).abs();
                    da.total_cmp(&db)
                })
                .map(|t| t.0.clone())
        };
        // Tiles of the nearest row above / below.
        let adjacent_row = |below: bool| -> Vec<&(&gtk::Widget, gtk::graphene::Rect)> {
            let candidates = shown.iter().filter(|(_, r)| {
                if below {
                    r.y() > me.y() + eps
                } else {
                    r.y() < me.y() - eps
                }
            });
            let row_y = candidates.clone().map(|(_, r)| r.y()).reduce(if below {
                f32::min
            } else {
                f32::max
            });
            match row_y {
                Some(y) => candidates
                    .filter(|(_, r)| (r.y() - y).abs() < eps)
                    .collect(),
                None => Vec::new(),
            }
        };

        let target = match dir {
            Dir::Down => nearest_column(&adjacent_row(true)),
            Dir::Up => nearest_column(&adjacent_row(false)),
            Dir::Right => {
                let in_row = shown
                    .iter()
                    .filter(|(_, r)| same_row(r) && r.x() > me.x() + eps)
                    .min_by(|a, b| a.1.x().total_cmp(&b.1.x()))
                    .map(|t| t.0.clone());
                in_row.or_else(|| {
                    // End of row: start of the next one.
                    adjacent_row(true)
                        .into_iter()
                        .min_by(|a, b| a.1.x().total_cmp(&b.1.x()))
                        .map(|t| t.0.clone())
                })
            }
            // Start of row: no target here, go to the rail below.
            Dir::Left => shown
                .iter()
                .filter(|(_, r)| same_row(r) && r.x() < me.x() - eps)
                .max_by(|a, b| a.1.x().total_cmp(&b.1.x()))
                .map(|t| t.0.clone()),
        };
        drop(st);
        match target {
            Some(tile) => {
                tile.grab_focus();
                glib::Propagation::Stop
            }
            None if dir == Dir::Up => {
                self.search.grab_focus();
                glib::Propagation::Stop
            }
            // First column: go back to the rail, on the shown page.
            None if dir == Dir::Left => {
                self.focus_rail();
                glib::Propagation::Stop
            }
            // Bottom of the page: leave the usual scrolling.
            None => glib::Propagation::Proceed,
        }
    }

    /// Arrows while focus is in the rail: Up / Down move from one
    /// item to the next (native list navigation); Right enters the
    /// grid; Up from the first item goes up to the search.
    fn rail_nav(&self, dir: Dir, focus: &gtk::Widget) -> glib::Propagation {
        match dir {
            Dir::Right if self.focus_first_tile() => glib::Propagation::Stop,
            Dir::Up
                if self
                    .pages_list
                    .row_at_index(0)
                    .is_some_and(|row| row.upcast_ref::<gtk::Widget>() == focus) =>
            {
                self.search.grab_focus();
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    }

    pub(super) fn focus_rail(&self) {
        let index = self
            .current_page_uid()
            .and_then(|uid| self.st.borrow().layout.page_index(uid));
        let row = index.and_then(|i| self.pages_list.row_at_index(i as i32));
        if let Some(row) = row {
            row.grab_focus();
        }
    }
}
