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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Dir {
    Up,
    Down,
    Left,
    Right,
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

fn hover_now_ms() -> u64 {
    u64::try_from(glib::monotonic_time() / 1000).unwrap_or(0)
}

fn fold_icon(open: bool) -> &'static str {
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

impl State {
    fn visible_apps(&self, folder: &Folder) -> usize {
        folder.visible_apps(|id| self.apps.contains_key(id), &self.hidden)
    }
}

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RailFocus {
    Page(Uid),
    Folder(usize),
    AddPage,
}

fn clamp_focus_index(wanted: usize, len: usize) -> Option<usize> {
    len.checked_sub(1).map(|last| wanted.min(last))
}

fn page_label(name: &str, idx: usize) -> String {
    if name.is_empty() {
        format!("Page {}", idx + 1)
    } else {
        name.to_string()
    }
}

fn margins(w: &impl IsA<gtk::Widget>, m: i32) {
    let w = w.as_ref();
    w.set_margin_top(m);
    w.set_margin_bottom(m);
    w.set_margin_start(m);
    w.set_margin_end(m);
}

/// Page to switch to in order to show results: `None` if the current
/// page already has some, otherwise the smallest index among `hit_pages`.
fn pick_page(
    current: Option<Uid>,
    hit_pages: &[Uid],
    index_of: impl Fn(Uid) -> Option<usize>,
) -> Option<usize> {
    if current.is_some_and(|c| hit_pages.contains(&c)) {
        return None;
    }
    hit_pages.iter().filter_map(|p| index_of(*p)).min()
}

/// Drop target for a string (app id, folder or page token):
/// `on_drop` is only called if the window is still alive. The closure only captures
/// the weak reference: the target belongs to the widget, no cycle.
fn string_drop_target(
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

fn is_menu_key(keyval: gdk::Key, state: gdk::ModifierType) -> bool {
    keyval == gdk::Key::Menu
        || (keyval == gdk::Key::F10 && state.contains(gdk::ModifierType::SHIFT_MASK))
}

impl Organizer {
    pub fn new(app: &gtk::Application, ctx: Rc<AppCtx>) -> Rc<Organizer> {
        let cfg = Config::load();
        let applet = ctx.applet;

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
        root.append(&rail);
        root.append(&main);
        window.set_child(Some(&root));

        let hidden: BTreeSet<String> = cfg.hidden.iter().cloned().collect();
        let this = Rc::new(Organizer {
            window: window.clone(),
            ctx,
            stack: stack.clone(),
            empty,
            empty_title,
            empty_hint,
            rail: rail.clone(),
            pages_list: pages_list.clone(),
            folders_list: folders_list.clone(),
            pages_title,
            folders_title,
            add_page_row: add_page_row.clone(),
            search: search.clone(),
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

        let settings_btn = round_button("emblem-system-symbolic", "Settings");
        settings_btn.connect_clicked(with_weak(&this, |o, _: &gtk::Button| o.open_settings()));
        header.pack_end(&settings_btn);

        let add_page_btn = round_button("list-add-symbolic", "New page");
        add_page_btn.connect_clicked(with_weak(&this, |o, _: &gtk::Button| o.add_page()));
        header.pack_end(&add_page_btn);

        let refresh = round_button("view-refresh-symbolic", "Rescan applications");
        refresh.connect_clicked(with_weak(&this, |o, _: &gtk::Button| o.reload()));
        header.pack_end(&refresh);

        let add_app_btn =
            round_button("package-x-generic-symbolic", "Add an app (.deb, .flatpak…)");
        add_app_btn.connect_clicked(with_weak(&this, |o, _: &gtk::Button| o.add_app()));
        header.pack_start(&add_app_btn);

        search.connect_search_changed(with_weak(&this, |o, e: &gtk::SearchEntry| {
            o.on_search(&e.text());
        }));
        search.connect_activate(with_weak(&this, |o, _: &gtk::SearchEntry| {
            o.on_search_activate();
        }));
        let to_grid = gtk::EventControllerKey::new();
        to_grid.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(&this);
        to_grid.connect_key_pressed(move |_, keyval, _, _| match weak.upgrade() {
            Some(o) if matches!(keyval, gdk::Key::Down | gdk::Key::KP_Down) => {
                o.focus_first_tile();
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        });
        search.add_controller(to_grid);
        search.set_key_capture_widget(Some(&window));

        add_page_row.connect_clicked(with_weak(&this, |o, _: &gtk::Button| o.add_page()));
        let weak = Rc::downgrade(&this);
        pages_list.connect_row_selected(move |_, row| {
            let (Some(o), Some(row)) = (weak.upgrade(), row) else {
                return;
            };
            o.on_page_selected(row.index());
        });
        let weak = Rc::downgrade(&this);
        pages_list.connect_row_activated(move |_, _| {
            if let Some(o) = weak.upgrade() {
                o.focus_first_tile();
            }
        });
        let weak = Rc::downgrade(&this);
        folders_list.connect_row_activated(move |_, row| {
            if let Some(o) = weak.upgrade() {
                o.scroll_to_folder(row.index());
            }
        });
        this.apply_texts();

        // Escape: clears the current search first, otherwise closes. In the
        // capture phase, because the search entry (focused on open) would otherwise
        // consume the key and the window would never close from the input.
        let key = gtk::EventControllerKey::new();
        key.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(&this);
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
        let weak = Rc::downgrade(&this);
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
        let weak = Rc::downgrade(&this);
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
        let weak = Rc::downgrade(&this);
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
        let weak = Rc::downgrade(&this);
        motion.connect_motion(move |_, x, y| {
            if let Some(o) = weak.upgrade() {
                o.on_drag_motion(x, y);
            }
        });
        let weak = Rc::downgrade(&this);
        motion.connect_leave(move |_| {
            if let Some(o) = weak.upgrade() {
                o.st.borrow_mut().pointer = None;
            }
        });
        window.add_controller(motion);

        if applet {
            let weak = Rc::downgrade(&this);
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

        // Keyboard nav: on open, empty search + focus on it. No
        // rescan here: the grid was just built by `reload()` below
        // (a fresh window on every open, even in resident mode).
        window.connect_map(with_weak(&this, |o, _: &gtk::ApplicationWindow| {
            o.search.set_text("");
            o.search.grab_focus();
        }));

        // Detection of installed/uninstalled apps while the organizer
        // is resident. `AppInfoMonitor::get()` is a process-wide singleton, never
        // freed: the connection must be undone on
        // destruction, otherwise it accumulates on every open.
        let monitor = gio::AppInfoMonitor::get();
        let weak = Rc::downgrade(&this);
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

        crate::menu::bench::install(&window, this.ctx.start, true);
        this.reload();
        this
    }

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
    fn show_menu(&self, pop: &gtk::Popover) {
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

    fn close_menu(&self) -> bool {
        let open = self.menu.borrow_mut().take().and_then(|w| w.upgrade());
        match open {
            Some(pop) if pop.is_visible() => {
                pop.popdown();
                true
            }
            _ => false,
        }
    }

    fn hide_if_unfocused(&self) {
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

    fn on_apps_changed(self: &Rc<Self>) {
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
    fn apply_texts(&self) {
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

    /// Rail item that holds focus (directly, or through a popover
    /// anchored on it: a page menu), or `None` if focus is elsewhere.
    fn rail_focus(&self) -> Option<RailFocus> {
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
    fn restore_rail_focus(&self, focus: RailFocus) {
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

    fn current_page_uid(&self) -> Option<Uid> {
        self.stack
            .visible_child_name()?
            .strip_prefix('p')?
            .parse()
            .ok()
    }

    fn show_page(&self, index: u32) {
        if let Some(row) = self.pages_list.row_at_index(index as i32) {
            self.pages_list.select_row(Some(&row));
        }
    }

    fn on_page_selected(self: &Rc<Self>, index: i32) {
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
    fn build_page_row(self: &Rc<Self>, page: Uid, idx: usize) -> gtk::ListBoxRow {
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

    fn refresh_folder_rail(self: &Rc<Self>) {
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
    fn scroll_to_folder(&self, index: i32) {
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

    fn build_page(self: &Rc<Self>, page: Uid, is_first: bool) -> PageUi {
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

    /// The `dragging` flag keeps the mouse release that ends a drag from launching
    /// the app; it clears 120 ms after the drag ends.
    fn connect_drag_lifecycle(self: &Rc<Self>, source: &gtk::DragSource, kind: DragKind) {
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

    fn drag_in_progress(&self) -> bool {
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
    fn hover_controller(self: &Rc<Self>, target: HoverTarget) -> gtk::DropControllerMotion {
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

    fn on_drag_motion(&self, x: f64, y: f64) {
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

    fn move_app(self: &Rc<Self>, app_id: &str, dest: (Uid, Uid), before: Option<&str>) -> bool {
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

    fn drop_on_tile(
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

    fn drop_on_folder(self: &Rc<Self>, payload: &str, page: Uid, folder: Uid) -> bool {
        if payload == FOLDER_TOKEN {
            return self.reorder_folder(page, folder);
        }
        self.move_app(payload, (page, folder), None)
    }

    fn drop_on_page(self: &Rc<Self>, payload: &str, page: Uid) -> bool {
        if payload == FOLDER_TOKEN {
            return false;
        }
        let Some(dest) = self.folder_for_app_category(payload, page) else {
            return false;
        };
        self.move_app(payload, (page, dest), None)
    }

    fn drop_on_rail_page(self: &Rc<Self>, payload: &str, page: Uid) -> bool {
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

    fn folder_for_app_category(&self, app_id: &str, page: Uid) -> Option<Uid> {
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

    fn add_page(self: &Rc<Self>) {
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

    fn tab_menu(self: &Rc<Self>, anchor: &impl IsA<gtk::Widget>, page: Uid) {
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

    fn add_folder(self: &Rc<Self>, page: Uid) {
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

    fn folder_menu(self: &Rc<Self>, anchor: &impl IsA<gtk::Widget>, page: Uid, folder: Uid) {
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

    fn maybe_launch(self: &Rc<Self>, app_id: &str) {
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

    fn tile_menu(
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

    fn add_app(self: &Rc<Self>) {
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

    fn on_search(self: &Rc<Self>, text: &str) {
        self.st.borrow_mut().filter = text.trim().to_lowercase();
        self.apply_filter();
    }

    fn apply_filter(self: &Rc<Self>) {
        let jump = {
            let st = self.st.borrow();
            let filter = st.filter.as_str();
            // Pages showing at least one result (remembered here to avoid
            // walking the tiles again afterwards).
            let mut hit_pages: Vec<Uid> = Vec::new();
            // Shows the tiles of a block that match the filter; `true`
            // if at least one stays visible.
            let mut show_matching = |s: &Section| -> bool {
                let mut any = false;
                for (name_lower, child) in &s.children {
                    let matched = filter.is_empty() || name_lower.contains(filter);
                    child.set_visible(matched);
                    any = any || matched;
                }
                if any && !hit_pages.contains(&s.page) {
                    hit_pages.push(s.page);
                }
                any
            };

            if let Some(freq) = &st.frequents_ui {
                let any = show_matching(freq);
                freq.outer.set_visible(filter.is_empty() || any);
            }
            for ui in &st.folders_ui {
                let any = show_matching(&ui.section);
                if !filter.is_empty() {
                    ui.revealer.set_reveal_child(any);
                    ui.section.outer.set_visible(any);
                } else {
                    ui.section.outer.set_visible(true);
                    let collapsed = st
                        .layout
                        .page(ui.section.page)
                        .and_then(|p| p.folders.iter().find(|f| f.uid == ui.folder))
                        .map(|f| f.collapsed)
                        .unwrap_or(false);
                    ui.revealer.set_reveal_child(!collapsed);
                }
            }
            // Nothing matches: a message in place of the pages.
            let nothing = !filter.is_empty() && hit_pages.is_empty();
            self.stack.set_visible(!nothing);
            self.empty.set_visible(nothing);
            if nothing {
                self.empty_title.set_text(&tf(
                    "Nothing for “{q}”",
                    &[("q", self.search.text().trim())],
                ));
            }
            self.page_to_show(&st, &hit_pages)
        };
        if let Some(index) = jump {
            self.show_page(index);
        }
    }

    /// Index of the page to show in order to display the search results:
    /// `None` if the current page already has some (or if there are none
    /// anywhere), otherwise the first (leftmost) page that has some. Without this, a
    /// search started from page 2 would show nothing of an app filed on
    /// page 1.
    fn page_to_show(&self, st: &State, hit_pages: &[Uid]) -> Option<u32> {
        if st.filter.is_empty() {
            return None;
        }
        pick_page(self.current_page_uid(), hit_pages, |uid| {
            st.layout.page_index(uid)
        })
        .map(|i| i as u32)
    }

    fn on_search_activate(self: &Rc<Self>) {
        let target = {
            let st = self.st.borrow();
            if st.filter.is_empty() {
                return;
            }
            let current = self.current_page_uid();
            let hit = |t: &&TileRef| t.child.is_visible() && t.name_lower.contains(&st.filter);
            st.tiles
                .iter()
                .find(|t| Some(t.page) == current && hit(t))
                .or_else(|| st.tiles.iter().find(hit))
                .map(|t| t.app_id.clone())
        };
        if let Some(id) = target {
            self.maybe_launch(&id);
        }
    }

    fn focus_first_tile(&self) -> bool {
        let st = self.st.borrow();
        match st.tiles.iter().find(|t| t.child.is_mapped()) {
            Some(tile) => tile.child.grab_focus(),
            None => false,
        }
    }

    /// Enter / Space on the focused tile (or pill) launches it; the
    /// Menu / Shift+F10 key opens its context menu. Does nothing if focus is
    /// elsewhere (search, rail, menu, folder header button).
    fn tile_key(self: &Rc<Self>, keyval: gdk::Key, state: gdk::ModifierType) -> glib::Propagation {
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
    fn grid_nav(self: &Rc<Self>, dir: Dir) -> glib::Propagation {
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

    fn focus_rail(&self) {
        let index = self
            .current_page_uid()
            .and_then(|uid| self.st.borrow().layout.page_index(uid));
        let row = index.and_then(|i| self.pages_list.row_at_index(i as i32));
        if let Some(row) = row {
            row.grab_focus();
        }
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

fn tile_bounds<'a>(
    t: &'a TileRef,
    root: &gtk::Window,
) -> Option<(&'a gtk::Widget, gtk::graphene::Rect)> {
    if !t.child.is_mapped() {
        return None;
    }
    Some((&t.child, t.child.compute_bounds(root)?))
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

fn page_name(uid: Uid) -> String {
    format!("p{uid}")
}

fn rail_title() -> gtk::Label {
    let title = gtk::Label::new(None);
    title.set_xalign(0.0);
    title.add_css_class("rail-title");
    title
}

fn rail_list(mode: gtk::SelectionMode) -> gtk::ListBox {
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

fn round_button(icon: &str, tooltip: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.add_css_class("round-btn");
    button.set_valign(gtk::Align::Center);
    button.set_tooltip_text(Some(tooltip));
    button
}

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
fn release(w: &gtk::ApplicationWindow) {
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

struct DragEnd {
    rebuild_pending: bool,
    expanded: Vec<(Uid, Uid)>,
    origin_page: Option<Uid>,
}

/// Page to show again at the end of a drag without a drop: the original one, if
/// hover-open changed it (and if one was known).
fn page_to_restore(origin: Option<Uid>, current: Option<Uid>) -> Option<Uid> {
    origin.filter(|o| Some(*o) != current)
}

fn origin_expires(closed: u64, latest: u64) -> bool {
    closed == latest
}

/// The window of `o`, as a weak reference, for actions that outlive the
/// grid (see [`dialogs::ask_detached`]).
fn win_weak(o: &Rc<Organizer>) -> glib::WeakRef<gtk::Window> {
    o.window.clone().upcast::<gtk::Window>().downgrade()
}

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
    fn an_abandoned_drag_returns_to_the_page_it_started_on() {
        assert_eq!(page_to_restore(Some(1), Some(2)), Some(1));
        assert_eq!(page_to_restore(Some(1), Some(1)), None);
        assert_eq!(page_to_restore(None, Some(2)), None);
        assert_eq!(page_to_restore(Some(1), None), Some(1));
    }

    #[test]
    fn a_fresh_view_memo_restores_nothing() {
        // Before any capture (or after `rebuild`), no scroll or focus
        // to restore: the pages start at the top.
        let memo = ViewMemo::default();
        assert!(memo.page_scroll.is_empty());
        assert_eq!(memo.freq_scroll, 0.0);
        assert!(memo.tile_focus.is_none());
    }

    #[test]
    fn only_the_latest_menu_clears_the_origin() {
        assert!(origin_expires(3, 3));
        // A second menu opened since: the first one's idle touches nothing.
        assert!(!origin_expires(3, 4));
    }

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

    #[test]
    fn search_stays_on_a_page_that_already_has_results() {
        let idx = |u: Uid| Some(u as usize);
        assert_eq!(pick_page(Some(2), &[3, 2], idx), None);
    }

    #[test]
    fn search_jumps_to_the_leftmost_page_with_results() {
        let idx = |u: Uid| Some(u as usize);
        assert_eq!(pick_page(Some(0), &[3, 1, 2], idx), Some(1));
        assert_eq!(pick_page(None, &[2], idx), Some(2));
    }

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

    #[test]
    fn focus_index_is_kept_or_clamped() {
        assert_eq!(clamp_focus_index(2, 5), Some(2));
        assert_eq!(clamp_focus_index(4, 3), Some(2));
        assert_eq!(clamp_focus_index(0, 0), None);
    }

    #[test]
    fn search_without_results_does_not_move() {
        assert_eq!(pick_page(Some(0), &[], |u| Some(u as usize)), None);
    }
}
