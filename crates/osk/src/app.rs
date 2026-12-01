//! Wayland daemon: input method v2 (appearing on text fields), virtual keyboard, hand-drawn layer-shell surface, touch and mouse input.
//!
//! No polling: the `calloop` loop sleeps until an event (Wayland, D-Bus, signal) arrives; the only deadlines are key repeat, deferred hiding and releasing render memory after hiding.

use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use smithay_client_toolkit::reexports::client::protocol::{
    wl_output, wl_pointer, wl_seat, wl_shm, wl_surface, wl_touch,
};
use smithay_client_toolkit::reexports::client::{
    globals::{registry_queue_init, GlobalList},
    Connection, Dispatch, QueueHandle,
};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_compositor, delegate_layer, delegate_output, delegate_pointer, delegate_registry,
    delegate_seat, delegate_shm, delegate_touch,
    output::{OutputHandler, OutputState},
    reexports::calloop::{channel, generic::Generic, EventLoop, Interest, Mode, PostAction},
    reexports::calloop_wayland_source::WaylandSource,
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        pointer::{PointerEvent, PointerEventKind, PointerHandler},
        touch::TouchHandler,
        Capability, SeatHandler, SeatState,
    },
    shell::{
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
        WaylandSurface,
    },
    shm::{slot::SlotPool, Shm, ShmHandler},
};
use tabletd::config::Config;
use tiny_skia::Pixmap;

use crate::ime;
use crate::keymap::{self, LayoutId};
use crate::layout::{self, Page};
use crate::proto::input_method::{
    zwp_input_method_manager_v2::ZwpInputMethodManagerV2,
    zwp_input_method_v2::{self, ZwpInputMethodV2},
};
use crate::proto::virtual_keyboard::{
    zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1,
    zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
};
use crate::render::{self, Painter};
use crate::theme::Theme;
use crate::ui::{Emit, PointId, Ui};
use crate::vis::{Change, Visibility};

const BTN_LEFT: u32 = 0x110;
const MOUSE: PointId = -1;
/// Delay before releasing render memory (fonts, buffers) after hiding: long enough for a second show to be instant.
const TEARDOWN_DELAY: Duration = Duration::from_secs(30);

static SIGNAL_WRITE_FD: AtomicI32 = AtomicI32::new(-1);
static GOT_SIGNAL: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_sig: libc::c_int) {
    GOT_SIGNAL.store(true, Ordering::SeqCst);
    let fd = SIGNAL_WRITE_FD.load(Ordering::SeqCst);
    if fd >= 0 {
        let byte = [1u8];
        unsafe {
            libc::write(fd, byte.as_ptr() as *const libc::c_void, 1);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cmd {
    Show,
    Hide,
    Toggle,
    Quit,
    /// End-to-end test: types the key with the given label. Ignored unless the daemon was started with `POP_OSK_DEBUG=1`.
    Tap(String),
}

pub fn debug() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("POP_OSK_DEBUG").is_some())
}

/// Keyboard height (logical px): `pct` % of the screen, but never more than 46 % of its width (portrait screen: the keys would stay too tall).
pub fn keyboard_height(out_w: i32, out_h: i32, pct: u32) -> u32 {
    let by_pct = out_h.max(1) as f32 * pct as f32 / 100.0;
    let by_width = out_w.max(1) as f32 * 0.46;
    by_pct.min(by_width).max(160.0).round() as u32
}

struct Surf {
    layer: LayerSurface,
    w: u32,
    h: u32,
    scale: i32,
    configured: bool,
    output: Option<wl_output::WlOutput>,
}

#[derive(Default)]
struct ImPending {
    active: bool,
    activated: bool,
    purpose: u32,
    hint: u32,
    surrounding: Option<(String, u32)>,
}

struct Drawn {
    size: (u32, u32),
    scale: i32,
    views: Vec<crate::render::KeyView>,
}

struct Repeat {
    id: PointId,
    at: Instant,
}

pub struct App {
    registry_state: RegistryState,
    output_state: OutputState,
    seat_state: SeatState,
    shm: Shm,
    compositor: CompositorState,
    layer_shell: LayerShell,
    qh: QueueHandle<App>,

    im_mgr: Option<ZwpInputMethodManagerV2>,
    vk_mgr: Option<ZwpVirtualKeyboardManagerV1>,
    im: Option<ZwpInputMethodV2>,
    vk: Option<ZwpVirtualKeyboardV1>,
    pointer: Option<wl_pointer::WlPointer>,
    touch: Option<wl_touch::WlTouch>,
    seat_seen: bool,

    surf: Option<Surf>,
    pool: Option<SlotPool>,
    pixmap: Option<Pixmap>,
    drawn: Option<Drawn>,
    painter: Option<Painter>,
    shm_format: wl_shm::Format,
    swap_rb: bool,

    ui: Ui,
    theme: Theme,
    cfg: Config,
    vis: Visibility,
    visible: Arc<AtomicBool>,

    im_pending: ImPending,
    im_active: bool,
    im_serial: u32,
    purpose: u32,

    repeat: Option<Repeat>,
    repeat_delay: Duration,
    repeat_interval: Duration,
    teardown_at: Option<Instant>,
    start: Instant,
    exit: bool,
}

fn install_signal_handler() {
    unsafe {
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = on_signal as *const () as libc::sighandler_t;
        sa.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&mut sa.sa_mask);
        libc::sigaction(libc::SIGINT, &sa, std::ptr::null_mut());
        libc::sigaction(libc::SIGTERM, &sa, std::ptr::null_mut());
    }
}

fn make_signal_pipe() -> Result<OwnedFd, String> {
    let mut fds = [0i32; 2];
    let rc = unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) };
    if rc != 0 {
        return Err("pipe2 failed".into());
    }
    SIGNAL_WRITE_FD.store(fds[1], Ordering::SeqCst);
    if GOT_SIGNAL.load(Ordering::SeqCst) {
        let byte = [1u8];
        unsafe {
            libc::write(fds[1], byte.as_ptr() as *const libc::c_void, 1);
        }
    }
    Ok(unsafe { OwnedFd::from_raw_fd(fds[0]) })
}

fn build_ui(cfg: &Config) -> Result<Ui, String> {
    let names = keymap::system_names();
    let system = keymap::layout_list(&names, "auto")
        .into_iter()
        .next()
        .unwrap_or(LayoutId {
            layout: "us".into(),
            variant: String::new(),
        });
    let layouts = keymap::layout_list(&names, &cfg.osk_layout);
    Ui::new(names, &system, layouts, Page::Letters)
        .ok_or_else(|| "xkb keymap not found (xkb-data package?)".to_string())
}

pub fn run(
    show_now: bool,
    rx: channel::Channel<Cmd>,
    visible: Arc<AtomicBool>,
) -> Result<(), String> {
    install_signal_handler();

    let conn =
        Connection::connect_to_env().map_err(|e| format!("cannot connect to Wayland: {e}"))?;
    let (globals, mut event_queue) =
        registry_queue_init(&conn).map_err(|e| format!("registre Wayland : {e}"))?;
    let qh = event_queue.handle();

    let compositor = CompositorState::bind(&globals, &qh)
        .map_err(|e| format!("wl_compositor unavailable: {e}"))?;
    let layer_shell = LayerShell::bind(&globals, &qh)
        .map_err(|e| format!("zwlr_layer_shell_v1 unavailable: {e}"))?;
    let shm = Shm::bind(&globals, &qh).map_err(|e| format!("wl_shm unavailable: {e}"))?;

    let cfg = Config::load();
    let xkb_text = std::fs::read_to_string(keymap::cosmic_xkb_path()).unwrap_or_default();
    let (delay, interval) = keymap::parse_repeat(&xkb_text);

    let mut app = App {
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        seat_state: SeatState::new(&globals, &qh),
        shm,
        compositor,
        layer_shell,
        qh: qh.clone(),
        im_mgr: bind_opt(&globals, &qh),
        vk_mgr: bind_opt(&globals, &qh),
        im: None,
        vk: None,
        pointer: None,
        touch: None,
        seat_seen: false,
        surf: None,
        pool: None,
        pixmap: None,
        drawn: None,
        painter: None,
        shm_format: wl_shm::Format::Argb8888,
        swap_rb: true,
        ui: build_ui(&cfg)?,
        theme: Theme::load(cfg.osk_opacity as f32 / 100.0),
        cfg,
        vis: Visibility::default(),
        visible,
        im_pending: ImPending::default(),
        im_active: false,
        im_serial: 0,
        purpose: 0,
        repeat: None,
        repeat_delay: Duration::from_millis(delay),
        repeat_interval: Duration::from_millis(interval),
        teardown_at: None,
        start: Instant::now(),
        exit: false,
    };

    event_queue
        .roundtrip(&mut app)
        .map_err(|e| format!("initial roundtrip: {e}"))?;
    if app.shm.formats().contains(&wl_shm::Format::Abgr8888) {
        app.shm_format = wl_shm::Format::Abgr8888;
        app.swap_rb = false;
    }
    if app.im_mgr.is_none() {
        eprintln!(
            "[pop-osk] zwp_input_method_manager_v2 missing: no automatic appearance, \
             manual button only"
        );
    }
    if app.vk_mgr.is_none() {
        eprintln!("[pop-osk] zwp_virtual_keyboard_manager_v1 missing: only text (input method) will be typed");
    }
    // The roundtrip delivered `new_seat`: the input method and virtual keyboard are created; wait for a possible `unavailable`.
    event_queue
        .roundtrip(&mut app)
        .map_err(|e| format!("roundtrip : {e}"))?;

    if debug() {
        eprintln!(
            "[pop-osk] input method: {}; virtual keyboard: {}; shm format: {:?}",
            app.im.is_some(),
            app.vk.is_some(),
            app.shm_format
        );
    }
    let mut event_loop: EventLoop<App> =
        EventLoop::try_new().map_err(|e| format!("calloop : {e}"))?;
    let handle = event_loop.handle();
    WaylandSource::new(conn.clone(), event_queue)
        .insert(handle.clone())
        .map_err(|e| format!("source Wayland : {e}"))?;

    let read_fd = make_signal_pipe()?;
    handle
        .insert_source(
            Generic::new(read_fd, Interest::READ, Mode::Level),
            |_, _, app: &mut App| {
                app.exit = true;
                Ok(PostAction::Continue)
            },
        )
        .map_err(|e| format!("signal source: {e}"))?;
    handle
        .insert_source(rx, |event, _, app: &mut App| {
            if let channel::Event::Msg(cmd) = event {
                app.command(cmd);
            }
        })
        .map_err(|e| format!("source D-Bus : {e}"))?;

    if show_now {
        app.command(Cmd::Show);
    }

    while !app.exit && !GOT_SIGNAL.load(Ordering::SeqCst) {
        let timeout = app.next_timeout();
        if let Err(e) = event_loop.dispatch(timeout, &mut app) {
            eprintln!("[pop-osk] event loop: {e}");
            break;
        }
        app.tick();
    }

    app.hide_surface();
    if let Some(im) = app.im.take() {
        im.destroy();
    }
    if let Some(vk) = app.vk.take() {
        vk.destroy();
    }
    let _ = conn.flush();
    Ok(())
}

fn bind_opt<I, D>(globals: &GlobalList, qh: &QueueHandle<D>) -> Option<I>
where
    I: smithay_client_toolkit::reexports::client::Proxy + 'static,
    D: Dispatch<I, ()> + 'static,
{
    globals.bind(qh, 1..=1, ()).ok()
}

impl App {
    fn now_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    fn next_timeout(&self) -> Option<Duration> {
        let now = Instant::now();
        let mut best: Option<Instant> = None;
        let mut consider = |t: Instant| best = Some(best.map_or(t, |b| b.min(t)));
        if let Some(r) = &self.repeat {
            consider(r.at);
        }
        if let Some(t) = self.teardown_at {
            consider(t);
        }
        if let Some(ms) = self.vis.deadline() {
            consider(self.start + Duration::from_millis(ms));
        }
        best.map(|t| t.saturating_duration_since(now))
    }

    fn tick(&mut self) {
        let now = Instant::now();
        if let Some(r) = &self.repeat {
            if now >= r.at {
                let id = r.id;
                let emits = self.ui.repeat(id);
                if emits.is_empty() {
                    self.repeat = None;
                } else {
                    self.execute(emits);
                    self.repeat = Some(Repeat {
                        id,
                        at: now + self.repeat_interval,
                    });
                }
            }
        }
        if self.vis.tick(self.now_ms()) == Change::Hide {
            self.hide_surface();
        }
        if self.teardown_at.is_some_and(|t| now >= t) {
            self.teardown_at = None;
            if self.surf.is_none() {
                self.painter = None;
            }
        }
    }

    fn command(&mut self, cmd: Cmd) {
        let change = match cmd {
            Cmd::Show => self.vis.show_manual(),
            Cmd::Hide => self.vis.hide(),
            Cmd::Toggle => self.vis.toggle(),
            Cmd::Quit => {
                self.exit = true;
                Change::None
            }
            Cmd::Tap(label) => {
                if debug() {
                    self.debug_tap(&label);
                }
                Change::None
            }
        };
        self.apply(change);
    }

    fn debug_tap(&mut self, label: &str) {
        let hit = self
            .ui
            .views()
            .into_iter()
            .find(|v| v.label == label)
            .map(|v| (v.rect.x + v.rect.w / 2.0, v.rect.y + v.rect.h / 2.0));
        if let Some((x, y)) = hit {
            self.input_down(100, x as f64, y as f64);
            self.input_up(100);
        } else {
            eprintln!("[pop-osk] debug: key '{label}' not found");
        }
    }

    fn apply(&mut self, change: Change) {
        match change {
            Change::Show => self.show_surface(),
            Change::Hide => self.hide_surface(),
            Change::None => {}
        }
    }

    /// Logical geometry `(width, height, scale)` of output `output`, else the first known output (the compositor puts the primary one first), else 1920x1080.
    fn output_geometry(&self, output: Option<&wl_output::WlOutput>) -> (i32, i32, i32) {
        let known = output
            .cloned()
            .into_iter()
            .chain(self.output_state.outputs())
            .find_map(|o| self.output_state.info(&o));
        match known {
            Some(info) => {
                let (w, h) = info.logical_size.unwrap_or((1920, 1080));
                (w, h, info.scale_factor.max(1))
            }
            None => (1920, 1080, 1),
        }
    }

    fn show_surface(&mut self) {
        if self.surf.is_some() {
            return;
        }
        self.cfg = Config::load();
        self.theme = Theme::load(self.cfg.osk_opacity as f32 / 100.0);
        if let Ok(ui) = build_ui(&self.cfg) {
            self.ui = ui;
        }
        self.teardown_at = None;

        // Output left to the compositor: the one of the focused app. The provisional geometry is the first output's, corrected on `surface_enter` if the real output differs.
        let (ow, oh, scale) = self.output_geometry(None);
        let height = keyboard_height(ow, oh, self.cfg.osk_height);
        let surface = self.compositor.create_surface(&self.qh);
        let layer = self.layer_shell.create_layer_surface(
            &self.qh,
            surface,
            Layer::Overlay,
            Some("pop-osk"),
            None,
        );
        layer.set_anchor(Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        layer.set_size(0, height);
        layer.set_exclusive_zone(height as i32);
        // Never keyboard focus: the target app keeps its text field.
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.wl_surface().set_buffer_scale(scale);
        layer.commit();

        self.ui.set_size(ow as f32, height as f32);
        let page = if self.im_active {
            layout::page_for_purpose(self.purpose)
        } else {
            Page::Letters
        };
        self.ui.set_page(page);
        self.ui.im_active = self.im_active && self.im.is_some();
        self.apply_autocap();
        self.surf = Some(Surf {
            layer,
            w: ow as u32,
            h: height,
            scale,
            configured: false,
            output: None,
        });
        self.visible.store(true, Ordering::SeqCst);
        self.send_keymap();
    }

    fn resize_surface(&mut self) {
        let Some(s) = self.surf.as_ref() else {
            return;
        };
        let (ow, oh, scale) = self.output_geometry(s.output.as_ref());
        let height = keyboard_height(ow, oh, self.cfg.osk_height);
        if s.scale != scale {
            s.layer.wl_surface().set_buffer_scale(scale);
        }
        if s.h != height {
            s.layer.set_size(0, height);
            s.layer.set_exclusive_zone(height as i32);
            s.layer.commit();
        }
    }

    fn hide_surface(&mut self) {
        self.repeat = None;
        if self.surf.take().is_some() {
            self.ui.reset();
            self.pool = None;
            self.pixmap = None;
            self.drawn = None;
            self.teardown_at = Some(Instant::now() + TEARDOWN_DELAY);
        }
        self.visible.store(false, Ordering::SeqCst);
    }

    fn draw(&mut self) {
        let t = debug().then(Instant::now);
        self.draw_inner();
        if let Some(t) = t {
            eprintln!("[pop-osk] dessin : {:?}", t.elapsed());
        }
    }

    fn draw_inner(&mut self) {
        let Some(surf) = self.surf.as_ref() else {
            return;
        };
        if !surf.configured {
            return;
        }
        let (w, h, scale) = (surf.w.max(1), surf.h.max(1), surf.scale.max(1));
        let (pw, ph) = (w * scale as u32, h * scale as u32);
        self.ui.set_size(w as f32, h as f32);
        let views = self.ui.views();

        if self
            .pixmap
            .as_ref()
            .is_none_or(|p| p.width() != pw || p.height() != ph)
        {
            self.pixmap = render::new_pixmap(pw, ph);
            self.drawn = None;
        }
        let Some(pm) = self.pixmap.as_mut() else {
            return;
        };
        let painter = self.painter.get_or_insert_with(Painter::new);

        // Same layout as the last frame: only keys whose state changes (press, modifier) are redrawn.
        let changed: Option<Vec<usize>> = self
            .drawn
            .as_ref()
            .filter(|d| d.size == (pw, ph) && d.scale == scale && d.views.len() == views.len())
            .filter(|d| {
                d.views.iter().zip(&views).all(|(a, b)| {
                    a.rect == b.rect && a.label == b.label && a.hint == b.hint && a.look == b.look
                })
            })
            .map(|d| {
                d.views
                    .iter()
                    .zip(&views)
                    .enumerate()
                    .filter(|(_, (a, b))| a != b)
                    .map(|(i, _)| i)
                    .collect()
            });
        let dirty = match changed {
            Some(c) if c.is_empty() => return,
            Some(c) => render::redraw_keys(pm, painter, &self.theme, &views, &c, scale as f32),
            None => {
                render::draw(pm, painter, &self.theme, &views, scale as f32);
                Some((0, 0, pw as i32, ph as i32))
            }
        };
        self.drawn = Some(Drawn {
            size: (pw, ph),
            scale,
            views,
        });
        let Some((dx, dy, dw, dh)) = dirty else {
            return;
        };

        let need = pw as usize * ph as usize * 4;
        if self.pool.is_none() {
            self.pool = SlotPool::new(need.max(4096), &self.shm).ok();
        }
        let Some(pool) = self.pool.as_mut() else {
            return;
        };
        let Ok((buffer, canvas)) =
            pool.create_buffer(pw as i32, ph as i32, pw as i32 * 4, self.shm_format)
        else {
            return;
        };
        let src = pm.data();
        let n = need.min(canvas.len()).min(src.len());
        if self.swap_rb {
            let (dst, _) = canvas[..n].as_chunks_mut::<4>();
            let (srcp, _) = src[..n].as_chunks::<4>();
            for (d, s) in dst.iter_mut().zip(srcp) {
                d[0] = s[2];
                d[1] = s[1];
                d[2] = s[0];
                d[3] = s[3];
            }
        } else {
            canvas[..n].copy_from_slice(&src[..n]);
        }
        let Some(surf) = self.surf.as_ref() else {
            return;
        };
        let wl = surf.layer.wl_surface();
        wl.damage_buffer(dx, dy, dw, dh);
        if buffer.attach_to(wl).is_ok() {
            surf.layer.commit();
        }
    }

    fn send_keymap(&mut self) {
        let Some(vk) = self.vk.as_ref() else {
            return;
        };
        let mut bytes = self.ui.keymap_text().as_bytes().to_vec();
        bytes.push(0);
        let Ok(fd) = rustix::fs::memfd_create("pop-osk-keymap", rustix::fs::MemfdFlags::CLOEXEC)
        else {
            return;
        };
        if rustix::io::write(&fd, &bytes).is_err() {
            return;
        }
        // Format 1 = XKB_KEYMAP_FORMAT_TEXT_V1.
        vk.keymap(1, fd.as_fd(), bytes.len() as u32);
    }

    fn execute(&mut self, emits: Vec<Emit>) {
        for e in emits {
            match e {
                Emit::Text(t) => {
                    if let (Some(im), true) = (self.im.as_ref(), self.im_active) {
                        im.commit_string(t);
                        im.commit(self.im_serial);
                    }
                }
                Emit::Key { code, mods } => {
                    let Some(vk) = self.vk.as_ref() else {
                        continue;
                    };
                    let time = self.start.elapsed().as_millis() as u32;
                    let mask = self.ui.mask(mods);
                    if mask != 0 {
                        vk.modifiers(mask, 0, 0, 0);
                    }
                    vk.key(time, code, 1);
                    vk.key(time, code, 0);
                    if mask != 0 {
                        vk.modifiers(0, 0, 0, 0);
                    }
                }
                Emit::Close => {
                    let change = self.vis.hide();
                    self.apply(change);
                }
                Emit::KeymapChanged => self.send_keymap(),
            }
        }
    }

    fn is_ours(&self, surface: &wl_surface::WlSurface) -> bool {
        self.surf
            .as_ref()
            .is_some_and(|s| s.layer.wl_surface() == surface)
    }

    fn input_down(&mut self, id: PointId, x: f64, y: f64) {
        self.ui.im_active = self.im_active && self.im.is_some();
        let now = self.now_ms();
        let emits = self.ui.press(id, x as f32, y as f32, now);
        self.execute(emits);
        if self.ui.is_repeating(id) {
            self.repeat = Some(Repeat {
                id,
                at: Instant::now() + self.repeat_delay,
            });
        }
        self.draw();
    }

    fn input_up(&mut self, id: PointId) {
        if self.repeat.as_ref().is_some_and(|r| r.id == id) {
            self.repeat = None;
        }
        let now = self.now_ms();
        let emits = self.ui.release(id, now);
        self.execute(emits);
        self.draw();
    }

    fn input_cancel(&mut self, id: PointId) {
        if self.repeat.as_ref().is_some_and(|r| r.id == id) {
            self.repeat = None;
        }
        self.ui.cancel(id);
        self.draw();
    }

    fn im_done(&mut self) {
        self.im_serial = self.im_serial.wrapping_add(1);
        let was_active = self.im_active;
        let new_field = std::mem::take(&mut self.im_pending.activated);
        self.im_active = self.im_pending.active;
        self.ui.im_active = self.im_active;
        if self.im_active {
            self.purpose = self.im_pending.purpose;
            // Only a new field makes the keyboard (re)appear: otherwise one more `done` (text changed) would reopen it right after a click on "close".
            if new_field || !was_active {
                let allowed = match Config::load().osk_show.as_str() {
                    "always" => true,
                    "never" => false,
                    _ => tabletd::mode::is_active(),
                };
                let change = self.vis.field_focused(allowed);
                self.apply(change);
                if self.surf.is_some() {
                    self.ui.set_page(layout::page_for_purpose(self.purpose));
                }
            }
            if self.surf.is_some() {
                self.apply_autocap();
                self.draw();
            }
        } else if was_active {
            let now = self.now_ms();
            self.vis.field_left(now);
        }
    }

    fn apply_autocap(&mut self) {
        let p = &self.im_pending;
        let wants = self.im_active
            && p.hint & ime::HINT_AUTO_CAPITALIZATION != 0
            && p.hint & ime::HINT_HIDDEN_TEXT == 0
            && self.ui.page == Page::Letters;
        if !wants {
            return;
        }
        if let Some((text, cursor)) = &p.surrounding {
            if ime::needs_capital(ime::before_cursor(text, *cursor)) {
                self.ui.auto_shift();
            }
        }
    }

    fn setup_seat(&mut self, seat: &wl_seat::WlSeat) {
        if self.seat_seen {
            return;
        }
        self.seat_seen = true;
        if let Some(mgr) = &self.im_mgr {
            self.im = Some(mgr.get_input_method(seat, &self.qh, ()));
        }
        if let Some(mgr) = &self.vk_mgr {
            self.vk = Some(mgr.create_virtual_keyboard(seat, &self.qh, ()));
            self.send_keymap();
        }
    }
}

impl Dispatch<ZwpInputMethodManagerV2, ()> for App {
    fn event(
        _: &mut Self,
        _: &ZwpInputMethodManagerV2,
        _: <ZwpInputMethodManagerV2 as smithay_client_toolkit::reexports::client::Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpVirtualKeyboardManagerV1, ()> for App {
    fn event(
        _: &mut Self,
        _: &ZwpVirtualKeyboardManagerV1,
        _: <ZwpVirtualKeyboardManagerV1 as smithay_client_toolkit::reexports::client::Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpVirtualKeyboardV1, ()> for App {
    fn event(
        _: &mut Self,
        _: &ZwpVirtualKeyboardV1,
        _: <ZwpVirtualKeyboardV1 as smithay_client_toolkit::reexports::client::Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpInputMethodV2, ()> for App {
    fn event(
        app: &mut Self,
        _: &ZwpInputMethodV2,
        event: zwp_input_method_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_input_method_v2::Event;
        if debug() {
            eprintln!("[pop-osk] input_method : {event:?}");
        }
        match event {
            Event::Activate => {
                app.im_pending = ImPending {
                    active: true,
                    activated: true,
                    ..ImPending::default()
                }
            }
            Event::Deactivate => app.im_pending.active = false,
            Event::SurroundingText { text, cursor, .. } => {
                app.im_pending.surrounding = Some((text, cursor))
            }
            Event::ContentType { hint, purpose } => {
                app.im_pending.hint = hint;
                app.im_pending.purpose = purpose;
            }
            Event::TextChangeCause { .. } => {}
            Event::Done => app.im_done(),
            Event::Unavailable => {
                eprintln!(
                    "[pop-osk] input method unavailable (another one — IBus, fcitx — holds it): \
                     no automatic appearance, manual button and virtual keys only"
                );
                if let Some(im) = app.im.take() {
                    im.destroy();
                }
                app.im_active = false;
                app.ui.im_active = false;
            }
        }
    }
}

impl CompositorHandler for App {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        new_factor: i32,
    ) {
        if let Some(s) = self.surf.as_mut() {
            if s.layer.wl_surface() == surface && s.scale != new_factor.max(1) {
                s.scale = new_factor.max(1);
                surface.set_buffer_scale(s.scale);
                self.draw();
            }
        }
    }
    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}
    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        output: &wl_output::WlOutput,
    ) {
        if let Some(s) = self
            .surf
            .as_mut()
            .filter(|s| s.layer.wl_surface() == surface)
        {
            s.output = Some(output.clone());
            if debug() {
                eprintln!("[pop-osk] output chosen by the compositor");
            }
            self.resize_surface();
        }
    }
    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {
        // Screen rotation (tablet mode): the keyboard height follows.
        self.resize_surface();
    }
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        if self.surf.as_ref().is_some_and(|s| &s.layer == layer) {
            let change = self.vis.hide();
            self.apply(change);
            self.hide_surface();
        }
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        let Some(s) = self.surf.as_mut() else {
            return;
        };
        if &s.layer != layer {
            return;
        }
        if configure.new_size.0 != 0 {
            s.w = configure.new_size.0;
        }
        if configure.new_size.1 != 0 {
            s.h = configure.new_size.1;
        }
        s.configured = true;
        if debug() {
            eprintln!(
                "[pop-osk] configure: {}x{} (scale {}, requested {:?})",
                s.w, s.h, s.scale, configure.new_size
            );
        }
        let t = Instant::now();
        self.draw();
        if debug() {
            eprintln!("[pop-osk] first draw: {:?}", t.elapsed());
        }
    }
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, seat: wl_seat::WlSeat) {
        self.setup_seat(&seat);
    }
    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        // Depending on timing, `new_seat` was not called for a seat present from the start: the first capability is enough to create the input method.
        self.setup_seat(&seat);
        match capability {
            Capability::Pointer if self.pointer.is_none() => {
                self.pointer = self.seat_state.get_pointer(qh, &seat).ok();
            }
            Capability::Touch if self.touch.is_none() => {
                self.touch = self.seat_state.get_touch(qh, &seat).ok();
            }
            _ => {}
        }
    }
    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        capability: Capability,
    ) {
        match capability {
            Capability::Pointer => {
                if let Some(p) = self.pointer.take() {
                    p.release();
                }
            }
            Capability::Touch => {
                if let Some(t) = self.touch.take() {
                    t.release();
                }
            }
            _ => {}
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl PointerHandler for App {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for e in events {
            if !self.is_ours(&e.surface) {
                continue;
            }
            let (x, y) = e.position;
            match e.kind {
                PointerEventKind::Press { button, .. } if button == BTN_LEFT => {
                    self.input_down(MOUSE, x, y)
                }
                PointerEventKind::Release { button, .. } if button == BTN_LEFT => {
                    self.input_up(MOUSE)
                }
                PointerEventKind::Leave { .. } => self.input_cancel(MOUSE),
                _ => {}
            }
        }
    }
}

impl TouchHandler for App {
    fn down(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_touch::WlTouch,
        _: u32,
        _: u32,
        surface: wl_surface::WlSurface,
        id: i32,
        position: (f64, f64),
    ) {
        if self.is_ours(&surface) {
            self.input_down(id, position.0, position.1);
        }
    }
    fn up(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_touch::WlTouch,
        _: u32,
        _: u32,
        id: i32,
    ) {
        self.input_up(id);
    }
    fn motion(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_touch::WlTouch,
        _: u32,
        _: i32,
        _: (f64, f64),
    ) {
    }
    fn shape(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_touch::WlTouch,
        _: i32,
        _: f64,
        _: f64,
    ) {
    }
    fn orientation(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_touch::WlTouch,
        _: i32,
        _: f64,
    ) {
    }
    fn cancel(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_touch::WlTouch) {
        self.repeat = None;
        self.ui.reset();
        self.draw();
    }
}

delegate_compositor!(App);
delegate_output!(App);
delegate_shm!(App);
delegate_layer!(App);
delegate_seat!(App);
delegate_pointer!(App);
delegate_touch!(App);
delegate_registry!(App);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn height_is_a_share_of_the_screen_bounded_by_its_width() {
        assert_eq!(keyboard_height(1920, 1080, 38), 410);
        // Portrait: 38 % of 1920 = 730 but 46 % of 1200 = 552.
        assert_eq!(keyboard_height(1200, 1920, 38), 552);
        assert_eq!(keyboard_height(800, 300, 25), 160);
    }
}
