//! Page grid: pages, the "Frequents" strip, folders and app tiles.

use super::*;

/// Title of a grid block (folder, "Frequents"): in capitals, as
/// in the mockup. `text-transform` does not exist in GTK 4.14 CSS.
fn group_title(text: &str) -> gtk::Label {
    // A name that is too long is cut (and followed by "…") instead of pushing the
    // counter and button out of the field; the tooltip gives the full name.
    // The cut is done here and not by `set_ellipsize`: with the CSS letter
    // spacing, GTK 4.14 / Pango truncate even short names ("DAI…")
    // because spacing is not counted in the requested width.
    let upper = text.to_uppercase();
    let title = gtk::Label::new(Some(&truncate_title(&upper, GROUP_TITLE_MAX_CHARS)));
    title.set_xalign(0.0);
    if upper.chars().count() > GROUP_TITLE_MAX_CHARS {
        title.set_tooltip_text(Some(text));
    }
    title.add_css_class("section-title");
    title.add_css_class("group-title");
    title
}

/// `text` limited to `max` characters: beyond that, the first `max - 1` followed by
/// "…" (trailing spaces removed before the ellipsis).
fn truncate_title(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let head: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", head.trim_end())
}

fn group_line() -> gtk::Separator {
    let line = gtk::Separator::new(gtk::Orientation::Horizontal);
    line.add_css_class("group-line");
    line.set_hexpand(true);
    line.set_valign(gtk::Align::Center);
    line
}

/// The vertical wheel scrolls a horizontal row when it overflows;
/// otherwise the event stays with the page, which scrolls vertically.
fn wheel_scrolls_sideways(scroller: &gtk::ScrolledWindow) {
    let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    // Weak: the scroller owns the controller.
    let target = scroller.downgrade();
    wheel.connect_scroll(move |_, _, dy| {
        let Some(scroller) = target.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let adjustment = scroller.hadjustment();
        let room = adjustment.upper() - adjustment.page_size();
        if room <= 0.5 {
            return glib::Propagation::Proceed;
        }
        let step = adjustment.step_increment().max(30.0);
        adjustment.set_value((adjustment.value() + dy * step).clamp(0.0, room));
        glib::Propagation::Stop
    });
    scroller.add_controller(wheel);
}

pub(super) fn fold_icon(open: bool) -> &'static str {
    if open {
        "pan-down-symbolic"
    } else {
        "pan-end-symbolic"
    }
}

/// Scroller whose value is set before the first layout: the
/// `Viewport` keeps it (clamped to the content) instead of restarting from zero, which
/// is what a `set_value` on not-yet-measured content does.
fn adjustment_at(value: f64) -> gtk::Adjustment {
    gtk::Adjustment::new(value, 0.0, value + 1.0, 1.0, 1.0, 0.0)
}

impl Organizer {
    pub(super) fn build_page(self: &Rc<Self>, page: Uid, is_first: bool) -> PageUi {
        let content = gtk::Box::new(gtk::Orientation::Vertical, 10);
        content.set_vexpand(true);
        content.set_margin_top(PAGE_MARGIN_TOP);
        content.set_margin_bottom(20);
        content.set_margin_start(16);
        content.set_margin_end(16);

        if is_first && self.st.borrow().cfg.show_frequents {
            if let Some(freq) = self.build_frequents(page) {
                content.append(&freq);
            }
        }

        let folders: Vec<Uid> = self
            .st
            .borrow()
            .layout
            .page(page)
            .map(|p| p.folders.iter().map(|f| f.uid).collect())
            .unwrap_or_default();
        for folder in folders {
            content.append(&self.build_folder(page, folder));
        }

        let add_folder = gtk::Button::with_label("＋ New folder");
        add_folder.set_has_frame(false);
        add_folder.set_halign(gtk::Align::Start);
        add_folder.add_css_class("dim-label");
        let weak = Rc::downgrade(self);
        add_folder.connect_clicked(move |_| {
            if let Some(o) = weak.upgrade() {
                o.add_folder(page);
            }
        });
        content.append(&add_folder);

        let filler = gtk::Box::new(gtk::Orientation::Vertical, 0);
        filler.set_vexpand(true);
        content.append(&filler);

        content.add_controller(string_drop_target(self, move |o, payload| {
            o.drop_on_page(payload, page)
        }));

        let scroller = gtk::ScrolledWindow::new();
        scroller.set_hexpand(true);
        scroller.set_vexpand(true);
        let kept = self.st.borrow().memo.page_scroll.get(&page).copied();
        if let Some(value) = kept {
            scroller.set_vadjustment(Some(&adjustment_at(value)));
        }
        scroller.set_child(Some(&content));
        PageUi {
            uid: page,
            scroller,
            content,
        }
    }

    fn new_flowbox(cfg: &Config) -> gtk::FlowBox {
        let flow = gtk::FlowBox::new();
        flow.set_valign(gtk::Align::Start);
        flow.set_max_children_per_line(cfg.max_columns.max(1) as u32);
        flow.set_min_children_per_line(2);
        flow.set_homogeneous(true);
        flow.set_selection_mode(gtk::SelectionMode::None);
        flow.set_row_spacing(cfg.grid_spacing);
        flow.set_column_spacing(cfg.grid_spacing);
        flow
    }

    fn build_frequents(self: &Rc<Self>, page: Uid) -> Option<gtk::Box> {
        let ids: Vec<String> = {
            let st = self.st.borrow();
            let mut top: Vec<(&String, &i64)> = st.usage.iter().collect();
            top.sort_by(|a, b| b.1.cmp(a.1));
            top.into_iter()
                .map(|(id, _)| id.clone())
                .filter(|id| st.apps.contains_key(id) && !st.hidden.contains(id))
                .take(st.cfg.frequents_count)
                .collect()
        };
        if ids.is_empty() {
            return None;
        }
        let outer = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        head.append(&group_title("Frequent"));
        head.append(&group_line());
        outer.append(&head);

        let strip = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        // Margin: a pill's focus outline overflows by 3 px.
        strip.set_margin_top(3);
        strip.set_margin_bottom(3);
        strip.set_margin_start(3);
        strip.set_margin_end(3);
        let mut children = Vec::new();
        for id in ids {
            if let Some((chip, name_lower)) = self.make_tile(&id, page, None) {
                strip.append(&chip);
                children.push((name_lower, chip));
            }
        }
        // Explicit view at natural size: with the minimum size (the default
        // view) names get truncated instead of scrolling.
        let view = gtk::Viewport::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
        view.set_hscroll_policy(gtk::ScrollablePolicy::Natural);
        view.set_child(Some(&strip));
        let scroller = gtk::ScrolledWindow::new();
        // Class: the "transparent" theme removes the veil there (see theme.rs).
        scroller.add_css_class("freq-scroll");
        scroller.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Never);
        scroller.set_propagate_natural_height(true);
        let kept = self.st.borrow().memo.freq_scroll;
        if kept > 0.0 {
            scroller.set_hadjustment(Some(&adjustment_at(kept)));
        }
        scroller.set_child(Some(&view));
        wheel_scrolls_sideways(&scroller);
        outer.append(&scroller);

        {
            let mut st = self.st.borrow_mut();
            st.freq_scroller = Some(scroller);
            st.frequents_ui = Some(Section {
                page,
                outer: outer.clone(),
                children,
            });
        }
        Some(outer)
    }

    fn build_folder(self: &Rc<Self>, page: Uid, folder: Uid) -> gtk::Box {
        let (name, collapsed, apps) = {
            let st = self.st.borrow();
            match st
                .layout
                .page(page)
                .and_then(|p| p.folders.iter().find(|f| f.uid == folder))
            {
                Some(f) => (f.name.clone(), f.collapsed, f.apps.clone()),
                None => (String::new(), false, Vec::new()),
            }
        };

        let outer = gtk::Box::new(gtk::Orientation::Vertical, 2);
        outer.set_margin_top(6);
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let arrow = gtk::Button::from_icon_name(fold_icon(!collapsed));
        arrow.set_has_frame(false);
        arrow.add_css_class("fold-btn");
        let name_lbl = group_title(&name);
        // Plain button and menu created on demand: a grabbing `MenuButton`
        // would absorb the next right click, and its popover used to be built for
        // every folder in advance.
        let menu_btn = gtk::Button::from_icon_name("view-more-symbolic");
        menu_btn.set_has_frame(false);
        menu_btn.add_css_class("fold-btn");
        let weak = Rc::downgrade(self);
        menu_btn.connect_clicked(move |btn| {
            if let Some(o) = weak.upgrade() {
                o.folder_menu(btn, page, folder);
            }
        });
        header.append(&arrow);
        header.append(&name_lbl);

        let flow = Self::new_flowbox(&self.st.borrow().cfg);
        let mut children = Vec::new();
        for app_id in &apps {
            if self.st.borrow().hidden.contains(app_id) {
                continue;
            }
            if let Some((child, name_lower)) = self.make_tile(app_id, page, Some(folder)) {
                flow.append(&child);
                children.push((name_lower, child));
            }
        }
        let count = gtk::Label::new(Some(&children.len().to_string()));
        count.add_css_class("group-count");
        header.append(&count);
        header.append(&group_line());
        header.append(&menu_btn);
        outer.append(&header);

        let rev = gtk::Revealer::new();
        rev.set_transition_type(gtk::RevealerTransitionType::SlideDown);
        rev.set_transition_duration(140);
        rev.set_reveal_child(!collapsed);
        rev.set_child(Some(&flow));
        outer.append(&rev);

        let weak = Rc::downgrade(self);
        // Weak: the arrow owns this closure, and the revealer owns
        // all the folder's tiles.
        let rev_toggle = rev.downgrade();
        arrow.connect_clicked(move |arrow| {
            let Some(rev_toggle) = rev_toggle.upgrade() else {
                return;
            };
            let now = !rev_toggle.reveals_child();
            rev_toggle.set_reveal_child(now);
            arrow.set_icon_name(fold_icon(now));
            if let Some(o) = weak.upgrade() {
                let mut st = o.st.borrow_mut();
                if let Some(f) = st.layout.folder_mut(page, folder) {
                    f.collapsed = !now;
                }
                layout::save(&st.layout);
            }
        });

        let targets: [gtk::Widget; 2] = [header.clone().upcast(), flow.clone().upcast()];
        for widget in targets {
            widget.add_controller(string_drop_target(self, move |o, payload| {
                o.drop_on_folder(payload, page, folder)
            }));
        }

        header.add_controller(self.hover_controller(HoverTarget::Folder(page, folder)));

        let hdrag = gtk::DragSource::new();
        hdrag.set_actions(gdk::DragAction::MOVE);
        let weak = Rc::downgrade(self);
        hdrag.connect_prepare(move |_, _, _| {
            let o = weak.upgrade()?;
            o.st.borrow_mut().drag_folder = Some((page, folder));
            Some(gdk::ContentProvider::for_value(&FOLDER_TOKEN.to_value()))
        });
        self.connect_drag_lifecycle(&hdrag, DragKind::Folder);
        header.add_controller(hdrag);

        self.st.borrow_mut().folders_ui.push(FolderUi {
            folder,
            arrow,
            revealer: rev,
            section: Section {
                page,
                outer: outer.clone(),
                children,
            },
        });
        outer
    }

    /// App tile: returns the widget that carries keyboard focus and the lowercase
    /// name. `folder` is `None` for a "Frequents" pill (neither
    /// draggable nor a drop target); otherwise it is a grid tile.
    fn make_tile(
        self: &Rc<Self>,
        app_id: &str,
        page: Uid,
        folder: Option<Uid>,
    ) -> Option<(gtk::Widget, String)> {
        let chip = folder.is_none();
        let location = folder.map(|f| (page, f));
        let (name, name_lower, icon, source, tile_width, icon_size, label_lines) = {
            let st = self.st.borrow();
            let entry = st.apps.get(app_id)?;
            (
                entry.name.clone(),
                entry.name_lower.clone(),
                entry.info.icon(),
                entry.source.label(),
                st.cfg.tile_width,
                st.cfg.icon_size,
                st.cfg.tile_label_lines,
            )
        };

        let boxed = if chip {
            gtk::Box::new(gtk::Orientation::Horizontal, 8)
        } else {
            gtk::Box::new(gtk::Orientation::Vertical, 4)
        };
        boxed.add_css_class(if chip { "chip" } else { "tile" });
        // Keyboard navigation: only the pill carries focus itself. For
        // a tile it is its `FlowBoxChild` (an extra focusable `boxed`
        // used to receive focus on click, and `grid_nav` no longer recognized the
        // tile: ← towards the rail became unreachable).
        boxed.set_focusable(chip);

        let icon =
            icon.unwrap_or_else(|| gio::ThemedIcon::new("application-x-executable").upcast());
        let image = gtk::Image::from_gicon(&icon);
        image.set_pixel_size(if chip { CHIP_ICON_SIZE } else { icon_size });
        boxed.append(&image);

        let lbl = gtk::Label::new(Some(&name));
        if chip {
            lbl.set_max_width_chars(24);
            lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
        } else {
            boxed.set_size_request(tile_width, -1);
            lbl.set_wrap(true);
            lbl.set_justify(gtk::Justification::Center);
            lbl.add_css_class("tile-label");
            lbl.set_max_width_chars(12);
            lbl.set_lines(label_lines);
            lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
        }
        boxed.append(&lbl);
        boxed.set_tooltip_text(Some(&format!("{name}  ·  {source}")));

        let id = app_id.to_string();

        let left = gtk::GestureClick::new();
        left.set_button(1);
        let weak = Rc::downgrade(self);
        let launch_id = id.clone();
        left.connect_released(move |_, _, _, _| {
            if let Some(o) = weak.upgrade() {
                o.maybe_launch(&launch_id);
            }
        });
        boxed.add_controller(left);

        let right = gtk::GestureClick::new();
        right.set_button(3);
        let weak = Rc::downgrade(self);
        // Weak: the tile owns the gesture, which owns this closure.
        let anchor = boxed.downgrade();
        let menu_id = id.clone();
        right.connect_pressed(move |_, _, x, y| {
            if let (Some(o), Some(anchor)) = (weak.upgrade(), anchor.upgrade()) {
                o.tile_menu(&anchor, &menu_id, location, x, y);
            }
        });
        boxed.add_controller(right);

        if !chip {
            let drag = gtk::DragSource::new();
            drag.set_actions(gdk::DragAction::MOVE);
            let weak = Rc::downgrade(self);
            let drag_id = id.clone();
            drag.connect_prepare(move |_, _, _| {
                let o = weak.upgrade()?;
                if let Some((page, folder)) = location {
                    o.st.borrow_mut().drag_src = Some((page, folder, drag_id.clone()));
                }
                Some(gdk::ContentProvider::for_value(&drag_id.to_value()))
            });
            self.connect_drag_lifecycle(&drag, DragKind::App);
            boxed.add_controller(drag);

            let target_id = id.clone();
            boxed.add_controller(string_drop_target(self, move |o, payload| {
                o.drop_on_tile(payload, location, &target_id)
            }));
        }

        // Keyboard focus is carried by the head widget (a tile's `FlowBoxChild`,
        // the pill itself). Enter / Space (launch) and the
        // Menu / Shift+F10 key (context menu) are handled by a single
        // window controller: see `tile_key`.
        let focus_widget: gtk::Widget = if chip {
            boxed.clone().upcast()
        } else {
            let child = gtk::FlowBoxChild::new();
            child.set_child(Some(&boxed));
            child.upcast()
        };

        self.st.borrow_mut().tiles.push(TileRef {
            app_id: id,
            name_lower: name_lower.clone(),
            child: focus_widget.clone(),
            page,
            location,
        });
        Some((focus_widget, name_lower))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_titles_are_cut_with_an_ellipsis() {
        assert_eq!(truncate_title("DAILY", 32), "DAILY");
        let exact = "A".repeat(32);
        assert_eq!(truncate_title(&exact, 32), exact);
        let cut = truncate_title(&"B".repeat(40), 32);
        assert_eq!(cut.chars().count(), 32);
        assert!(cut.ends_with('…'));
        // No space before the ellipsis, and never in the middle of a multi-byte character.
        assert_eq!(truncate_title("ABC DEF", 5), "ABC…");
        assert_eq!(truncate_title("WWWWWW", 4), "WWW…");
        assert_eq!(truncate_title("", 4), "");
    }
}
