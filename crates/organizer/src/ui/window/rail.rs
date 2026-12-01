//! Side rail: page and folder rows, selection and focus restoration.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RailFocus {
    Page(Uid),
    Folder(usize),
    AddPage,
}

fn clamp_focus_index(wanted: usize, len: usize) -> Option<usize> {
    len.checked_sub(1).map(|last| wanted.min(last))
}

pub(super) fn page_label(name: &str, idx: usize) -> String {
    if name.is_empty() {
        format!("Page {}", idx + 1)
    } else {
        name.to_string()
    }
}

pub(super) fn page_name(uid: Uid) -> String {
    format!("p{uid}")
}

pub(super) fn rail_title() -> gtk::Label {
    let title = gtk::Label::new(None);
    title.set_xalign(0.0);
    title.add_css_class("rail-title");
    title
}

pub(super) fn rail_list(mode: gtk::SelectionMode) -> gtk::ListBox {
    let list = gtk::ListBox::new();
    list.add_css_class("rail-list");
    list.set_selection_mode(mode);
    list
}

/// Content of a rail row: dot, name, app count. `name_class`
/// stays set on the name (`page-tab`, for the stylesheets).
fn rail_row_content(name: &str, count: usize, name_class: Option<&str>) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    dot.add_css_class("rail-dot");
    dot.set_valign(gtk::Align::Center);
    let label = gtk::Label::new(Some(name));
    label.set_xalign(0.0);
    label.set_hexpand(true);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    if let Some(class) = name_class {
        label.add_css_class(class);
    }
    let count = gtk::Label::new(Some(&count.to_string()));
    count.add_css_class("rail-count");
    row.append(&dot);
    row.append(&label);
    row.append(&count);
    row
}

impl Organizer {
    /// Rail item that holds focus (directly, or through a popover
    /// anchored on it: a page menu), or `None` if focus is elsewhere.
    pub(super) fn rail_focus(&self) -> Option<RailFocus> {
        let mut widget = gtk::prelude::GtkWindowExt::focus(&self.window);
        while let Some(w) = widget {
            if w == *self.add_page_row.upcast_ref::<gtk::Widget>() {
                return Some(RailFocus::AddPage);
            }
            if let Some(row) = w.downcast_ref::<gtk::ListBoxRow>() {
                let parent = row.parent();
                let index = usize::try_from(row.index()).ok()?;
                if parent.as_ref() == Some(self.pages_list.upcast_ref()) {
                    let uid = self.st.borrow().layout.pages.get(index)?.uid;
                    return Some(RailFocus::Page(uid));
                }
                if parent.as_ref() == Some(self.folders_list.upcast_ref()) {
                    return Some(RailFocus::Folder(index));
                }
            }
            widget = w.parent();
        }
        None
    }

    /// Gives focus back to the rail item remembered by `rail_focus()` (or to
    /// the shown page's item if its own disappeared).
    pub(super) fn restore_rail_focus(&self, focus: RailFocus) {
        match focus {
            RailFocus::Page(uid) => {
                let index = self.st.borrow().layout.page_index(uid);
                match index.and_then(|i| self.pages_list.row_at_index(i as i32)) {
                    Some(row) => {
                        row.grab_focus();
                    }
                    None => self.focus_rail(),
                }
            }
            RailFocus::Folder(wanted) => {
                let len = self.folders_list.observe_children().n_items() as usize;
                match clamp_focus_index(wanted, len)
                    .and_then(|i| self.folders_list.row_at_index(i as i32))
                {
                    Some(row) => {
                        row.grab_focus();
                    }
                    None => self.focus_rail(),
                }
            }
            RailFocus::AddPage => {
                self.add_page_row.grab_focus();
            }
        }
    }

    pub(super) fn current_page_uid(&self) -> Option<Uid> {
        self.stack
            .visible_child_name()?
            .strip_prefix('p')?
            .parse()
            .ok()
    }

    pub(super) fn show_page(&self, index: u32) {
        if let Some(row) = self.pages_list.row_at_index(index as i32) {
            self.pages_list.select_row(Some(&row));
        }
    }

    pub(super) fn on_page_selected(self: &Rc<Self>, index: i32) {
        if self.rebuilding.get() {
            return;
        }
        let uid = usize::try_from(index)
            .ok()
            .and_then(|i| self.st.borrow().layout.pages.get(i).map(|p| p.uid));
        let Some(uid) = uid else { return };
        self.stack.set_visible_child_name(&page_name(uid));
        self.refresh_folder_rail();
    }

    /// Rail item for a page: dot, name, app count. Right click
    /// = page menu, drag = change its place, dropping an app or a
    /// folder on it = file it there.
    pub(super) fn build_page_row(self: &Rc<Self>, page: Uid, idx: usize) -> gtk::ListBoxRow {
        let (name, count) = {
            let st = self.st.borrow();
            match st.layout.page(page) {
                Some(p) => (
                    p.name.clone(),
                    p.folders.iter().map(|f| st.visible_apps(f)).sum(),
                ),
                None => (String::new(), 0),
            }
        };
        let row = gtk::ListBoxRow::new();
        row.add_css_class("rail-item");
        row.set_child(Some(&rail_row_content(
            &page_label(&name, idx),
            count,
            Some("page-tab"),
        )));

        let gesture = gtk::GestureClick::new();
        gesture.set_button(3);
        let weak = Rc::downgrade(self);
        // Weak: the row owns the gesture, which owns this closure.
        let anchor = row.downgrade();
        gesture.connect_pressed(move |_, _, _, _| {
            if let (Some(o), Some(anchor)) = (weak.upgrade(), anchor.upgrade()) {
                o.tab_menu(&anchor, page);
            }
        });
        row.add_controller(gesture);

        // Menu key / Shift+F10: the same menu from the keyboard.
        let keyc = gtk::EventControllerKey::new();
        let weak = Rc::downgrade(self);
        let anchor = row.downgrade();
        keyc.connect_key_pressed(move |_, keyval, _, state| {
            match (is_menu_key(keyval, state), weak.upgrade(), anchor.upgrade()) {
                (true, Some(o), Some(anchor)) => {
                    o.tab_menu(&anchor, page);
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        row.add_controller(keyc);

        row.add_controller(string_drop_target(self, move |o, payload| {
            o.drop_on_rail_page(payload, page)
        }));
        row.add_controller(self.hover_controller(HoverTarget::Page(page)));

        let drag = gtk::DragSource::new();
        drag.set_actions(gdk::DragAction::MOVE);
        drag.connect_prepare(move |_, _, _| {
            Some(gdk::ContentProvider::for_value(
                &page_payload(page).to_value(),
            ))
        });
        self.connect_drag_lifecycle(&drag, DragKind::Page);
        row.add_controller(drag);
        row
    }

    pub(super) fn refresh_folder_rail(self: &Rc<Self>) {
        self.folders_list.remove_all();
        let Some(page) = self.current_page_uid() else {
            return;
        };
        let rows: Vec<(Uid, String, usize)> = {
            let st = self.st.borrow();
            st.layout
                .page(page)
                .map(|p| {
                    p.folders
                        .iter()
                        .map(|f| (f.uid, f.name.clone(), st.visible_apps(f)))
                        .collect()
                })
                .unwrap_or_default()
        };
        self.folders_title.set_visible(!rows.is_empty());
        self.folders_list.set_visible(!rows.is_empty());
        for (folder, name, count) in rows {
            let row = gtk::ListBoxRow::new();
            row.add_css_class("rail-item");
            row.set_child(Some(&rail_row_content(&name, count, None)));
            row.add_controller(string_drop_target(self, move |o, payload| {
                o.drop_on_folder(payload, page, folder)
            }));
            row.add_controller(self.hover_controller(HoverTarget::Folder(page, folder)));
            self.folders_list.append(&row);
        }
    }

    /// Anchors the shown page on the folder at index `index`: its header
    /// scrolls to the top of the visible area (as far as scrolling allows).
    pub(super) fn scroll_to_folder(&self, index: i32) {
        let st = self.st.borrow();
        let Some(page) = self.current_page_uid() else {
            return;
        };
        let folder = usize::try_from(index)
            .ok()
            .and_then(|i| st.layout.page(page)?.folders.get(i).map(|f| f.uid));
        let target = folder.and_then(|folder| {
            let ui = st
                .folders_ui
                .iter()
                .find(|u| u.folder == folder && u.section.page == page)?;
            let page_ui = st.pages_ui.iter().find(|p| p.uid == page)?;
            let y = ui
                .section
                .outer
                .compute_point(&page_ui.content, &gtk::graphene::Point::zero())?
                .y();
            Some((page_ui.scroller.vadjustment(), f64::from(y)))
        });
        if let Some((adjustment, y)) = target {
            adjustment.set_value(y - f64::from(PAGE_MARGIN_TOP));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_index_is_kept_or_clamped() {
        assert_eq!(clamp_focus_index(2, 5), Some(2));
        assert_eq!(clamp_focus_index(4, 3), Some(2));
        assert_eq!(clamp_focus_index(0, 0), None);
    }
}
