//! Wayland layer-shell base and `calloop` event loop.

use std::os::fd::{FromRawFd, OwnedFd};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Map, Value};
use smithay_client_toolkit::reexports::client::protocol::{wl_keyboard, wl_pointer, wl_seat};
use smithay_client_toolkit::reexports::client::{
    globals::registry_queue_init,
    protocol::{wl_output, wl_shm, wl_surface},
    Connection, QueueHandle,
};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, Region},
    delegate_compositor, delegate_keyboard, delegate_layer, delegate_output, delegate_pointer,
    delegate_registry, delegate_seat, delegate_shm,
    output::{OutputHandler, OutputState},
    reexports::calloop::{
        channel, generic::Generic, timer::TimeoutAction, timer::Timer, EventLoop, Interest, Mode,
        PostAction,
    },
    reexports::calloop_wayland_source::WaylandSource,
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers},
        pointer::{PointerEvent, PointerEventKind, PointerHandler},
        Capability, SeatHandler, SeatState,
    },
    shell::{
        wlr_layer::{
            KeyboardInteractivity, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
        WaylandSurface,
    },
    shm::{slot::SlotPool, Shm, ShmHandler},
};
use tiny_skia::Pixmap;

use crate::daemon;
use crate::text::TextEngine;
use crate::widgets::{self, DrawCtx, Shared, Widget};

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

struct Host {
    name: String,
    signature: String,
    surface: LayerSurface,
    widget: Box<dyn Widget>,
    width: u32,
    height: u32,
    configured: bool,
    placed_exact: bool,
    input_region_set: bool,
    frame: u64,
    next_draw: Instant,
    hz: u32,
    pixmap: Option<Pixmap>,
    drawn_once: bool,
    shm_buf: Vec<u8>,
    idle_ticks: u32,
}

impl Drop for Host {
    fn drop(&mut self) {
        self.widget.teardown();
    }
}

pub struct App {
    registry_state: RegistryState,
    output_state: OutputState,
    seat_state: SeatState,
    shm: Shm,
    compositor: CompositorState,
    layer_shell: LayerShell,
    pool: SlotPool,
    qh: QueueHandle<App>,
    text: TextEngine,
    shared: Shared,
    hosts: Vec<Host>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    focus: Option<wl_surface::WlSurface>,
    config_path: PathBuf,
    reload_at: Option<Instant>,
    exit: bool,
    shm_format: wl_shm::Format,
    swap_rb: bool,
}

/// Daemon entry point: connects to Wayland, places the widgets, runs the loop.
pub fn run() -> Result<(), String> {
    // Installed as early as possible: a SIGTERM during initialization (systemd
    // stop right after start) must not kill the process before the surfaces
    // are destroyed cleanly.
    install_signal_handler();

    let conn =
        Connection::connect_to_env().map_err(|e| format!("cannot connect to Wayland : {e}"))?;
    let (globals, mut event_queue) =
        registry_queue_init(&conn).map_err(|e| format!("Wayland registry : {e}"))?;
    let qh = event_queue.handle();

    let compositor = CompositorState::bind(&globals, &qh)
        .map_err(|e| format!("wl_compositor unavailable : {e}"))?;
    let layer_shell = LayerShell::bind(&globals, &qh)
        .map_err(|e| format!("zwlr_layer_shell_v1 unavailable : {e}"))?;
    let shm = Shm::bind(&globals, &qh).map_err(|e| format!("wl_shm unavailable : {e}"))?;
    let pool =
        SlotPool::new(1920 * 256 * 4, &shm).map_err(|e| format!("wl_shm pool creation : {e}"))?;

    let mut app = App {
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        seat_state: SeatState::new(&globals, &qh),
        keyboard: None,
        pointer: None,
        focus: None,
        shm,
        compositor,
        layer_shell,
        pool,
        qh: qh.clone(),
        text: TextEngine::new(),
        shared: Shared::new(),
        hosts: Vec::new(),
        config_path: crate::config::config_path(),
        reload_at: None,
        exit: false,
        shm_format: wl_shm::Format::Argb8888,
        swap_rb: true,
    };

    event_queue
        .roundtrip(&mut app)
        .map_err(|e| format!("initial roundtrip : {e}"))?;

    if app.shm.formats().contains(&wl_shm::Format::Abgr8888) {
        app.shm_format = wl_shm::Format::Abgr8888;
        app.swap_rb = false;
    }
    eprintln!(
        "[cosmic-widgets] wl_shm format: {:?} (R/B swap: {})",
        app.shm_format, app.swap_rb
    );

    if !app.config_path.exists() {
        let mut cfg = crate::config::load();
        let _ = crate::config::save(&mut cfg);
    }

    if GOT_SIGNAL.load(Ordering::SeqCst) {
        return Ok(());
    }
    app.rebuild();

    let mut event_loop: EventLoop<App> =
        EventLoop::try_new().map_err(|e| format!("calloop : {e}"))?;
    let handle = event_loop.handle();

    WaylandSource::new(conn.clone(), event_queue)
        .insert(handle.clone())
        .map_err(|e| format!("Wayland source : {e}"))?;

    let read_fd = make_signal_pipe()?;
    handle
        .insert_source(
            Generic::new(read_fd, Interest::READ, Mode::Level),
            |_, _, app: &mut App| {
                app.exit = true;
                Ok(PostAction::Continue)
            },
        )
        .map_err(|e| format!("signal source : {e}"))?;

    let (tx, rx) = channel::channel::<()>();
    let watch_dir = crate::config::config_dir();
    let _watcher = spawn_config_watcher(watch_dir, tx);
    handle
        .insert_source(rx, |event, _, app: &mut App| {
            if let channel::Event::Msg(()) = event {
                app.reload_at = Some(Instant::now() + Duration::from_millis(120));
            }
        })
        .map_err(|e| format!("notify source : {e}"))?;

    handle
        .insert_source(Timer::immediate(), |_, _, app: &mut App| {
            app.tick();
            TimeoutAction::ToDuration(app.next_delay())
        })
        .map_err(|e| format!("render timer : {e}"))?;

    while !app.exit {
        if event_loop
            .dispatch(Duration::from_millis(250), &mut app)
            .is_err()
        {
            break;
        }
        if GOT_SIGNAL.load(Ordering::SeqCst) {
            app.exit = true;
        }
    }

    app.hosts.clear();
    let _ = conn.flush();
    Ok(())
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

fn spawn_config_watcher(
    dir: PathBuf,
    tx: channel::Sender<()>,
) -> Option<notify::RecommendedWatcher> {
    use notify::{RecursiveMode, Watcher};
    let _ = std::fs::create_dir_all(&dir);
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if res.is_ok() {
            let _ = tx.send(());
        }
    })
    .ok()?;
    watcher.watch(&dir, RecursiveMode::NonRecursive).ok()?;
    Some(watcher)
}

impl App {
    fn next_delay(&self) -> Duration {
        let now = Instant::now();
        let mut soonest = Duration::from_millis(250);
        for h in &self.hosts {
            if !h.configured {
                continue;
            }
            let d = h.next_draw.saturating_duration_since(now);
            if d < soonest {
                soonest = d;
            }
        }
        if let Some(at) = self.reload_at {
            let d = at.saturating_duration_since(now);
            if d < soonest {
                soonest = d;
            }
        }
        soonest.max(Duration::from_millis(1))
    }

    fn tick(&mut self) {
        let now = Instant::now();

        if let Some(at) = self.reload_at {
            if now >= at {
                self.reload_at = None;
                self.rebuild();
            }
        }

        let App {
            pool,
            text,
            hosts,
            shm_format,
            swap_rb,
            ..
        } = self;
        for host in hosts.iter_mut() {
            if !host.configured || now < host.next_draw {
                continue;
            }
            let poll_hz = if host.idle_ticks > host.hz {
                host.hz.min(4)
            } else {
                host.hz
            };
            host.next_draw = now + Duration::from_secs_f64(1.0 / poll_hz.max(1) as f64);

            if host.drawn_once && !host.widget.dirty() {
                host.idle_ticks = host.idle_ticks.saturating_add(1);
                continue;
            }
            host.idle_ticks = 0;
            host.frame += 1;
            host.drawn_once = true;
            draw_host(pool, text, host, *shm_format, *swap_rb);
        }
    }

    fn rebuild(&mut self) {
        let cfg = crate::config::load();
        let glob = cfg.get("global").cloned().unwrap_or(Value::Null);
        let appearance = cfg.get("appearance").cloned().unwrap_or(Value::Null);
        let empty = Map::new();
        let appearance_map = appearance.as_object().unwrap_or(&empty).clone();
        let widgets_obj = cfg
            .get("widgets")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();

        for name in crate::config::ORDER {
            let wcfg_val = widgets_obj.get(name).cloned().unwrap_or(Value::Null);
            let wcfg_map = wcfg_val.as_object().cloned().unwrap_or_default();
            let sig = daemon::signature(name, &wcfg_val, &glob, &appearance);

            let existing = self.hosts.iter().position(|h| h.name == name);
            if let Some(idx) = existing {
                if self.hosts[idx].signature == sig
                    && (self.hosts[idx].placed_exact || !self.pick_output(&glob).1)
                {
                    continue;
                }
                self.hosts.remove(idx);
            }

            let enabled = wcfg_map
                .get("enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if !enabled {
                continue;
            }

            let Some(widget) = widgets::build(name, &wcfg_map, &appearance_map, &self.shared)
            else {
                continue;
            };
            if let Some(host) = self.spawn_host(name, sig, wcfg_map, &glob, widget) {
                self.hosts.push(host);
            }
        }
    }

    fn spawn_host(
        &mut self,
        name: &str,
        signature: String,
        wcfg: Map<String, Value>,
        glob: &Value,
        widget: Box<dyn Widget>,
    ) -> Option<Host> {
        let geo = daemon::geometry(&wcfg);
        let layer = daemon::layer_of(glob);
        let (output, placed_exact) = self.pick_output(glob);

        let surface = self.compositor.create_surface(&self.qh);
        let layer_surface = self.layer_shell.create_layer_surface(
            &self.qh,
            surface,
            layer,
            Some("cosmic-widgets"),
            output.as_ref(),
        );
        layer_surface.set_size(geo.width, geo.height);
        layer_surface.set_anchor(geo.anchor);
        layer_surface.set_margin(geo.margin.0, geo.margin.1, geo.margin.2, geo.margin.3);
        layer_surface.set_exclusive_zone(-1);
        if widget.interactive() {
            layer_surface.set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
        }
        layer_surface.commit();

        Some(Host {
            name: name.to_string(),
            signature,
            surface: layer_surface,
            hz: widget.refresh_hz().max(1),
            widget,
            width: geo.width,
            height: geo.height,
            configured: false,
            placed_exact,
            input_region_set: false,
            frame: 0,
            next_draw: Instant::now(),
            pixmap: None,
            drawn_once: false,
            shm_buf: Vec::new(),
            idle_ticks: 0,
        })
    }

    /// Picks the target `wl_output`: stable key, then index, then first
    /// output. The bool tells whether the match is exact (key found, or no
    /// key and valid index); otherwise it is retried when an output appears.
    fn pick_output(&self, glob: &Value) -> (Option<wl_output::WlOutput>, bool) {
        let outputs: Vec<wl_output::WlOutput> = self.output_state.outputs().collect();
        if outputs.is_empty() {
            return (None, false);
        }
        let wanted_key = glob.get("monitor_key").and_then(|v| v.as_str());
        if let Some(key) = wanted_key {
            for o in &outputs {
                if let Some(info) = self.output_state.info(o) {
                    if output_key(&info) == key {
                        return (Some(o.clone()), true);
                    }
                }
            }
        }
        let idx = glob
            .get("monitor")
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
            .max(0) as usize;
        match outputs.get(idx) {
            Some(o) => (Some(o.clone()), wanted_key.is_none()),
            None => (outputs.first().cloned(), false),
        }
    }
}

fn output_key(info: &smithay_client_toolkit::output::OutputInfo) -> String {
    let (w, h) = info.logical_size.unwrap_or((0, 0));
    let (x, y) = info.logical_position.unwrap_or(info.location);
    let model = if info.model.is_empty() {
        "?"
    } else {
        info.model.as_str()
    };
    format!("{model}|{w}x{h}+{x}+{y}")
}

fn draw_host(
    pool: &mut SlotPool,
    text: &mut TextEngine,
    host: &mut Host,
    fmt: wl_shm::Format,
    swap_rb: bool,
) {
    let prof = profile_enabled();
    let t0 = prof.then(Instant::now);
    let (w, h) = (host.width.max(1), host.height.max(1));
    let stride = w as i32 * 4;
    let npx = w as usize * h as usize * 4;

    let Ok((buffer, canvas)) = pool.create_buffer(w as i32, h as i32, stride, fmt) else {
        return;
    };

    let recreate = host
        .pixmap
        .as_ref()
        .map(|p| p.width() != w || p.height() != h)
        .unwrap_or(true);
    if recreate {
        host.pixmap = Pixmap::new(w, h);
        host.shm_buf = vec![0u8; npx];
    }
    let Some(pm) = host.pixmap.as_mut() else {
        return;
    };
    if !host.widget.incremental() && !recreate {
        pm.fill(tiny_skia::Color::TRANSPARENT);
    }

    let t1 = prof.then(Instant::now);
    let damage = {
        let mut ctx = DrawCtx {
            text,
            frame: host.frame,
        };
        host.widget.draw(pm, w, h, &mut ctx)
    };
    let t2 = prof.then(Instant::now);

    let (dx, dy, dw, dh) = match damage {
        None => (0, 0, w, h),
        Some(r) => (
            r.0.min(w),
            r.1.min(h),
            r.2.min(w - r.0.min(w)),
            r.3.min(h - r.1.min(h)),
        ),
    };
    if dw == 0 || dh == 0 {
        return;
    }

    let src = pm.data();
    let n = npx.min(canvas.len()).min(src.len());
    if !swap_rb {
        canvas[..n].copy_from_slice(&src[..n]);
    } else {
        let wu = w as usize;
        let cap = host.shm_buf.len();
        for row in dy as usize..(dy + dh) as usize {
            let a = (row * wu + dx as usize) * 4;
            let b = (a + dw as usize * 4).min(cap).min(src.len());
            for i in (a..b).step_by(4) {
                host.shm_buf[i] = src[i + 2];
                host.shm_buf[i + 1] = src[i + 1];
                host.shm_buf[i + 2] = src[i];
                host.shm_buf[i + 3] = src[i + 3];
            }
        }
        let m = n.min(host.shm_buf.len());
        canvas[..m].copy_from_slice(&host.shm_buf[..m]);
    }

    let wl_surface = host.surface.wl_surface();
    wl_surface.damage_buffer(dx as i32, dy as i32, dw as i32, dh as i32);
    if buffer.attach_to(wl_surface).is_ok() {
        host.surface.commit();
    }
    if let (Some(t0), Some(t1), Some(t2)) = (t0, t1, t2) {
        profile_record(&host.name, t1 - t0, t2 - t1, t2.elapsed());
    }
}

fn profile_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("CW_PROFILE").is_some())
}

fn profile_record(name: &str, prep: Duration, draw: Duration, present: Duration) {
    use std::cell::RefCell;
    thread_local! {
        static ACC: RefCell<(Instant, u32, Duration, Duration, Duration)> =
            RefCell::new((Instant::now(), 0, Duration::ZERO, Duration::ZERO, Duration::ZERO));
    }
    ACC.with(|a| {
        let mut a = a.borrow_mut();
        a.1 += 1;
        a.2 += prep;
        a.3 += draw;
        a.4 += present;
        if a.0.elapsed() >= Duration::from_secs(5) {
            let n = a.1.max(1);
            let secs = a.0.elapsed().as_secs_f64();
            eprintln!(
                "[profile {name}] {:.1} fps | prep {:.2} ms, draw {:.2} ms, copy+present {:.2} ms /frame | total {:.1} % core",
                a.1 as f64 / secs,
                a.2.as_secs_f64() * 1e3 / n as f64,
                a.3.as_secs_f64() * 1e3 / n as f64,
                a.4.as_secs_f64() * 1e3 / n as f64,
                (a.2 + a.3 + a.4).as_secs_f64() / secs * 100.0,
            );
            *a = (Instant::now(), 0, Duration::ZERO, Duration::ZERO, Duration::ZERO);
        }
    });
}

impl CompositorHandler for App {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: i32,
    ) {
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
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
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
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {
        self.reload_at = Some(Instant::now() + Duration::from_millis(200));
    }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {
        self.reload_at = Some(Instant::now() + Duration::from_millis(200));
    }
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        self.hosts.retain(|h| &h.surface != layer);
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        let Some(host) = self.hosts.iter_mut().find(|h| &h.surface == layer) else {
            return;
        };
        if configure.new_size.0 != 0 {
            host.width = configure.new_size.0;
        }
        if configure.new_size.1 != 0 {
            host.height = configure.new_size.1;
        }
        host.configured = true;
        host.next_draw = Instant::now();

        if !host.input_region_set && !host.widget.interactive() {
            if let Ok(region) = Region::new(&self.compositor) {
                host.surface
                    .wl_surface()
                    .set_input_region(Some(region.wl_region()));
                host.surface.commit();
            }
            host.input_region_set = true;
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

impl App {
    fn redraw_surface(&mut self, surface: &wl_surface::WlSurface) {
        let App {
            pool,
            text,
            hosts,
            shm_format,
            swap_rb,
            ..
        } = self;
        if let Some(host) = hosts
            .iter_mut()
            .find(|h| h.surface.wl_surface() == surface && h.configured)
        {
            host.drawn_once = true;
            host.idle_ticks = 0;
            draw_host(pool, text, host, *shm_format, *swap_rb);
        }
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = self.seat_state.get_keyboard(qh, &seat, None).ok();
        }
        if capability == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seat_state.get_pointer(qh, &seat).ok();
        }
    }
    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard {
            if let Some(k) = self.keyboard.take() {
                k.release();
            }
        }
        if capability == Capability::Pointer {
            if let Some(p) = self.pointer.take() {
                p.release();
            }
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl KeyboardHandler for App {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        surface: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
        self.focus = Some(surface.clone());
        if let Some(host) = self
            .hosts
            .iter_mut()
            .find(|h| h.surface.wl_surface() == surface)
        {
            host.widget.set_focus(true);
        }
        let s = surface.clone();
        self.redraw_surface(&s);
    }

    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        surface: &wl_surface::WlSurface,
        _: u32,
    ) {
        if self.focus.as_ref() == Some(surface) {
            self.focus = None;
        }
        if let Some(host) = self
            .hosts
            .iter_mut()
            .find(|h| h.surface.wl_surface() == surface)
        {
            host.widget.set_focus(false);
        }
        let s = surface.clone();
        self.redraw_surface(&s);
    }

    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        let Some(surface) = self.focus.clone() else {
            return;
        };
        let utf8 = event.utf8.clone();
        let needs = self
            .hosts
            .iter_mut()
            .find(|h| h.surface.wl_surface() == &surface)
            .map(|h| h.widget.key(event.keysym.raw(), utf8.as_deref()))
            .unwrap_or(false);
        if needs {
            self.redraw_surface(&surface);
        }
    }

    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _: KeyEvent,
    ) {
    }

    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _: Modifiers,
        _: u32,
    ) {
    }
}

impl PointerHandler for App {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            let (x, y) = event.position;
            let pressed = match event.kind {
                PointerEventKind::Press { .. } => true,
                PointerEventKind::Release { .. } => false,
                _ => continue,
            };
            let surface = event.surface.clone();
            let needs = self
                .hosts
                .iter_mut()
                .find(|h| h.surface.wl_surface() == &surface)
                .map(|h| h.widget.pointer(x, y, pressed))
                .unwrap_or(false);
            if needs {
                self.redraw_surface(&surface);
            }
        }
    }
}

delegate_compositor!(App);
delegate_output!(App);
delegate_shm!(App);
delegate_layer!(App);
delegate_seat!(App);
delegate_keyboard!(App);
delegate_pointer!(App);
delegate_registry!(App);
