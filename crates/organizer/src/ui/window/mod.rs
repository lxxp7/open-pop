//! Main organizer window: side rail (pages, then folders of the shown page) over a
//! `Stack` of pages; "Frequents" is a strip of pills.
//!
//! Lifetimes: every closure captures a `Weak<Organizer>`; dropping the sole `Rc`
//! (registry [`WINDOWS`]) frees the state and its tiles. A closure connected to a
//! widget (or its controller) must never strongly capture that widget or its
//! parent (widget -> controller -> closure -> widget cycle; measured 3-5 MB per
//! open). Timers and the `GAppInfoMonitor` connection are undone explicitly.

use gtk::gdk;
use gtk::gio;
use gtk::glib;
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::{Rc, Weak};
use std::time::Duration;

use crate::appscan::{self, AppEntry, Source, UninstallPlan};
use crate::config::{self, Config, Usage};
use crate::layout::{self, page_payload, parse_page_payload, Folder, Layout, Page, Uid};
use crate::ui::dialogs;
use crate::ui::dragview::{self, DragKind, HoverAction, HoverOpen, HoverTarget};
use crate::ui::AppCtx;
use pop_tools_ui::i18n::tf;

const FOLDER_TOKEN: &str = "\x01FOLDER";
const GROUP_TITLE_MAX_CHARS: usize = 32;
pub(crate) const RAIL_WIDTH: i32 = 188;

const PAGE_MARGIN_TOP: i32 = 6;
const CHIP_ICON_SIZE: i32 = 26;

const DESTROY_DELAY_MS: u64 = 60;
const TRIM_DELAY_MS: u64 = 300;

thread_local! {
    /// Only strong references to live windows. Removing an entry
    /// frees the whole window and its state.
    static WINDOWS: RefCell<Vec<Rc<Organizer>>> = const { RefCell::new(Vec::new()) };
}

struct Section {
    page: Uid,
    outer: gtk::Box,
    children: Vec<(String, gtk::Widget)>,
}

struct FolderUi {
    folder: Uid,
    arrow: gtk::Button,
    revealer: gtk::Revealer,
    section: Section,
}

struct PageUi {
    uid: Uid,
    scroller: gtk::ScrolledWindow,
    content: gtk::Box,
}

struct TileRef {
    app_id: String,
    name_lower: String,
    child: gtk::Widget,
    page: Uid,
    location: Option<(Uid, Uid)>,
}

struct State {
    cfg: Config,
    apps: BTreeMap<String, AppEntry>,
    layout: Layout,
    filter: String,
    folders_ui: Vec<FolderUi>,
    frequents_ui: Option<Section>,
    tiles: Vec<TileRef>,
    pages_ui: Vec<PageUi>,
    dragging: bool,
    /// Drag in progress (from its start until the drop, cancellation or
    /// end): the `gdk::Drag` is held weakly, so its
    /// disappearance is enough to close the drag even if no signal arrived.
    drag: Option<(glib::WeakRef<gdk::Drag>, DragKind)>,
    rebuild_pending: bool,
    memo: ViewMemo,
    freq_scroller: Option<gtk::ScrolledWindow>,
    pointer: Option<(f64, f64)>,
    tick: Option<gtk::TickCallbackId>,
    last_frame_us: Option<i64>,
    hover: HoverOpen,
    hover_timer: Option<glib::SourceId>,
    /// Folders unfolded by hover, to fold back if the drag is abandoned or the
    /// drop refused.
    auto_expanded: Vec<(Uid, Uid)>,
    /// Page shown at the start of the drag, to return to if hover-open
    /// of a page switched pages and the drag does not complete.
    drag_origin_page: Option<Uid>,
    drag_src: Option<(Uid, Uid, String)>,
    drag_folder: Option<(Uid, Uid)>,
    usage: Usage,
    hidden: BTreeSet<String>,
    icon_timer: Option<glib::SourceId>,
    rescan_timer: Option<glib::SourceId>,
    monitor: Option<(gio::AppInfoMonitor, glib::SignalHandlerId)>,
}

/// What `rebuild()` restores after destroying and recreating the pages: the
/// scroll positions (the new scrollers would start at the top) and the tile that
/// had focus. The shown page, rail selection, collapsed folders
/// and search live elsewhere (stack, rail, layout, search entry).
#[derive(Default)]
struct ViewMemo {
    page_scroll: BTreeMap<Uid, f64>,
    freq_scroll: f64,
    tile_focus: Option<(String, bool)>,
}

impl State {
    fn visible_apps(&self, folder: &Folder) -> usize {
        folder.visible_apps(|id| self.apps.contains_key(id), &self.hidden)
    }
}

mod apps;
mod drag;
mod grid;
use grid::fold_icon;
mod nav;
use nav::is_menu_key;
use nav::Dir;
mod lifecycle;
pub use lifecycle::dismiss_all;
use lifecycle::origin_expires;
use lifecycle::release;
mod pages;
mod rail;
mod rebuild;
use rail::page_label;
use rail::page_name;
use rail::rail_list;
use rail::rail_title;
use rail::RailFocus;
mod search;
use drag::string_drop_target;

pub struct Organizer {
    pub window: gtk::ApplicationWindow,
    ctx: Rc<AppCtx>,
    stack: gtk::Stack,
    empty: gtk::Box,
    empty_title: gtk::Label,
    empty_hint: gtk::Label,
    rail: gtk::ScrolledWindow,
    pages_list: gtk::ListBox,
    folders_list: gtk::ListBox,
    pages_title: gtk::Label,
    folders_title: gtk::Label,
    add_page_row: gtk::Button,
    search: gtk::SearchEntry,
    applet: bool,
    /// `rebuild()` in progress: the rail selection changes it
    /// causes must not switch pages again.
    rebuilding: Cell<bool>,
    /// Rail row the open (or just closed) context menu came
    /// from: see `tab_menu`.
    menu_origin: Cell<Option<RailFocus>>,
    /// Number of the last opened page menu: only the current menu clears
    /// `menu_origin` (see [`origin_expires`]).
    menu_gen: Cell<u64>,
    menu: RefCell<Option<glib::WeakRef<gtk::Popover>>>,
    dismissed: Cell<bool>,
    st: RefCell<State>,
}

fn margins(w: &impl IsA<gtk::Widget>, m: i32) {
    let w = w.as_ref();
    w.set_margin_top(m);
    w.set_margin_bottom(m);
    w.set_margin_start(m);
    w.set_margin_end(m);
}

impl Organizer {
    pub fn new(app: &gtk::Application, ctx: Rc<AppCtx>) -> Rc<Organizer> {
        let cfg = Config::load();
        let applet = ctx.applet;
        let (window, header, search) = build_window(app, &cfg, applet);
        let rail = build_rail();
        let (stack, empty, empty_title, empty_hint, root) = build_body(&window, &rail.scroll);
        let this = Self::assemble(
            ctx,
            cfg,
            window,
            search,
            rail,
            (stack, empty, empty_title, empty_hint),
        );
        this.connect_header(&header);
        this.connect_search_and_rail();
        this.apply_texts();
        this.connect_window_controllers(&root);
        this.connect_lifecycle();
        crate::menu::bench::install(&this.window, this.ctx.start, true);
        this.reload();
        this
    }

    fn assemble(
        ctx: Rc<AppCtx>,
        cfg: Config,
        window: gtk::ApplicationWindow,
        search: gtk::SearchEntry,
        rail: RailWidgets,
        body: (gtk::Stack, gtk::Box, gtk::Label, gtk::Label),
    ) -> Rc<Organizer> {
        let applet = ctx.applet;
        let (stack, empty, empty_title, empty_hint) = body;
        let hidden: BTreeSet<String> = cfg.hidden.iter().cloned().collect();
        let this = Rc::new(Organizer {
            window,
            ctx,
            stack,
            empty,
            empty_title,
            empty_hint,
            rail: rail.scroll,
            pages_list: rail.pages_list,
            folders_list: rail.folders_list,
            pages_title: rail.pages_title,
            folders_title: rail.folders_title,
            add_page_row: rail.add_page_row,
            search,
            applet,
            rebuilding: Cell::new(false),
            menu_origin: Cell::new(None),
            menu_gen: Cell::new(0),
            menu: RefCell::new(None),
            dismissed: Cell::new(false),
            st: RefCell::new(State {
                cfg,
                apps: BTreeMap::new(),
                layout: Layout::default(),
                filter: String::new(),
                folders_ui: Vec::new(),
                frequents_ui: None,
                tiles: Vec::new(),
                pages_ui: Vec::new(),
                dragging: false,
                drag: None,
                rebuild_pending: false,
                memo: ViewMemo::default(),
                freq_scroller: None,
                pointer: None,
                tick: None,
                last_frame_us: None,
                hover: HoverOpen::new(dragview::HOVER_OPEN_MS),
                hover_timer: None,
                auto_expanded: Vec::new(),
                drag_origin_page: None,
                drag_src: None,
                drag_folder: None,
                usage: config::load_usage(),
                hidden,
                icon_timer: None,
                rescan_timer: None,
                monitor: None,
            }),
        });
        WINDOWS.with(|w| w.borrow_mut().push(this.clone()));
        this
    }

    fn connect_header(self: &Rc<Self>, header: &gtk::HeaderBar) {
        let this = self;
        let settings_btn = round_button("emblem-system-symbolic", "Settings");
        settings_btn.connect_clicked(with_weak(this, |o, _: &gtk::Button| o.open_settings()));
        header.pack_end(&settings_btn);

        let add_page_btn = round_button("list-add-symbolic", "New page");
        add_page_btn.connect_clicked(with_weak(this, |o, _: &gtk::Button| o.add_page()));
        header.pack_end(&add_page_btn);

        let refresh = round_button("view-refresh-symbolic", "Rescan applications");
        refresh.connect_clicked(with_weak(this, |o, _: &gtk::Button| o.reload()));
        header.pack_end(&refresh);

        let add_app_btn =
            round_button("package-x-generic-symbolic", "Add an app (.deb, .flatpak…)");
        add_app_btn.connect_clicked(with_weak(this, |o, _: &gtk::Button| o.add_app()));
        header.pack_start(&add_app_btn);
    }

    fn connect_search_and_rail(self: &Rc<Self>) {
        let this = self;
        let (search, window) = (&this.search, &this.window);
        let (pages_list, folders_list) = (&this.pages_list, &this.folders_list);
        search.connect_search_changed(with_weak(this, |o, e: &gtk::SearchEntry| {
            o.on_search(&e.text());
        }));
        search.connect_activate(with_weak(this, |o, _: &gtk::SearchEntry| {
            o.on_search_activate();
        }));
        let to_grid = gtk::EventControllerKey::new();
        to_grid.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(this);
        to_grid.connect_key_pressed(move |_, keyval, _, _| match weak.upgrade() {
            Some(o) if matches!(keyval, gdk::Key::Down | gdk::Key::KP_Down) => {
                o.focus_first_tile();
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        });
        search.add_controller(to_grid);
        search.set_key_capture_widget(Some(window));

        this.add_page_row
            .connect_clicked(with_weak(this, |o, _: &gtk::Button| o.add_page()));
        let weak = Rc::downgrade(this);
        pages_list.connect_row_selected(move |_, row| {
            let (Some(o), Some(row)) = (weak.upgrade(), row) else {
                return;
            };
            o.on_page_selected(row.index());
        });
        let weak = Rc::downgrade(this);
        pages_list.connect_row_activated(move |_, _| {
            if let Some(o) = weak.upgrade() {
                o.focus_first_tile();
            }
        });
        let weak = Rc::downgrade(this);
        folders_list.connect_row_activated(move |_, row| {
            if let Some(o) = weak.upgrade() {
                o.scroll_to_folder(row.index());
            }
        });
    }

    fn connect_window_controllers(self: &Rc<Self>, root: &gtk::Box) {
        let this = self;
        let window = &this.window;
        // Escape: clears the current search first, otherwise closes. In the
        // capture phase, because the search entry (focused on open) would otherwise
        // consume the key and the window would never close from the input.
        let key = gtk::EventControllerKey::new();
        key.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(this);
        key.connect_key_pressed(move |_, keyval, _, _| {
            if keyval != gdk::Key::Escape {
                return glib::Propagation::Proceed;
            }
            if let Some(o) = weak.upgrade() {
                if o.close_menu() {
                    return glib::Propagation::Stop;
                }
                if o.search.text().is_empty() {
                    o.dismiss();
                } else {
                    o.search.set_text("");
                    o.search.grab_focus();
                }
            }
            glib::Propagation::Stop
        });
        window.add_controller(key);

        // Context menus: no grab (a right click elsewhere was absorbed by it,
        // two were needed), no auto-close. A press in the window closes the
        // open menu then goes on its way: a right click on another element
        // opens its menu in the same gesture. Any other press only closes
        // the menu, like an ordinary menu.
        let press = gtk::GestureClick::new();
        press.set_button(0);
        press.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(this);
        press.connect_pressed(move |gesture, _, _, _| {
            let Some(o) = weak.upgrade() else { return };
            // Presses inside the popover itself bubble up here: ignored.
            let on_window = gesture
                .current_event()
                .and_then(|e| e.surface())
                .is_some_and(|s| Some(s) == o.window.surface());
            if on_window && o.close_menu() && gesture.current_button() != 3 {
                gesture.set_state(gtk::EventSequenceState::Claimed);
            }
        });
        window.add_controller(press);
        // A menu without grab does not close by itself when the window loses
        // focus.
        let weak = Rc::downgrade(this);
        window.connect_notify_local(Some("is-active"), move |w, _| {
            if !w.is_active() {
                if let Some(o) = weak.upgrade() {
                    o.close_menu();
                }
            }
        });

        // Arrows in the grid (capture phase: runs before the native `FlowBox`
        // navigation and page scrolling).
        let nav = gtk::EventControllerKey::new();
        nav.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(this);
        nav.connect_key_pressed(move |_, keyval, _, state| {
            let plain = !state.intersects(
                gdk::ModifierType::CONTROL_MASK
                    | gdk::ModifierType::ALT_MASK
                    | gdk::ModifierType::SHIFT_MASK
                    | gdk::ModifierType::SUPER_MASK,
            );
            let dir = match keyval {
                gdk::Key::Down | gdk::Key::KP_Down => Dir::Down,
                gdk::Key::Up | gdk::Key::KP_Up => Dir::Up,
                gdk::Key::Left | gdk::Key::KP_Left => Dir::Left,
                gdk::Key::Right | gdk::Key::KP_Right => Dir::Right,
                _ => {
                    return match weak.upgrade() {
                        Some(o) => o.tile_key(keyval, state),
                        None => glib::Propagation::Proceed,
                    };
                }
            };
            match weak.upgrade() {
                Some(o) if plain => o.grid_nav(dir),
                _ => glib::Propagation::Proceed,
            }
        });
        root.add_controller(nav);

        // Pointer position during a drag, for auto-scroll
        // (no work outside a drag: these events only arrive during
        // a drag).
        let motion = gtk::DropControllerMotion::new();
        motion.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(this);
        motion.connect_motion(move |_, x, y| {
            if let Some(o) = weak.upgrade() {
                o.on_drag_motion(x, y);
            }
        });
        let weak = Rc::downgrade(this);
        motion.connect_leave(move |_| {
            if let Some(o) = weak.upgrade() {
                o.st.borrow_mut().pointer = None;
            }
        });
        window.add_controller(motion);

        if this.applet {
            let weak = Rc::downgrade(this);
            window.connect_notify_local(Some("is-active"), move |w, _| {
                if w.is_active() {
                    return;
                }
                // Short delay: do not hide if focus just moved to
                // an app dialog (uninstall, rename…).
                let weak = weak.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(150), move || {
                    if let Some(o) = weak.upgrade() {
                        o.hide_if_unfocused();
                    }
                });
            });
        }
    }

    fn connect_lifecycle(self: &Rc<Self>) {
        let this = self;
        let window = &this.window;
        // Keyboard nav: on open, empty search + focus on it. No
        // rescan here: the grid was just built by `reload()` below
        // (a fresh window on every open, even in resident mode).
        window.connect_map(with_weak(this, |o, _: &gtk::ApplicationWindow| {
            o.search.set_text("");
            o.search.grab_focus();
        }));

        // Detection of installed/uninstalled apps while the organizer
        // is resident. `AppInfoMonitor::get()` is a process-wide singleton, never
        // freed: the connection must be undone on
        // destruction, otherwise it accumulates on every open.
        let monitor = gio::AppInfoMonitor::get();
        let weak = Rc::downgrade(this);
        let handler = monitor.connect_changed(move |_| {
            if let Some(o) = weak.upgrade() {
                o.on_apps_changed();
            }
        });
        this.st.borrow_mut().monitor = Some((monitor, handler));

        // Safety net: `dismiss()` already releases the window, but a
        // window destroyed by another path (closed by the compositor)
        // must also leave the registry.
        window.connect_destroy(release);
    }
}

struct RailWidgets {
    scroll: gtk::ScrolledWindow,
    pages_title: gtk::Label,
    folders_title: gtk::Label,
    pages_list: gtk::ListBox,
    folders_list: gtk::ListBox,
    add_page_row: gtk::Button,
}

fn build_window(
    app: &gtk::Application,
    cfg: &Config,
    applet: bool,
) -> (gtk::ApplicationWindow, gtk::HeaderBar, gtk::SearchEntry) {
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("Application Organizer".to_string())
        .build();
    window.set_default_size(cfg.window_width, cfg.window_height);
    window.add_css_class("organizer-window");
    #[cfg(feature = "layer-shell")]
    if applet {
        crate::ui::layer_shell::init(&window);
    }

    let header = gtk::HeaderBar::new();
    if applet {
        header.set_show_title_buttons(false);
    }
    window.set_titlebar(Some(&header));

    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some("Search…"));
    search.set_hexpand(true);
    search.add_css_class("search-pill");
    header.set_title_widget(Some(&search));
    (window, header, search)
}

fn build_rail() -> RailWidgets {
    let pages_title = rail_title();
    let folders_title = rail_title();
    folders_title.set_margin_top(14);
    let pages_list = rail_list(gtk::SelectionMode::Browse);
    let folders_list = rail_list(gtk::SelectionMode::None);
    let add_page_row = gtk::Button::new();
    add_page_row.add_css_class("rail-add");
    add_page_row.set_has_frame(false);
    let filler = gtk::Box::new(gtk::Orientation::Vertical, 0);
    filler.set_vexpand(true);

    let rail_box = gtk::Box::new(gtk::Orientation::Vertical, 2);
    rail_box.add_css_class("rail");
    rail_box.append(&pages_title);
    rail_box.append(&pages_list);
    rail_box.append(&folders_title);
    rail_box.append(&folders_list);
    rail_box.append(&filler);
    rail_box.append(&add_page_row);
    let rail = gtk::ScrolledWindow::new();
    rail.add_css_class("rail-scroll");
    rail.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    rail.set_size_request(RAIL_WIDTH, -1);
    rail.set_child(Some(&rail_box));
    RailWidgets {
        scroll: rail,
        pages_title,
        folders_title,
        pages_list,
        folders_list,
        add_page_row,
    }
}

fn build_body(
    window: &gtk::ApplicationWindow,
    rail: &gtk::ScrolledWindow,
) -> (gtk::Stack, gtk::Box, gtk::Label, gtk::Label, gtk::Box) {
    let stack = gtk::Stack::new();
    stack.set_transition_type(gtk::StackTransitionType::None);
    // Non-homogeneous: the requested size is that of the shown page, not
    // the maximum of all pages (which would all have to be measured).
    stack.set_hhomogeneous(false);
    stack.set_vhomogeneous(false);
    stack.set_hexpand(true);
    stack.set_vexpand(true);

    let (empty, empty_title, empty_hint) = empty_state();
    let main = gtk::Box::new(gtk::Orientation::Vertical, 0);
    main.set_hexpand(true);
    main.append(&stack);
    main.append(&empty);

    let root = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    root.append(rail);
    root.append(&main);
    window.set_child(Some(&root));
    (stack, empty, empty_title, empty_hint, root)
}

fn empty_state() -> (gtk::Box, gtk::Label, gtk::Label) {
    let empty = gtk::Box::new(gtk::Orientation::Vertical, 6);
    empty.add_css_class("empty-state");
    empty.set_valign(gtk::Align::Center);
    empty.set_vexpand(true);
    empty.set_visible(false);
    let icon = gtk::Image::from_icon_name("system-search-symbolic");
    icon.set_pixel_size(26);
    icon.set_margin_bottom(8);
    let title = gtk::Label::new(None);
    title.add_css_class("empty-title");
    title.set_wrap(true);
    title.set_justify(gtk::Justification::Center);
    let hint = gtk::Label::new(None);
    hint.add_css_class("empty-hint");
    empty.append(&icon);
    empty.append(&title);
    empty.append(&hint);
    (empty, title, hint)
}

fn round_button(icon: &str, tooltip: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.add_css_class("round-btn");
    button.set_valign(gtk::Align::Center);
    button.set_tooltip_text(Some(tooltip));
    button
}

/// The window of `o`, as a weak reference, for actions that outlive the
/// grid (see [`dialogs::ask_detached`]).
fn win_weak(o: &Rc<Organizer>) -> glib::WeakRef<gtk::Window> {
    o.window.clone().upcast::<gtk::Window>().downgrade()
}

/// A context menu item: flat button, left-aligned text,
/// closes the popover before acting.
fn menu_item<F: Fn() + 'static>(
    menu: &gtk::Box,
    pop: &gtk::Popover,
    text: &str,
    destructive: bool,
    cb: F,
) {
    let b = gtk::Button::with_label(text);
    b.set_has_frame(false);
    if let Some(label) = b.child().and_then(|c| c.downcast::<gtk::Label>().ok()) {
        label.set_xalign(0.0);
    }
    if destructive {
        b.add_css_class("destructive-action");
    }
    // Weak reference: the popover owns the menu, which owns this button, which
    // owns this closure. A strong reference would close a cycle GTK does not
    // undo (the popover and its buttons survived every rebuild).
    let pop = pop.downgrade();
    b.connect_clicked(move |_| {
        if let Some(pop) = pop.upgrade() {
            pop.popdown();
        }
        cb();
    });
    menu.append(&b);
}

fn with_weak<W, F>(this: &Rc<Organizer>, f: F) -> impl Fn(&W) + 'static
where
    F: Fn(&Rc<Organizer>, &W) + 'static,
    W: 'static,
{
    let weak = Rc::downgrade(this);
    move |w: &W| {
        if let Some(o) = weak.upgrade() {
            f(&o, w);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_view_memo_restores_nothing() {
        // Before any capture (or after `rebuild`), no scroll or focus
        // to restore: the pages start at the top.
        let memo = ViewMemo::default();
        assert!(memo.page_scroll.is_empty());
        assert_eq!(memo.freq_scroll, 0.0);
        assert!(memo.tile_focus.is_none());
    }
}
