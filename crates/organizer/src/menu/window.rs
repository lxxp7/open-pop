//! GTK window of the menu: search field, breadcrumb, list, footer.
//!
//! All the logic (tree, filter, navigation, commands) lives in the neighbouring
//! pure modules; this file only draws the [`Row`]s and turns keyboard and clicks
//! into calls to [`Nav`].
//!
//! ## Idle cost
//!
//! The process is **on demand**: no `hold()`, so it quits with its last window.
//! No recurring timer: the only ones are the 250 ms delay armed *while typing* a
//! package search and a 150 ms delay armed on focus loss. `apt-cache` /
//! `flatpak` searches run in a worker thread; their result comes back through an
//! `async_channel` read by the GLib loop.
//!
//! Closures capture `Rc<Menu>` (window <-> state cycle): harmless here, the
//! process ends when the window closes.

use async_channel::Sender;
use gtk::gdk;
use gtk::gio;
use gtk::glib;
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::exec::{self, RealEnv};
use super::icons;
use super::jobs::{Job, Latch, PlanGate, SearchCtl};
use super::nav::{self, Nav, Pending, Row, SearchState, Target, UApp, View};
use super::quick::{self, PlanError, Quick};
use super::search::{self, Pkg};
use super::smart;
use super::state::{self, Status};
use super::style;
use super::tree::{self, node_at, Action, FlatEntry, Kind, Node, SearchKind};
use crate::appscan::{self, UninstallPlan};
use crate::config::{self, Config};
use crate::theme;
use pop_tools_ui::i18n::tf;

/// D-Bus / `.desktop` id of the menu. Distinct from the grid's: the menu and
/// the grid are two independent processes.
pub const MENU_APP_ID: &str = "com.github.cosmicapporganizer.rs.Menu";

/// Fixed window size: identical at every level (no layout jump from one
/// submenu to another or when a search answers).
const WIDTH: i32 = 640;
const PAGE_ROWS: i32 = 8;
const ICON_PX: i32 = 18;
const HEIGHT: i32 = 560;

enum Msg {
    Search {
        gen: u64,
        kind: SearchKind,
        query: String,
        res: Result<Vec<Pkg>, String>,
    },
    Plan {
        gen: u64,
        res: Result<UninstallPlan, String>,
    },
    /// A state read came back (unknown fields = `None`); `gen` is the action
    /// generation at the time it left.
    State {
        probe: state::Probe,
        gen: u64,
        fresh: Status,
    },
    /// A quick action finished; `fresh` are the re-reads made afterwards (a
    /// failed re-read means "unknown").
    Quick {
        q: Quick,
        res: Result<(), String>,
        fresh: Vec<(state::Probe, Status)>,
    },
}

struct Ui {
    window: gtk::ApplicationWindow,
    entry: gtk::Entry,
    scroll: gtk::ScrolledWindow,
    list: gtk::ListBox,
    crumb: gtk::Label,
    back: gtk::Button,
    footer: gtk::Label,
}

struct St {
    nav: Nav,
    rows: Vec<Row>,
    search: SearchState,
    ctl: SearchCtl,
    debounce: Option<glib::SourceId>,
    /// Cancellation token of the current search (its `apt-cache` / `flatpak`
    /// child is killed when it becomes `true`).
    cancel: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
    /// Threads of the state reads (waited for at close: each kills its child as
    /// soon as closing is requested).
    probe_workers: Vec<std::thread::JoinHandle<()>>,
    apps: Option<Vec<UApp>>,
    memo: Vec<usize>,
    status: Status,
    fresh: state::Freshness,
}

struct Menu {
    ui: Ui,
    tree: Vec<Node>,
    flat: Vec<FlatEntry>,
    tx: Sender<Msg>,
    /// `true` while we modify the field ourselves (no refresh).
    silent: Cell<bool>,
    /// `true` when a file chooser took focus: do not close.
    busy: Cell<bool>,
    /// "Confirm" latch: a second Enter starts neither a thread nor a pkexec
    /// terminal.
    confirm_latch: RefCell<Latch>,
    plan_gate: RefCell<PlanGate>,
    st: RefCell<St>,
    /// Muted labels of the displayed rows (updated in place when a state arrives,
    /// without rebuilding the list or losing the selection).
    hints: RefCell<Vec<gtk::Label>>,
    quick_busy: Cell<bool>,
    web_ok: bool,
}

pub fn run(start: Instant) -> glib::ExitCode {
    // Software (Cairo) renderer: for a text list it starts in ~60 ms and weighs
    // ~40 MB versus ~260 ms and ~137 MB with the default GL / Vulkan renderer
    // (measured). A value already provided by the user (`GSK_RENDERER=...`) is
    // respected. Called before any thread: safe. This setting is the menu's, not
    // that of the applications it launches: `exec` removes it from their
    // environment (same for the launcher's `LD_LIBRARY_PATH`).
    exec::init_child_env();
    exec::set_menu_var("GSK_RENDERER", "cairo");
    let app = gtk::Application::builder()
        .application_id(MENU_APP_ID)
        .build();
    if let Err(e) = gtk::init() {
        eprintln!("GTK: could not initialise ({e}).");
        return glib::ExitCode::FAILURE;
    }

    let cfg = Config::load();
    let close_on_unfocus = cfg.close_on_unfocus;
    app.connect_startup(move |_| {
        // A blinking cursor wakes GTK in a loop (redraw ~2 times per second): no
        // blinking, hence a real 0 % CPU idle.
        if let Some(settings) = gtk::Settings::default() {
            settings.set_gtk_cursor_blink(false);
        }
        // Read-only: the menu never writes to `~/.config` on open (no
        // `ensure_user_files`).
        let Some(display) = gdk::Display::default() else {
            return;
        };
        let css = format!("{}\n{}", theme::css(&cfg.theme), style::css(&cfg.theme));
        pop_tools_ui::install_css(&display, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        let style = config::style_file();
        if style.exists() {
            pop_tools_ui::install_user_css(&display, &style);
        }
    });

    app.connect_activate(move |app| {
        if let Some(w) = app.windows().first() {
            w.close();
            return;
        }
        Menu::open(app, start, close_on_unfocus);
    });

    app.run_with_args::<&str>(&[])
}

impl Menu {
    fn open(app: &gtk::Application, start: Instant, close_on_unfocus: bool) {
        let tree = tree::build(&RealEnv);
        let flat = tree::flatten(&tree);
        let ui = Self::build_ui(app);
        let window = ui.window.clone();
        let entry = ui.entry.clone();
        let (tx, rx) = async_channel::unbounded::<Msg>();
        let menu = Self::new(ui, tree, flat, tx);

        menu.connect_widgets();
        menu.connect_window(close_on_unfocus);
        Self::spawn_receiver(&menu, rx);
        menu.connect_first_paint();

        menu.refresh();
        super::bench::install(&window, start, false);
        window.present();
        entry.grab_focus();
        #[cfg(debug_assertions)]
        menu.debug_script();
    }

    fn build_ui(app: &gtk::Application) -> Ui {
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title("System menu".to_string())
            .resizable(false)
            .decorated(false)
            .build();
        window.add_css_class("organizer-window");
        window.add_css_class("menu-window");
        #[cfg(feature = "layer-shell")]
        crate::ui::layer_shell::init_menu(&window);

        let vbox = gtk::Box::new(gtk::Orientation::Vertical, 8);
        vbox.set_size_request(WIDTH, HEIGHT);
        vbox.set_margin_top(14);
        vbox.set_margin_bottom(12);
        vbox.set_margin_start(14);
        vbox.set_margin_end(14);

        let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        head.add_css_class("menu-head");
        let back = gtk::Button::new();
        back.set_child(icons::widget("back", 18).as_ref());
        back.add_css_class("menu-back");
        back.set_focusable(false);
        back.set_tooltip_text(Some("Back"));
        let crumb = gtk::Label::new(None);
        crumb.set_xalign(0.0);
        crumb.set_hexpand(true);
        crumb.set_ellipsize(gtk::pango::EllipsizeMode::End);
        crumb.add_css_class("menu-crumb");
        head.append(&back);
        head.append(&crumb);

        let entry = gtk::Entry::new();
        entry.set_hexpand(true);
        entry.add_css_class("menu-search");

        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::Single);
        list.set_activate_on_single_click(true);
        list.set_can_focus(false);

        let scroll = gtk::ScrolledWindow::new();
        scroll.set_vexpand(true);
        scroll.set_hscrollbar_policy(gtk::PolicyType::Never);
        scroll.set_child(Some(&list));

        list.add_css_class("menu-list");

        // A single truncated line: a long error message must not enlarge the window
        // (the full text is in a tooltip).
        let footer = gtk::Label::new(None);
        footer.set_xalign(0.0);
        footer.set_ellipsize(gtk::pango::EllipsizeMode::End);
        footer.add_css_class("menu-footer");

        vbox.append(&head);
        vbox.append(&entry);
        vbox.append(&scroll);
        vbox.append(&footer);
        window.set_child(Some(&vbox));

        Ui {
            window,
            entry,
            scroll,
            list,
            crumb,
            back,
            footer,
        }
    }

    fn new(ui: Ui, tree: Vec<Node>, flat: Vec<FlatEntry>, tx: Sender<Msg>) -> Rc<Self> {
        Rc::new(Menu {
            ui,
            tree,
            flat,
            tx,
            silent: Cell::new(false),
            busy: Cell::new(false),
            confirm_latch: RefCell::new(Latch::default()),
            plan_gate: RefCell::new(PlanGate::default()),
            st: RefCell::new(St {
                nav: Nav::default(),
                rows: Vec::new(),
                search: SearchState::Idle,
                ctl: SearchCtl::default(),
                debounce: None,
                cancel: Arc::new(AtomicBool::new(false)),
                worker: None,
                probe_workers: Vec::new(),
                apps: None,
                memo: Vec::new(),
                status: Status::default(),
                fresh: state::Freshness::default(),
            }),
            hints: RefCell::new(Vec::new()),
            quick_busy: Cell::new(false),
            web_ok: tree::Env::has_bin(&RealEnv, "xdg-open"),
        })
    }

    fn connect_widgets(self: &Rc<Self>) {
        let menu = self;
        let (entry, back, list) = (&menu.ui.entry, &menu.ui.back, &menu.ui.list);
        let m = menu.clone();
        entry.connect_changed(move |_| m.on_query_changed());
        let m = menu.clone();
        entry.connect_activate(move |_| m.activate_selected());
        let m = menu.clone();
        back.connect_clicked(move |_| m.go_back());
        let m = menu.clone();
        list.connect_row_selected(move |_, _| m.update_footer());
        let m = menu.clone();
        list.connect_row_activated(move |_, row| {
            if let Ok(idx) = usize::try_from(row.index()) {
                m.activate_row(idx);
            }
        });
    }

    fn connect_window(self: &Rc<Self>, close_on_unfocus: bool) {
        let menu = self;
        let window = &menu.ui.window;
        let m = menu.clone();
        window.connect_close_request(move |_| {
            m.shutdown();
            glib::Propagation::Proceed
        });

        let key = gtk::EventControllerKey::new();
        key.set_propagation_phase(gtk::PropagationPhase::Capture);
        let m = menu.clone();
        key.connect_key_pressed(move |_, keyval, keycode, state| m.on_key(keyval, keycode, state));
        window.add_controller(key);

        // Focus loss => close (like a launcher), except during a file chooser.
        // Short delay: focus can transit. Like the grid, this behaviour follows the
        // "Hide on outside click" setting (`close_on_unfocus`).
        if close_on_unfocus {
            let m = menu.clone();
            window.connect_notify_local(Some("is-active"), move |w, _| {
                if w.is_active() {
                    return;
                }
                let m = m.clone();
                glib::timeout_add_local_once(Duration::from_millis(150), move || {
                    if !m.busy.get() && !m.ui.window.is_active() {
                        m.ui.window.close();
                    }
                });
            });
        }
    }

    fn spawn_receiver(menu: &Rc<Self>, rx: async_channel::Receiver<Msg>) {
        let weak = Rc::downgrade(menu);
        glib::spawn_future_local(async move {
            while let Ok(msg) = rx.recv().await {
                let Some(m) = weak.upgrade() else { break };
                m.on_msg(msg);
            }
        });
    }

    fn connect_first_paint(self: &Rc<Self>) {
        let menu = self;
        let m = menu.clone();
        menu.ui.window.connect_map(move |w| {
            let Some(clock) = w.frame_clock() else { return };
            let m = m.clone();
            let once = Cell::new(false);
            clock.connect_after_paint(move |_| {
                if !once.replace(true) {
                    let m = m.clone();
                    glib::idle_add_local_once(move || m.start_probes());
                }
            });
        });
    }

    /// Development tool (debug binary only): replays `ORGANIZER_MENU_DEMO`
    /// (tokens separated by `;`: `open:<id>`, `q:<text>`, `down`, `up`, `back`),
    /// writes `ORGANIZER_MENU_SHOT` as PNG then quits. Used to see the rendering
    /// without Broadway or a real screenshot.
    #[cfg(debug_assertions)]
    fn debug_script(self: &Rc<Self>) {
        let (Ok(script), Ok(shot)) = (
            std::env::var("ORGANIZER_MENU_DEMO"),
            std::env::var("ORGANIZER_MENU_SHOT"),
        ) else {
            return;
        };
        let me = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(900), move || {
            for tok in script.split(';').map(str::trim).filter(|t| !t.is_empty()) {
                match tok.split_once(':') {
                    Some(("open", id)) => me.debug_open(id),
                    Some(("q", text)) => me.ui.entry.set_text(text),
                    _ => match tok {
                        "down" => me.move_selection(1, true),
                        "up" => me.move_selection(-1, true),
                        "back" => me.go_back(),
                        "enter" => me.activate_selected(),
                        _ => eprintln!("[demo] unknown token: {tok}"),
                    },
                }
            }
            let me2 = me.clone();
            glib::timeout_add_local_once(Duration::from_millis(1200), move || {
                me2.debug_shot(&shot);
                if let Some(app) = me2.ui.window.application() {
                    app.quit();
                }
            });
        });
    }

    #[cfg(debug_assertions)]
    fn debug_open(self: &Rc<Self>, id: &str) {
        fn find(nodes: &[Node], id: &str, path: &mut Vec<usize>) -> bool {
            for (i, n) in nodes.iter().enumerate() {
                path.push(i);
                if n.id == id {
                    return true;
                }
                if let Kind::Submenu(c) = &n.kind {
                    if find(c, id, path) {
                        return true;
                    }
                }
                path.pop();
            }
            false
        }
        let mut path = Vec::new();
        if find(&self.tree, id, &mut path) {
            for end in 1..=path.len() {
                if let Some(Node {
                    kind: Kind::Submenu(_),
                    ..
                }) = node_at(&self.tree, &path[..end])
                {
                    self.push(View::Level(path[..end].to_vec()));
                }
            }
        }
    }

    #[cfg(debug_assertions)]
    fn debug_shot(&self, path: &str) {
        let w = &self.ui.window;
        let paintable = gtk::WidgetPaintable::new(Some(w));
        let snap = gtk::Snapshot::new();
        paintable.snapshot(&snap, f64::from(w.width()), f64::from(w.height()));
        let Some(node) = snap.to_node() else { return };
        let Some(renderer) = w.renderer() else { return };
        let tex = renderer.render_texture(node, None);
        if let Err(e) = tex.save_to_png(path) {
            eprintln!("[demo] png : {e}");
        }
    }

    fn on_key(
        self: &Rc<Self>,
        key: gdk::Key,
        keycode: u32,
        state: gdk::ModifierType,
    ) -> glib::Propagation {
        let empty = self.ui.entry.text().is_empty();
        if state.contains(gdk::ModifierType::ALT_MASK) {
            if let Some(n) = digit_index(key, keycode) {
                if self.numbered() && empty {
                    self.activate_row(n);
                }
                return glib::Propagation::Stop;
            }
            return glib::Propagation::Proceed;
        }
        match key {
            gdk::Key::Escape => {
                if empty {
                    self.go_back();
                } else {
                    self.reset_view(None);
                }
                glib::Propagation::Stop
            }
            gdk::Key::Down => {
                self.move_selection(1, true);
                glib::Propagation::Stop
            }
            gdk::Key::Up => {
                self.move_selection(-1, true);
                glib::Propagation::Stop
            }
            gdk::Key::Page_Down => {
                self.move_selection(PAGE_ROWS, false);
                glib::Propagation::Stop
            }
            gdk::Key::Page_Up => {
                self.move_selection(-PAGE_ROWS, false);
                glib::Propagation::Stop
            }
            // Home / End: first and last row, while the field is empty (otherwise they
            // move the input cursor).
            gdk::Key::Home | gdk::Key::KP_Home if empty => {
                self.move_selection(-i32::MAX / 2, false);
                glib::Propagation::Stop
            }
            gdk::Key::End | gdk::Key::KP_End if empty => {
                self.move_selection(i32::MAX / 2, false);
                glib::Propagation::Stop
            }
            gdk::Key::Left | gdk::Key::KP_Left if empty => {
                if self.st.borrow().nav.depth() > 0 {
                    self.go_back();
                }
                glib::Propagation::Stop
            }
            gdk::Key::Right | gdk::Key::KP_Right if self.cursor_at_end() => {
                if self.selected_chevron() {
                    self.activate_selected();
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                }
            }
            gdk::Key::BackSpace if empty => {
                // Empty field: back to the previous level (without closing at the root,
                // unlike Esc).
                if self.st.borrow().nav.depth() > 0 {
                    self.go_back();
                }
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    }

    fn cursor_at_end(&self) -> bool {
        let len = self.ui.entry.text().chars().count();
        usize::try_from(self.ui.entry.position()).is_ok_and(|p| p >= len)
    }

    fn selected_chevron(&self) -> bool {
        self.selected_chevron_in(&self.st.borrow().rows)
    }

    fn numbered(&self) -> bool {
        matches!(self.st.borrow().nav.current(), View::Level(_))
    }

    fn go_back(self: &Rc<Self>) {
        let popped = self.st.borrow_mut().nav.back();
        // Leaving "Confirm" cancels the preparation in progress and rearms the
        // latch: a later uninstall must not be ignored.
        self.plan_gate.borrow_mut().cancel();
        self.confirm_latch.borrow_mut().release();
        if popped {
            let memo = self.st.borrow_mut().memo.pop();
            self.reset_view(memo);
        } else {
            self.ui.window.close();
        }
    }

    /// Moves the selection among activatable rows. `wrap`: wraps at the ends
    /// (arrows); otherwise stops at the edge (pages, home, end).
    fn move_selection(&self, delta: i32, wrap: bool) {
        let st = self.st.borrow();
        let selectable: Vec<usize> = st
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.target != Target::Info)
            .map(|(i, _)| i)
            .collect();
        if selectable.is_empty() {
            return;
        }
        let current = self
            .ui
            .list
            .selected_row()
            .and_then(|r| usize::try_from(r.index()).ok());
        let pos = current
            .and_then(|c| selectable.iter().position(|&i| i == c))
            .unwrap_or(0);
        let next = step(pos, delta, selectable.len(), wrap);
        if let Some(row) = self.ui.list.row_at_index(selectable[next] as i32) {
            self.ui.list.select_row(Some(&row));
            self.scroll_to(&row);
        }
    }

    fn scroll_to(&self, row: &gtk::ListBoxRow) {
        let Some(bounds) = row.compute_bounds(&self.ui.list) else {
            return;
        };
        let adj = self.ui.scroll.vadjustment();
        let (top, bottom) = (bounds.y() as f64, (bounds.y() + bounds.height()) as f64);
        if top < adj.value() {
            adj.set_value(top);
        } else if bottom > adj.value() + adj.page_size() {
            adj.set_value(bottom - adj.page_size());
        }
    }

    /// Clears the field (without triggering a search), cancels the current
    /// search and redraws the current view, selecting row `select` (otherwise the
    /// first activatable one).
    fn reset_view(self: &Rc<Self>, select: Option<usize>) {
        {
            let mut st = self.st.borrow_mut();
            if let Some(id) = st.debounce.take() {
                id.remove();
            }
            st.ctl.reset();
            st.cancel.store(true, Ordering::Relaxed);
            st.search = SearchState::Idle;
        }
        self.silent.set(true);
        self.ui.entry.set_text("");
        self.silent.set(false);
        self.refresh_select(select);
    }

    fn push(self: &Rc<Self>, view: View) {
        let here = self
            .ui
            .list
            .selected_row()
            .and_then(|r| usize::try_from(r.index()).ok())
            .unwrap_or(0);
        {
            let mut st = self.st.borrow_mut();
            st.memo.push(here);
            st.nav.push(view);
        }
        self.reset_view(None);
    }

    fn refresh(self: &Rc<Self>) {
        self.refresh_select(None);
    }

    fn refresh_select(self: &Rc<Self>, select: Option<usize>) {
        let query = self.ui.entry.text().to_string();
        let (rows, placeholder, parts, depth) = {
            let st = self.st.borrow();
            let view = st.nav.current();
            let rows = match view {
                View::Level(path) => nav::with_smart(
                    nav::level_rows(&self.tree, &self.flat, path, &query, &st.status),
                    &query,
                    self.web_ok,
                ),
                View::Search(_) => nav::search_rows(&st.search),
                View::Uninstall => nav::uninstall_rows(st.apps.as_deref().unwrap_or(&[]), &query),
                View::Confirm { prompt, .. } => nav::confirm_rows(prompt),
            };
            let parts = nav::crumb_parts(&st.nav, &self.tree);
            (rows, nav::placeholder(view), parts, st.nav.depth())
        };
        self.ui.entry.set_placeholder_text(Some(&placeholder));
        self.ui.crumb.set_markup(&crumb_markup(&parts));
        // Always present (no layout jump), inert and dimmed at the root (no
        // opacity: the Broadway backend gets it wrong).
        self.ui.back.set_sensitive(depth > 0);
        self.render(rows, select);
        self.update_footer();
    }

    fn render(&self, rows: Vec<Row>, select: Option<usize>) {
        self.ui.list.remove_all();
        let numbered = self.numbered() && self.ui.entry.text().is_empty();
        let has_icons = rows.iter().any(|r| !r.icon.is_empty());
        let mut hints = Vec::with_capacity(rows.len());
        for (i, r) in rows.iter().enumerate() {
            let row = gtk::ListBoxRow::new();
            row.add_css_class("menu-row");
            let hbox = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            if has_icons {
                if r.icon.is_empty() {
                    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                    spacer.set_size_request(ICON_PX, ICON_PX);
                    hbox.append(&spacer);
                } else if let Some(icon) = icons::widget(r.icon, ICON_PX) {
                    icon.add_css_class("menu-icon");
                    hbox.append(&icon);
                }
            }
            let label = gtk::Label::new(Some(&r.label));
            label.set_xalign(0.0);
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            label.add_css_class("menu-label");
            hbox.append(&label);
            // Always present (even empty): a state arriving later fills it in place.
            let hint = gtk::Label::new(Some(&r.hint));
            hint.set_xalign(1.0);
            hint.set_hexpand(true);
            hint.set_ellipsize(gtk::pango::EllipsizeMode::End);
            hint.add_css_class("menu-hint");
            hbox.append(&hint);
            hints.push(hint);
            if numbered && i < 10 && r.target != Target::Info {
                let key = gtk::Label::new(Some(&digit_label(i)));
                key.add_css_class("menu-key");
                key.set_valign(gtk::Align::Center);
                hbox.append(&key);
            }
            if r.chevron {
                if let Some(chev) = icons::widget("next", 14) {
                    chev.add_css_class("menu-chev");
                    hbox.append(&chev);
                }
            }
            if r.target == Target::Info {
                row.set_selectable(false);
                row.set_activatable(false);
                row.add_css_class("menu-info");
            } else {
                let motion = gtk::EventControllerMotion::new();
                let list = self.ui.list.clone();
                let weak = row.downgrade();
                motion.connect_motion(move |_, _, _| {
                    if let Some(row) = weak.upgrade() {
                        if !row.is_selected() {
                            list.select_row(Some(&row));
                        }
                    }
                });
                row.add_controller(motion);
            }
            row.set_child(Some(&hbox));
            self.ui.list.append(&row);
        }
        *self.hints.borrow_mut() = hints;
        let wanted = select
            .filter(|&i| rows.get(i).is_some_and(|r| r.target != Target::Info))
            .or(nav::default_selection(&rows));
        self.st.borrow_mut().rows = rows;
        if let Some(i) = wanted {
            if let Some(row) = self.ui.list.row_at_index(i as i32) {
                self.ui.list.select_row(Some(&row));
                if select.is_some() {
                    self.scroll_to(&row);
                }
            }
        }
        if select.is_none() {
            self.ui.scroll.vadjustment().set_value(0.0);
        }
    }

    fn update_footer(&self) {
        let text = {
            let st = self.st.borrow();
            let ctx = nav::FooterCtx {
                depth: st.nav.depth(),
                has_query: !self.ui.entry.text().is_empty(),
                on_submenu: self.selected_chevron_in(&st.rows),
                numbered: matches!(st.nav.current(), View::Level(_)),
            };
            nav::footer_keys(st.nav.current(), ctx)
        };
        self.set_footer(&text, false);
    }

    fn selected_chevron_in(&self, rows: &[Row]) -> bool {
        self.ui
            .list
            .selected_row()
            .and_then(|r| usize::try_from(r.index()).ok())
            .and_then(|i| rows.get(i))
            .is_some_and(|r| r.chevron)
    }

    fn set_footer(&self, text: &str, error: bool) {
        self.ui.footer.set_text(text);
        self.ui.footer.set_tooltip_text(error.then_some(text));
        if error {
            self.ui.footer.add_css_class("menu-error");
        } else {
            self.ui.footer.remove_css_class("menu-error");
        }
    }

    fn on_query_changed(self: &Rc<Self>) {
        if self.silent.get() {
            return;
        }
        let kind = match self.st.borrow().nav.current() {
            View::Search(k) => Some(*k),
            _ => None,
        };
        match kind {
            Some(k) => self.schedule_search(k),
            None => self.refresh(),
        }
    }

    fn schedule_search(self: &Rc<Self>, kind: SearchKind) {
        let query = self.ui.entry.text().to_string();
        let gen = {
            let mut st = self.st.borrow_mut();
            if let Some(id) = st.debounce.take() {
                id.remove();
            }
            let gen = st.ctl.invalidate();
            st.cancel.store(true, Ordering::Relaxed);
            if search::search_cmd(kind, &query).is_none() {
                st.search = SearchState::Idle;
                st.ctl.clear_result();
                drop(st);
                self.refresh();
                return;
            }
            // Keep old results displayed while typing (no flicker); "Searching..." only
            // if there are none. They are not installable while the field differs from
            // their query (see `SearchCtl::can_install`).
            if !matches!(st.search, SearchState::Done(_)) {
                st.search = SearchState::Pending;
            }
            gen
        };
        self.refresh();

        let me = self.clone();
        let id = glib::timeout_add_local_once(
            Duration::from_millis(u64::from(search::DEBOUNCE_MS)),
            move || {
                me.st.borrow_mut().debounce = None;
                me.start_search(Job { gen, kind, query });
            },
        );
        self.st.borrow_mut().debounce = Some(id);
    }

    fn start_search(self: &Rc<Self>, job: Job) {
        let Some(job) = self.st.borrow_mut().ctl.request(job) else {
            return;
        };
        self.spawn_search(job);
    }

    fn spawn_search(&self, job: Job) {
        let tx = self.tx.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        self.st.borrow_mut().cancel = cancel.clone();
        let handle = std::thread::spawn(move || {
            let res = search::run_search(job.kind, &job.query, &cancel);
            let _ = tx.send_blocking(Msg::Search {
                gen: job.gen,
                kind: job.kind,
                query: job.query,
                res,
            });
        });
        self.st.borrow_mut().worker = Some(handle);
    }

    /// Closing: kills the `apt-cache` / `flatpak` child still running (by its
    /// token, never by pattern) and gives the thread time to do so, since the menu
    /// process ends right after.
    fn shutdown(&self) {
        // In-flight state reads kill their child (stuck `wpctl`, `nmcli`...);
        // quick actions, on the other hand, run to completion.
        state::request_shutdown();
        let workers: Vec<_> = {
            let mut st = self.st.borrow_mut();
            if let Some(id) = st.debounce.take() {
                id.remove();
            }
            st.cancel.store(true, Ordering::Relaxed);
            st.worker
                .take()
                .into_iter()
                .chain(st.probe_workers.drain(..))
                .collect()
        };
        let deadline = Instant::now() + Duration::from_millis(300);
        while workers.iter().any(|h| !h.is_finished()) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn on_msg(self: &Rc<Self>, msg: Msg) {
        match msg {
            Msg::Search {
                gen,
                kind,
                query,
                res,
            } => {
                let (accepted, next) = {
                    let mut st = self.st.borrow_mut();
                    let viewing = match st.nav.current() {
                        View::Search(k) => Some(*k),
                        _ => None,
                    };
                    let done = st.ctl.complete(gen, kind, &query, viewing);
                    if done.accepted {
                        st.search = match res {
                            Ok(p) => SearchState::Done(p),
                            Err(e) => SearchState::Failed(e),
                        };
                    }
                    (done.accepted, done.next)
                };
                if accepted {
                    self.refresh();
                }
                if let Some(job) = next {
                    self.spawn_search(job);
                }
            }
            Msg::State { probe, gen, fresh } => {
                let mut st = self.st.borrow_mut();
                if !st.fresh.accepts(probe, gen) {
                    return;
                }
                st.status.merge(fresh);
                drop(st);
                self.apply_state();
            }
            Msg::Quick { q, res, fresh } => {
                self.quick_busy.set(false);
                {
                    let nmcli = tree::Env::has_bin(&RealEnv, "nmcli");
                    let mut st = self.st.borrow_mut();
                    for (probe, reading) in fresh {
                        st.status.replace(probe, reading, nmcli);
                    }
                }
                self.apply_state();
                match res {
                    Ok(()) => {
                        let text = q.feedback(&self.st.borrow().status);
                        self.set_footer(&text, false);
                    }
                    Err(e) => self.fail(&format!("Error: {e}")),
                }
            }
            Msg::Plan { gen, res } => {
                let on_confirm = matches!(
                    self.st.borrow().nav.current(),
                    View::Confirm {
                        then: Pending::Uninstall(_),
                        ..
                    }
                );
                if !self.plan_gate.borrow_mut().accept(gen, on_confirm) {
                    return;
                }
                match res {
                    Ok(UninstallPlan::Command { argv, .. }) => self.run_terminal(vec![argv]),
                    Ok(UninstallPlan::LocalFile(_)) => self.fail(
                        "This application is not managed by any package: delete it from the grid.",
                    ),
                    Err(e) => self.fail(&e),
                }
            }
        }
    }

    fn activate_selected(self: &Rc<Self>) {
        if let Some(row) = self.ui.list.selected_row() {
            if let Ok(idx) = usize::try_from(row.index()) {
                self.activate_row(idx);
            }
        }
    }

    fn activate_row(self: &Rc<Self>, idx: usize) {
        let (target, view) = {
            let st = self.st.borrow();
            (
                st.rows.get(idx).map(|r| r.target.clone()),
                st.nav.current().clone(),
            )
        };
        let Some(target) = target else { return };
        match target {
            Target::Info => {}
            Target::Node(path) => self.activate_node(&path),
            Target::Pkg(i) => {
                let View::Search(kind) = view else { return };
                // The displayed result may date from a previous query (typing in progress,
                // search not back yet): only install what answers the field's current text.
                let text = self.ui.entry.text();
                if !self.st.borrow().ctl.can_install(&text) {
                    self.set_footer("Results being updated…", true);
                    return;
                }
                let pkg = match &self.st.borrow().search {
                    SearchState::Done(p) => p.get(i).cloned(),
                    _ => None,
                };
                match pkg.and_then(|p| search::install_cmd(kind, &p)) {
                    Some(cmd) => self.run_terminal(vec![cmd]),
                    None => self.set_footer("Invalid package.", true),
                }
            }
            Target::App(i) => {
                let app = self
                    .st
                    .borrow()
                    .apps
                    .as_ref()
                    .and_then(|a| a.get(i).cloned());
                if let Some(app) = app {
                    let prompt = tf("Uninstall “{name}”?", &[("name", &app.name)]);
                    self.push(View::Confirm {
                        prompt,
                        then: Pending::Uninstall(app),
                    });
                }
            }
            Target::Calc(text) => self.copy_result(&text),
            Target::Web(q) => match exec::spawn_detached(&smart::web_cmd(&q)) {
                Ok(()) => self.ui.window.close(),
                Err(e) => self.fail(&format!("Error: {e}")),
            },
            Target::ConfirmNo => self.go_back(),
            Target::ConfirmYes => {
                if let View::Confirm { then, .. } = view {
                    self.confirmed(then);
                }
            }
        }
    }

    fn activate_node(self: &Rc<Self>, path: &[usize]) {
        let Some(node) = node_at(&self.tree, path) else {
            return;
        };
        match &node.kind {
            Kind::Submenu(_) => self.push(View::Level(path.to_vec())),
            Kind::Action(a) => {
                let a = a.clone();
                self.dispatch(&a);
            }
        }
    }

    fn dispatch(self: &Rc<Self>, action: &Action) {
        match action {
            Action::Search(kind) => self.push(View::Search(*kind)),
            Action::UninstallList => {
                self.ensure_apps();
                self.push(View::Uninstall);
            }
            Action::PickPackageFile => self.pick_file(),
            Action::Quick(q) => self.run_quick(*q),
            Action::SetDark(None) => self.toggle_dark(),
            Action::Confirm { prompt, then } => self.push(View::Confirm {
                prompt: prompt.to_string(),
                then: Pending::Act((**then).clone()),
            }),
            other => self.run(other),
        }
    }

    fn run(&self, action: &Action) {
        match exec::run_simple(action, &RealEnv) {
            Ok(()) => self.ui.window.close(),
            Err(e) => self.fail(&format!("Error: {e}")),
        }
    }

    /// Copies a calculation result. With `wl-copy` (which keeps the selection
    /// after we exit) the menu closes; otherwise the GTK clipboard is used and the
    /// menu stays open, because the Wayland selection disappears with it if no
    /// clipboard manager takes it over.
    fn copy_result(self: &Rc<Self>, text: &str) {
        if tree::Env::has_bin(&RealEnv, "wl-copy") {
            let argv = ["wl-copy".to_string(), "--".to_string(), text.to_string()];
            match exec::spawn_detached(&argv) {
                Ok(()) => self.ui.window.close(),
                Err(e) => self.fail(&format!("Error: {e}")),
            }
            return;
        }
        let clipboard = self.ui.window.clipboard();
        clipboard.set_text(text);
        clipboard.store_async(glib::Priority::DEFAULT, gio::Cancellable::NONE, |_| {});
        self.set_footer(
            &tf("Copied: {r} (keep the menu open to paste)", &[("r", text)]),
            false,
        );
    }

    fn start_probes(&self) {
        let gen = self.st.borrow().fresh.current();
        for probe in state::probes(&RealEnv) {
            let tx = self.tx.clone();
            let handle = std::thread::spawn(move || {
                let fresh = probe.run(&RealEnv, state::PROBE_TIMEOUT);
                let _ = tx.send_blocking(Msg::State { probe, gen, fresh });
            });
            self.st.borrow_mut().probe_workers.push(handle);
        }
    }

    fn apply_state(self: &Rc<Self>) {
        let rows = {
            let st = self.st.borrow();
            let View::Level(path) = st.nav.current() else {
                return;
            };
            if !self.ui.entry.text().is_empty() {
                return;
            }
            nav::level_rows(&self.tree, &self.flat, path, "", &st.status)
        };
        let hints = self.hints.borrow();
        if hints.len() != rows.len() {
            return;
        }
        for (label, row) in hints.iter().zip(&rows) {
            if label.text() != row.hint {
                label.set_text(&row.hint);
            }
        }
        drop(hints);
        self.st.borrow_mut().rows = rows;
    }

    fn run_quick(self: &Rc<Self>, q: Quick) {
        if self.quick_busy.replace(true) {
            return;
        }
        self.set_footer("Working…", false);
        self.st.borrow_mut().fresh.begin_action(&q.refresh_probes());
        let mut status = self.st.borrow().status.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let env = RealEnv;
            let mut plan = quick::plan(q, &status, &env);
            if plan == Err(PlanError::NeedState) {
                if let Some(p) = q.probe() {
                    status.merge(p.run(&env, std::time::Duration::from_millis(1000)));
                    plan = quick::plan(q, &status, &env);
                }
            }
            let res = match plan {
                Ok(p) => quick::execute(&p),
                Err(PlanError::NeedState) => Err("Unknown state, try again.".to_string()),
                Err(PlanError::Unavailable) => Err("Tool unavailable.".to_string()),
            };
            // Re-read only after a success; a failed re-read makes the field unknown
            // (never the old value).
            let fresh = if res.is_ok() {
                let available = state::probes(&env);
                q.refresh_probes()
                    .into_iter()
                    .map(|p| {
                        let reading = if p == state::Probe::Files || available.contains(&p) {
                            p.run(&env, state::PROBE_TIMEOUT)
                        } else {
                            Status::default()
                        };
                        (p, reading)
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let _ = tx.send_blocking(Msg::Quick { q, res, fresh });
        });
    }

    fn toggle_dark(self: &Rc<Self>) {
        match exec::run_simple(&Action::SetDark(None), &RealEnv) {
            Ok(()) => {
                self.st
                    .borrow_mut()
                    .fresh
                    .begin_action(&[state::Probe::Files]);
                let fresh = state::Probe::Files.run(&RealEnv, state::PROBE_TIMEOUT);
                let dark = fresh.dark;
                self.st
                    .borrow_mut()
                    .status
                    .replace(state::Probe::Files, fresh, true);
                self.apply_state();
                let shown = match dark {
                    Some(true) => "On".to_string(),
                    Some(false) => "Off".to_string(),
                    None => "?".to_string(),
                };
                self.set_footer(&format!("Dark theme : {shown}"), false);
            }
            Err(e) => self.fail(&format!("Error: {e}")),
        }
    }

    fn fail(&self, text: &str) {
        self.confirm_latch.borrow_mut().release();
        self.set_footer(text, true);
    }

    fn run_terminal(&self, steps: Vec<tree::Cmd>) {
        match exec::run_in_terminal(&steps, &RealEnv) {
            Ok(()) => self.ui.window.close(),
            Err(e) => self.fail(&format!("Error: {e}")),
        }
    }

    fn confirmed(self: &Rc<Self>, then: Pending) {
        // Enter twice in a row on "Confirm": a single send (otherwise two pkexec
        // terminals).
        if !self.confirm_latch.borrow_mut().acquire() {
            return;
        }
        match then {
            Pending::Act(a) => self.run(&a),
            Pending::Uninstall(app) => {
                self.set_footer("Preparing…", false);
                let tx = self.tx.clone();
                let gen = self.plan_gate.borrow_mut().start();
                std::thread::spawn(move || {
                    let plan = appscan::uninstall_plan_for(
                        app.source,
                        app.source_ref.as_deref(),
                        &app.filename,
                    );
                    let _ = tx.send_blocking(Msg::Plan { gen, res: Ok(plan) });
                });
            }
        }
    }

    fn ensure_apps(&self) {
        if self.st.borrow().apps.is_some() {
            return;
        }
        let mut apps: Vec<UApp> = appscan::scan()
            .into_values()
            .map(|e| UApp {
                name: e.name,
                source: e.source,
                source_ref: e.source_ref,
                filename: e.filename,
            })
            .collect();
        apps.sort_by_key(|a| a.name.to_lowercase());
        self.st.borrow_mut().apps = Some(apps);
    }

    fn pick_file(self: &Rc<Self>) {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some("Packages (.deb, .flatpak, .snap)"));
        for ext in ["deb", "flatpak", "flatpakref", "snap"] {
            filter.add_suffix(ext);
        }
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        let dialog = gtk::FileDialog::new();
        dialog.set_title("Install a package file");
        dialog.set_filters(Some(&filters));
        self.busy.set(true);
        let m = self.clone();
        dialog.open(Some(&self.ui.window), gio::Cancellable::NONE, move |res| {
            m.busy.set(false);
            let Ok(file) = res else { return };
            let Some(path) = file.path() else { return };
            let path = path.display().to_string();
            match appscan::install_plan(&path) {
                Some((argv, _)) => m.run_terminal(vec![argv]),
                None => m.set_footer(
                    &tf(
                        "Unsupported format ({ext}).",
                        &[("ext", &appscan::display_extension(&path))],
                    ),
                    true,
                ),
            }
        });
    }
}

fn step(pos: usize, delta: i32, len: usize, wrap: bool) -> usize {
    let last = len as i64 - 1;
    let target = pos as i64 + i64::from(delta);
    if wrap {
        target.rem_euclid(len as i64) as usize
    } else {
        target.clamp(0, last) as usize
    }
}

/// First hardware code of the digit row (key `1`): evdev codes + 8,
/// identical under Wayland and X11 (`1`..`9` = 10..18, `0` = 19).
const DIGIT_ROW_FIRST: u32 = 10;
const DIGIT_ROW_LAST: u32 = 19;

/// Row index of a digit key: `1`->0 ... `9`->8, `0`->9.
///
/// The key **position** takes precedence (digit row): on an AZERTY keyboard,
/// Alt+1 produces `&` and not `1`, so the hardware code must be checked. The
/// character is still taken into account (numeric keypad, Alt+Shift+1 on AZERTY,
/// other layouts).
fn digit_index(key: gdk::Key, keycode: u32) -> Option<usize> {
    if (DIGIT_ROW_FIRST..=DIGIT_ROW_LAST).contains(&keycode) {
        return Some((keycode - DIGIT_ROW_FIRST) as usize);
    }
    match key.to_unicode()? {
        c @ '1'..='9' => Some(c as usize - '1' as usize),
        '0' => Some(9),
        _ => None,
    }
}

fn digit_label(i: usize) -> String {
    ((i + 1) % 10).to_string()
}

fn crumb_markup(parts: &[String]) -> String {
    let mut out = String::new();
    for (i, p) in parts.iter().enumerate() {
        let esc = glib::markup_escape_text(p);
        if i > 0 {
            out.push_str("  <span alpha=\"55%\">›</span>  ");
        }
        if i + 1 == parts.len() {
            out.push_str(&format!("<b>{esc}</b>"));
        } else {
            out.push_str(&format!("<span alpha=\"70%\">{esc}</span>"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_wraps_for_arrows_and_clamps_for_pages() {
        assert_eq!(step(0, -1, 5, true), 4);
        assert_eq!(step(4, 1, 5, true), 0);
        assert_eq!(step(0, -1, 5, false), 0);
        assert_eq!(step(2, 8, 5, false), 4);
        assert_eq!(step(2, -i32::MAX / 2, 5, false), 0);
        assert_eq!(step(0, 1, 1, true), 0);
    }

    #[test]
    fn digits_map_to_the_first_ten_rows() {
        assert_eq!(digit_index(gdk::Key::_1, 10), Some(0));
        assert_eq!(digit_index(gdk::Key::_9, 18), Some(8));
        assert_eq!(digit_index(gdk::Key::_0, 19), Some(9));
        assert_eq!(digit_index(gdk::Key::_1, 0), Some(0));
        assert_eq!(digit_index(gdk::Key::_0, 0), Some(9));
        assert_eq!(digit_index(gdk::Key::a, 38), None);
        assert_eq!(digit_index(gdk::Key::minus, 20), None, "neighbouring key");
        assert_eq!(digit_label(0), "1");
        assert_eq!(digit_label(9), "0");
    }

    #[test]
    fn digits_work_on_an_azerty_keyboard_with_or_without_shift() {
        let azerty = [
            gdk::Key::ampersand,
            gdk::Key::eacute,
            gdk::Key::quotedbl,
            gdk::Key::apostrophe,
            gdk::Key::parenleft,
            gdk::Key::minus,
            gdk::Key::egrave,
            gdk::Key::underscore,
            gdk::Key::ccedilla,
            gdk::Key::agrave,
        ];
        for (i, k) in azerty.into_iter().enumerate() {
            assert_eq!(digit_index(k, 10 + i as u32), Some(i), "{k:?}");
        }
        let digits = [
            gdk::Key::_1,
            gdk::Key::_2,
            gdk::Key::_3,
            gdk::Key::_4,
            gdk::Key::_5,
            gdk::Key::_6,
            gdk::Key::_7,
            gdk::Key::_8,
            gdk::Key::_9,
            gdk::Key::_0,
        ];
        for (i, k) in digits.into_iter().enumerate() {
            assert_eq!(digit_index(k, 10 + i as u32), Some(i), "{k:?}");
        }
        assert_eq!(digit_index(gdk::Key::ampersand, 0), None);
    }

    #[test]
    fn keypad_digits_use_their_character() {
        let keypad = [
            gdk::Key::KP_1,
            gdk::Key::KP_2,
            gdk::Key::KP_3,
            gdk::Key::KP_4,
            gdk::Key::KP_5,
            gdk::Key::KP_6,
            gdk::Key::KP_7,
            gdk::Key::KP_8,
            gdk::Key::KP_9,
        ];
        // evdev+8 codes of the keypad: 1->87, 2->88, 3->89, 4->83, 5->84, 6->85, 7->79, 8->80, 9->81.
        let codes = [87, 88, 89, 83, 84, 85, 79, 80, 81];
        for (i, (k, c)) in keypad.into_iter().zip(codes).enumerate() {
            assert_eq!(digit_index(k, c), Some(i), "{k:?}");
        }
        assert_eq!(digit_index(gdk::Key::KP_0, 90), Some(9));
    }

    #[test]
    fn crumb_markup_escapes_and_bolds_the_last_part() {
        let m = crumb_markup(&["Menu".into(), "A & B".into()]);
        assert!(m.contains("A &amp; B</b>"), "{m}");
        assert!(m.starts_with("<span"));
        assert_eq!(crumb_markup(&["Menu".into()]), "<b>Menu</b>");
    }
}
