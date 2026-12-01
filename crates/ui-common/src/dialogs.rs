//! Dialog boxes and command execution with live output.

use gtk::gdk;
use gtk::gio;
use gtk::glib;
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

use crate::css::DIALOG_CLASS;
use crate::i18n::tf;
use crate::widgets::{margins, ButtonKind};

// No window is modal: settings, hidden apps, command output
// and confirmations coexist (an update can run while the app's settings
// are being changed). Two safeguards keep them from stepping on each other:
// * one window per key (`present_existing`): relaunching the same operation, or
//   reopening the settings, brings the existing window forward instead of opening
//   a second one;
// * commands that modify the system (apt, flatpak, snap, pkexec) run
//   one after another in a queue (`JobQueue`): two simultaneous uninstalls
//   would fight over the dpkg lock and the second would fail.

thread_local! {
    static SINGLE: RefCell<HashMap<String, glib::WeakRef<gtk::Window>>> =
        RefCell::new(HashMap::new());
    static JOBS: RefCell<JobQueue<Box<dyn FnOnce()>>> = RefCell::new(JobQueue::new());
    /// The application update is running. It does not go through `JOBS` (it
    /// does not touch dpkg and runs in parallel), but it counts for
    /// [`jobs_active`]: neither "Quit", nor the idle shutdown, nor a
    /// restart may take it down in the middle of replacing the binary.
    static UPDATING: Cell<bool> = const { Cell::new(false) };
}

/// Button labels shared by the dialogs.
const CANCEL: &str = "Cancel";
const CONFIRM: &str = "Confirm";
const CLOSE: &str = "Close";

pub fn present_existing(key: &str) -> bool {
    let found =
        SINGLE.with(|m| open_entry(&m.borrow(), key, |w| w.upgrade().filter(|w| w.is_visible())));
    match found {
        Some(win) => {
            win.present();
            true
        }
        None => false,
    }
}

/// The window of `key` if `open` still considers it open (neither released nor hidden).
/// Separate from GTK so it can be tested without a display.
fn open_entry<W, T>(
    map: &HashMap<String, W>,
    key: &str,
    open: impl Fn(&W) -> Option<T>,
) -> Option<T> {
    map.get(key).and_then(open)
}

pub fn register(key: &str, win: &impl IsA<gtk::Window>) {
    let weak = win.upcast_ref::<gtk::Window>().downgrade();
    SINGLE.with(|m| m.borrow_mut().insert(key.to_string(), weak));
}

/// Forgets the window of `key` (the operation is over: relaunching it must
/// start again, even if its window is still on screen).
fn forget(key: &str) {
    SINGLE.with(|m| m.borrow_mut().remove(key));
}

struct JobQueue<T> {
    running: bool,
    waiting: VecDeque<T>,
}

impl<T> JobQueue<T> {
    fn new() -> Self {
        JobQueue {
            running: false,
            waiting: VecDeque::new(),
        }
    }

    fn submit(&mut self, job: T) -> Option<T> {
        if self.running {
            self.waiting.push_back(job);
            None
        } else {
            self.running = true;
            Some(job)
        }
    }

    fn finish(&mut self) -> Option<T> {
        let next = self.waiting.pop_front();
        self.running = next.is_some();
        next
    }
}

/// A system command or the application update is running (or
/// waiting).
pub fn jobs_active() -> bool {
    JOBS.with(|q| q.borrow().running) || UPDATING.with(Cell::get)
}

/// Runs `start` now, or when the commands already queued have finished; `true` if
/// it starts right away.
fn submit_job(start: impl FnOnce() + 'static) -> bool {
    let now = JOBS.with(|q| q.borrow_mut().submit(Box::new(start)));
    let immediate = now.is_some();
    if let Some(start) = now {
        start();
    }
    immediate
}

fn job_finished() {
    let next = JOBS.with(|q| q.borrow_mut().finish());
    if let Some(start) = next {
        start();
    }
}

pub fn close_on_escape(win: &gtk::Window) {
    close_on_escape_when(win, || true);
}

/// Like [`close_on_escape`], but only while `allowed()` is true;
/// otherwise the key is not consumed.
fn close_on_escape_when(win: &gtk::Window, allowed: impl Fn() -> bool + 'static) {
    let key = gtk::EventControllerKey::new();
    let weak = win.downgrade();
    key.connect_key_pressed(move |_, keyval, _, _| {
        if keyval != gdk::Key::Escape || !allowed() {
            return glib::Propagation::Proceed;
        }
        if let Some(win) = weak.upgrade() {
            win.destroy();
        }
        glib::Propagation::Stop
    });
    win.add_controller(key);
}

/// Secondary window (non-modal: they coexist): carries the
/// [`DIALOG_CLASS`] class, through which the theme (backgrounds, buttons, fields,
/// switches) and the text size reach it.
pub fn dialog_window(parent: &impl IsA<gtk::Window>, title: &str) -> gtk::Window {
    dialog_window_opt(Some(parent.upcast_ref()), title)
}

fn dialog_window_opt(parent: Option<&gtk::Window>, title: &str) -> gtk::Window {
    let win = gtk::Window::builder().title(title).build();
    win.set_transient_for(parent);
    win.add_css_class(DIALOG_CLASS);
    win
}

/// The parent to give a window opened now, for an action that may have
/// waited for a confirmation: `None` if the original window is closed or
/// released (some applications destroy it on every close).
pub fn live_parent(weak: &glib::WeakRef<gtk::Window>) -> Option<gtk::Window> {
    weak.upgrade().filter(|w| w.is_visible())
}

/// CSS class set on the inputs and confirmations that act on the main
/// window itself (see [`close_bound_to`]).
const BOUND_CLASS: &str = "bound-to-grid";

/// Cancels the inputs and confirmations bound to window `parent`. Called on
/// its close: their action would modify a window that no longer exists, and
/// they must not stay on screen with a dead button.
pub fn close_bound_to(parent: &gtk::Window) {
    for win in gtk::Window::list_toplevels() {
        let Ok(win) = win.downcast::<gtk::Window>() else {
            continue;
        };
        if win.has_css_class(BOUND_CLASS) && win.transient_for().as_ref() == Some(parent) {
            win.destroy();
        }
    }
}

pub fn button_row() -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.set_halign(gtk::Align::End);
    row
}

struct DialogButton {
    label: String,
    class: Option<&'static str>,
    action: Option<Box<dyn Fn()>>,
}

/// Non-modal message box (replaces `gtk::AlertDialog`, which the theme
/// does not reach): title, optional detail, then buttons. Each button is
/// `(label, CSS class, action)`; the first is the default button (Enter)
/// unless stated otherwise, Escape closes without acting. `bound`: the box is bound to
/// the main window (cancelled with it); otherwise it survives its close.
fn message_dialog(
    parent: &impl IsA<gtk::Window>,
    heading: &str,
    detail: Option<&str>,
    buttons: Vec<DialogButton>,
    default: usize,
    bound: bool,
) {
    let win = dialog_window(parent, "");
    if bound {
        win.set_destroy_with_parent(true);
        win.add_css_class(BOUND_CLASS);
    }
    win.set_resizable(false);
    win.set_default_size(380, -1);
    let boxed = gtk::Box::new(gtk::Orientation::Vertical, 10);
    margins(&boxed, 20);
    let title = gtk::Label::new(Some(heading));
    title.set_xalign(0.0);
    title.set_wrap(true);
    title.add_css_class("dialog-title");
    boxed.append(&title);
    if let Some(detail) = detail {
        let lbl = gtk::Label::new(Some(detail));
        lbl.set_xalign(0.0);
        lbl.set_wrap(true);
        lbl.set_max_width_chars(48);
        lbl.set_selectable(false);
        boxed.append(&lbl);
    }
    let row = button_row();
    row.set_margin_top(10);
    let mut default_btn = None;
    for (
        i,
        DialogButton {
            label,
            class,
            action,
        },
    ) in buttons.into_iter().enumerate()
    {
        let b = gtk::Button::with_label(&label);
        if let Some(class) = class {
            b.add_css_class(class);
        }
        let weak = win.downgrade();
        b.connect_clicked(move |_| {
            if let Some(win) = weak.upgrade() {
                win.destroy();
            }
            if let Some(action) = &action {
                action();
            }
        });
        if i == default {
            default_btn = Some(b.clone());
        }
        row.append(&b);
    }
    boxed.append(&row);
    win.set_child(Some(&boxed));
    win.set_default_widget(default_btn.as_ref());
    close_on_escape(&win);
    win.present();
    if let Some(b) = default_btn {
        b.grab_focus();
    }
}

/// `on_ok` is only called if the entered text is not empty after `strip()`.
/// The input modifies the main window: it is cancelled
/// explicitly if the window closes (see [`close_bound_to`]).
pub fn prompt<F: Fn(String) + 'static>(
    parent: &impl IsA<gtk::Window>,
    title: &str,
    default: &str,
    on_ok: F,
) {
    let win = dialog_window(parent, title);
    win.set_destroy_with_parent(true);
    win.add_css_class(BOUND_CLASS);
    win.set_default_size(380, -1);

    let boxed = gtk::Box::new(gtk::Orientation::Vertical, 12);
    margins(&boxed, 18);
    let entry = gtk::Entry::new();
    entry.set_text(default);
    entry.set_activates_default(true);
    boxed.append(&entry);

    let row = button_row();
    let cancel = gtk::Button::with_label(CANCEL);
    let ok = gtk::Button::with_label("OK");
    ok.add_css_class("suggested-action");
    row.append(&cancel);
    row.append(&ok);
    boxed.append(&row);
    win.set_child(Some(&boxed));
    win.set_default_widget(Some(&ok));
    close_on_escape(&win);

    let win_cancel = win.clone();
    cancel.connect_clicked(move |_| win_cancel.destroy());
    let win_ok = win.clone();
    let entry_ok = entry.clone();
    ok.connect_clicked(move |_| {
        let name = entry_ok.text().trim().to_string();
        win_ok.destroy();
        if !name.is_empty() {
            on_ok(name);
        }
    });
    win.present();
    entry.grab_focus();
}

/// Two-button confirmation (`Cancel` / `Confirm`). "Cancel"
/// is the default button: Enter never confirms by accident.
///
/// For an action on the main window (deleting a page, a folder):
/// the box is cancelled explicitly if the window closes ([`close_bound_to`]),
/// instead of staying with a button that would no longer do anything. An action that
/// does not depend on it (system command) uses [`ask_detached`].
pub fn ask<F: Fn() + 'static>(parent: &impl IsA<gtk::Window>, body: &str, on_yes: F) {
    ask_with(parent, body, on_yes, true);
}

/// Like [`ask`], but the box survives the closing of the main window and
/// `on_yes` then runs without it: it must not depend on it (the parent of the
/// windows it opens is obtained through [`live_parent`]).
pub fn ask_detached<F: Fn() + 'static>(parent: &impl IsA<gtk::Window>, body: &str, on_yes: F) {
    ask_with(parent, body, on_yes, false);
}

fn ask_with<F: Fn() + 'static>(parent: &impl IsA<gtk::Window>, body: &str, on_yes: F, bound: bool) {
    message_dialog(
        parent,
        "Confirmation",
        Some(body),
        vec![
            DialogButton {
                label: CANCEL.to_string(),
                class: None,
                action: None,
            },
            DialogButton {
                label: CONFIRM.to_string(),
                class: Some("suggested-action"),
                action: Some(Box::new(on_yes)),
            },
        ],
        0,
        bound,
    );
}

pub struct Confirmation<'a> {
    pub heading: &'a str,
    pub body: &'a str,
    pub cancel: &'a str,
    pub yes: &'a str,
    pub kind: ButtonKind,
}

/// Like [`ask_detached`], with its own labels and a possibly destructive
/// confirmation button: removing a tool, switching
/// generation, offering a restart. The box survives the closing of the
/// main window.
pub fn confirm<F: Fn() + 'static>(parent: &impl IsA<gtk::Window>, c: &Confirmation, on_yes: F) {
    message_dialog(
        parent,
        c.heading,
        Some(c.body),
        vec![
            DialogButton {
                label: c.cancel.to_string(),
                class: None,
                action: None,
            },
            DialogButton {
                label: c.yes.to_string(),
                class: c.kind.css_class(),
                action: Some(Box::new(on_yes)),
            },
        ],
        0,
        false,
    );
}

pub fn error(parent: &impl IsA<gtk::Window>, msg: &str) {
    message_dialog(
        parent,
        "Error",
        Some(msg),
        vec![DialogButton {
            label: CLOSE.to_string(),
            class: Some("suggested-action"),
            action: None,
        }],
        0,
        false,
    );
}

/// Information simple.
pub fn info(parent: &impl IsA<gtk::Window>, msg: &str) {
    message_dialog(
        parent,
        msg,
        None,
        vec![DialogButton {
            label: CLOSE.to_string(),
            class: Some("suggested-action"),
            action: None,
        }],
        0,
        false,
    );
}

pub struct Busy {
    window: gtk::Window,
}

impl Busy {
    /// `true` once the window is closed, by the user or by [`Self::close`].
    ///
    /// We query visibility rather than the "destroy" signal: GTK only
    /// emits it when the last reference is released, which `Busy` holds.
    pub fn is_closed(&self) -> bool {
        !self.window.is_visible()
    }

    pub fn close(&self) {
        self.window.destroy();
    }
}

/// Opens a "please wait" window for operation `key`. `None` if it is
/// already open (it is then brought forward): a second click does not start
/// a second check.
pub fn busy(parent: &impl IsA<gtk::Window>, key: &str, title: &str, text: &str) -> Option<Busy> {
    if present_existing(key) {
        return None;
    }
    let window = dialog_window(parent, title);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    margins(&row, 22);
    let spinner = gtk::Spinner::new();
    spinner.start();
    row.append(&spinner);
    row.append(&gtk::Label::new(Some(text)));
    window.set_child(Some(&row));
    close_on_escape(&window);
    register(key, &window);
    window.present();
    Some(Busy { window })
}

struct OutputWindow {
    window: gtk::Window,
    status: gtk::Label,
    spinner: gtk::Spinner,
    buffer: gtk::TextBuffer,
    view: gtk::TextView,
    close: gtk::Button,
    stop: gtk::Button,
    finished: Rc<Cell<bool>>,
}

fn output_window(
    parent: Option<&gtk::Window>,
    title: &str,
    size: (i32, i32),
    header: Option<&str>,
    wrap: bool,
) -> OutputWindow {
    let window = dialog_window_opt(parent, title);
    // No closing while the command runs: `set_deletable(false)` is only
    // a hint to the compositor (Alt+F4 ignores it), so it is the close
    // request itself that we refuse. The window becomes closable again only at the
    // end (see `finish`).
    window.set_deletable(false);
    let finished = Rc::new(Cell::new(false));
    {
        let finished = finished.clone();
        window.connect_close_request(move |_| {
            if finished.get() {
                glib::Propagation::Proceed
            } else {
                glib::Propagation::Stop
            }
        });
    }
    window.set_default_size(size.0, size.1);
    let boxed = gtk::Box::new(gtk::Orientation::Vertical, 10);
    margins(&boxed, 16);
    if let Some(text) = header {
        let lbl = gtk::Label::new(Some(text));
        lbl.set_xalign(0.0);
        lbl.add_css_class("dim-label");
        boxed.append(&lbl);
    }
    let status = gtk::Label::new(None);
    status.set_xalign(0.0);
    status.add_css_class("dim-label");
    status.set_visible(false);
    boxed.append(&status);
    let spinner = gtk::Spinner::new();
    spinner.start();
    boxed.append(&spinner);

    let buffer = gtk::TextBuffer::new(None);
    let view = gtk::TextView::with_buffer(&buffer);
    view.set_editable(false);
    view.set_cursor_visible(false);
    view.set_monospace(true);
    view.add_css_class("output-view");
    if wrap {
        view.set_wrap_mode(gtk::WrapMode::WordChar);
    }
    let sc = gtk::ScrolledWindow::new();
    sc.set_hexpand(true);
    sc.set_vexpand(true);
    sc.add_css_class("output-scroll");
    sc.set_child(Some(&view));
    boxed.append(&sc);

    let close = gtk::Button::with_label(CLOSE);
    close.set_sensitive(false);
    let stop = gtk::Button::with_label("Stop");
    stop.add_css_class("destructive-action");
    stop.set_visible(false);
    let buttons = button_row();
    buttons.append(&stop);
    buttons.append(&close);
    boxed.append(&buttons);
    window.set_child(Some(&boxed));

    // Escape closes the window, but only once the command has finished.
    let close_btn = close.clone();
    close_on_escape_when(&window, move || close_btn.is_sensitive());

    // While the window is open, the application does not exit: closing the
    // main window (or letting it hide) must not
    // take down an update or an uninstall in progress.
    if let Some(app) = gio::Application::default() {
        let hold = Cell::new(Some(app.hold()));
        window.connect_hide(move |_| drop(hold.take()));
    }
    window.present();
    OutputWindow {
        window,
        status,
        spinner,
        buffer,
        view,
        close,
        stop,
        finished,
    }
}

impl OutputWindow {
    fn append(&self, text: &str) {
        let mut end = self.buffer.end_iter();
        self.buffer.insert(&mut end, text);
        let mark = self
            .buffer
            .create_mark(None, &self.buffer.end_iter(), false);
        self.view.scroll_to_mark(&mark, 0.0, false, 0.0, 1.0);
        self.buffer.delete_mark(&mark);
    }

    fn finish(&self) {
        self.stop.set_visible(false);
        self.spinner.stop();
        self.spinner.set_visible(false);
        self.finished.set(true);
        self.window.set_deletable(true);
        self.close.set_sensitive(true);
    }
}

enum Msg {
    Text(String),
    Done(bool, String),
}

struct Batch {
    text: String,
    done: Option<(bool, String)>,
}

/// Beyond this, control goes back to the UI before collecting more.
const BATCH_MAX_BYTES: usize = 64 * 1024;

/// Waits for a message then collects, without waiting, everything that has already arrived:
/// a chatty command (apt, flatpak) thus causes only one insertion and
/// one scroll per batch instead of one per line. `None` if the channel is
/// closed without a message.
async fn next_batch(rx: &async_channel::Receiver<Msg>) -> Option<Batch> {
    let mut batch = Batch {
        text: String::new(),
        done: None,
    };
    let mut msg = rx.recv().await.ok()?;
    loop {
        match msg {
            Msg::Text(text) => batch.text.push_str(&text),
            Msg::Done(ok, note) => {
                batch.done = Some((ok, note));
                break;
            }
        }
        if batch.text.len() >= BATCH_MAX_BYTES {
            break;
        }
        match rx.try_recv() {
            Ok(next) => msg = next,
            Err(_) => break,
        }
    }
    Some(batch)
}

/// Reads `pipe` line by line and forwards it as is. Non-UTF-8 text
/// is converted lossily rather than interrupting the read.
fn pump(pipe: impl std::io::Read, tx: &async_channel::Sender<Msg>) {
    use std::io::BufRead;
    let mut reader = std::io::BufReader::new(pipe);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let _ = tx.send_blocking(Msg::Text(String::from_utf8_lossy(&buf).into_owned()));
            }
        }
    }
}

/// Readable explanation of a command failure. `pkexec` returns 126 when
/// authentication is cancelled or refused, 127 when it cannot run:
/// without this line the user only sees an opaque code.
fn failure_note(program: &str, code: Option<i32>) -> String {
    let is_pkexec = std::path::Path::new(program)
        .file_name()
        .is_some_and(|n| n == "pkexec");
    let mut note = format!("[exit code {}]\n", code.unwrap_or(-1));
    match (is_pkexec, code) {
        (true, Some(126)) => {
            note.push_str("Authentication denied or cancelled.");
            note.push('\n');
        }
        (true, Some(127)) => {
            note.push_str("Could not get authorization (no authentication agent?).");
            note.push('\n');
        }
        _ => {}
    }
    note
}

fn spawn_error(program: &str, e: &std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::NotFound {
        format!(
            "{}\n",
            tf(
                "“{program}” was not found on this system.",
                &[("program", program)]
            )
        )
    } else {
        format!("{program} : {e}\n")
    }
}

#[derive(Default)]
struct Cancel {
    requested: AtomicBool,
    pgid: AtomicU32,
}

impl Cancel {
    fn requested(&self) -> bool {
        self.requested.load(Ordering::Relaxed)
    }

    /// Requests a stop: the running command (and its descendants, which share
    /// its process group) receives SIGTERM; the following steps do not start.
    fn interrupt(&self) {
        self.requested.store(true, Ordering::Relaxed);
        let pgid = self.pgid.load(Ordering::Relaxed);
        if pgid != 0 {
            let _ = Command::new("kill")
                .args(["-TERM", "--", &format!("-{pgid}")])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

/// Runs the steps one after another on a worker thread and sends
/// the output live. Stops at the first failure. `label`: `$ ...` line
/// shown before the step (absent when the window header already carries it).
fn run_in_thread(
    steps: Vec<(Vec<String>, Option<String>)>,
    tx: async_channel::Sender<Msg>,
    cancel: Arc<Cancel>,
) {
    std::thread::spawn(move || {
        let mut ok = true;
        for (argv, label) in steps {
            if cancel.requested() {
                ok = false;
                break;
            }
            if let Some(label) = label {
                let _ = tx.send_blocking(Msg::Text(format!("\n$ {label}\n")));
            }
            let Some((program, rest)) = argv.split_first() else {
                ok = false;
                break;
            };
            let spawned = Command::new(program)
                .args(rest)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                // Its own group: the interruption also reaches its descendants.
                .process_group(0)
                .spawn();
            let mut child = match spawned {
                Ok(c) => c,
                Err(e) => {
                    ok = false;
                    let _ = tx.send_blocking(Msg::Text(spawn_error(program, &e)));
                    break;
                }
            };
            cancel.pgid.store(child.id(), Ordering::Relaxed);
            // stderr is drained by a dedicated thread so the child process
            // does not block on a full pipe.
            let err_thread = child.stderr.take().map(|pipe| {
                let err_tx = tx.clone();
                std::thread::spawn(move || pump(pipe, &err_tx))
            });
            if let Some(pipe) = child.stdout.take() {
                pump(pipe, &tx);
            }
            if let Some(h) = err_thread {
                let _ = h.join();
            }
            let status = child.wait();
            cancel.pgid.store(0, Ordering::Relaxed);
            if !status.as_ref().is_ok_and(|s| s.success()) {
                ok = false;
                let code = status.ok().and_then(|s| s.code());
                let _ = tx.send_blocking(Msg::Text(failure_note(program, code)));
                break; // do not chain after a failure
            }
        }
        let _ = tx.send_blocking(Msg::Done(ok, String::new()));
    });
}

/// Live output window for `steps`; `on_done(ok)` is called at the end.
///
/// The command goes through the system command queue: if another is running,
/// the window opens right away with "Waiting..." and the command
/// starts in its turn. `key` identifies the operation (see [`present_existing`]).
fn stream_steps<F: Fn(bool) + 'static>(
    ui: OutputWindow,
    key: String,
    steps: Vec<(Vec<String>, Option<String>)>,
    on_done: F,
) {
    stream_job(
        ui,
        key,
        Some("Interrupted.".to_string()),
        move |tx, cancel| run_in_thread(steps, tx, cancel),
        on_done,
    );
}

/// Core of [`stream_steps`] and [`run_work`]: `start` launches the work on a
/// worker thread when the system command queue gives it the hand; it
/// sends its messages on `tx` and ends with `Msg::Done`.
///
/// `interrupted`: text shown when the user interrupts (`Some`: the "Interrupt"
/// button is offered). The window is then released without waiting;
/// the command queue only moves on when the work has really ended.
fn stream_job<S, F>(
    ui: OutputWindow,
    key: String,
    interrupted: Option<String>,
    start: S,
    on_done: F,
) where
    S: FnOnce(async_channel::Sender<Msg>, Arc<Cancel>) + 'static,
    F: Fn(bool) + 'static,
{
    let close_win = ui.window.clone();
    ui.close.connect_clicked(move |_| close_win.destroy());
    register(&key, &ui.window);

    let (tx, rx) = async_channel::unbounded::<Msg>();
    let cancel = Arc::new(Cancel::default());
    if let Some(note) = interrupted {
        ui.stop.set_visible(true);
        let cancel = cancel.clone();
        let (stop, finished, window) = (ui.stop.clone(), ui.finished.clone(), ui.window.clone());
        let (spinner, close, buffer) = (ui.spinner.clone(), ui.close.clone(), ui.buffer.clone());
        ui.stop.connect_clicked(move |_| {
            cancel.interrupt();
            stop.set_visible(false);
            spinner.stop();
            spinner.set_visible(false);
            finished.set(true);
            window.set_deletable(true);
            close.set_sensitive(true);
            let mut end = buffer.end_iter();
            buffer.insert(&mut end, &format!("\n{note}\n"));
        });
    }
    let status = ui.status.clone();
    let started = submit_job(move || {
        status.set_visible(false);
        start(tx, cancel);
    });
    if !started {
        ui.status
            .set_text("Waiting for the current operation to finish…");
        ui.status.set_visible(true);
    }

    glib::spawn_future_local(async move {
        let mut ok = false;
        while let Some(batch) = next_batch(&rx).await {
            if !batch.text.is_empty() {
                ui.append(&batch.text);
            }
            if let Some((final_ok, _)) = batch.done {
                ok = final_ok;
                break;
            }
        }
        let verdict = if ok {
            "Done ✓".to_string()
        } else {
            "Failed — see the output above.".to_string()
        };
        ui.append(&format!("\n{verdict}\n"));
        ui.finish();
        forget(&key);
        job_finished();
        on_done(ok);
    });
}

/// Runs a command with its live output, then calls
/// `on_success` if it succeeds. Relaunching the same command while it is
/// running (or waiting) brings its window forward.
pub fn run_process<F: Fn() + 'static>(
    parent: Option<&gtk::Window>,
    argv: Vec<String>,
    desc: &str,
    title: &str,
    on_success: F,
) {
    let key = format!("job:{}", argv.join(" "));
    if present_existing(&key) {
        return;
    }
    let ui = output_window(parent, title, (560, 360), Some(&format!("$ {desc}")), false);
    stream_steps(ui, key, vec![(argv, None)], move |ok| {
        if ok {
            on_success();
        }
    });
}

/// Chains several commands, showing their output
/// line by line; stops at the first failure. `on_done` is called at the end,
/// success or not (a step may have modified the system before failing).
pub fn run_steps<F: Fn() + 'static>(
    parent: Option<&gtk::Window>,
    steps: Vec<(Vec<String>, String)>,
    title: &str,
    on_done: F,
) {
    let key = format!(
        "job:{}",
        steps
            .iter()
            .map(|(argv, _)| argv.join(" "))
            .collect::<Vec<_>>()
            .join(" ; ")
    );
    if present_existing(&key) {
        return;
    }
    let ui = output_window(parent, title, (680, 460), None, true);
    let steps = steps
        .into_iter()
        .map(|(argv, label)| (argv, Some(label)))
        .collect();
    stream_steps(ui, key, steps, move |_| on_done());
}

/// Rust work (not a command) with its live output: `work`
/// runs on a worker thread, receives a log function and returns
/// success; it tries whatever it wants, including after a failure. Like
/// commands, it goes through the system command queue ("Waiting..."); `key`
/// identifies the operation (relaunching it while it runs brings its window forward),
/// `header` is shown at the top of the window. `on_done(ok)` is called at the end.
/// A `work` that panics counts as a failure.
pub fn run_work<W, F>(
    parent: Option<&gtk::Window>,
    key: &str,
    title: &str,
    header: Option<&str>,
    work: W,
    on_done: F,
) where
    W: FnOnce(&mut dyn FnMut(&str)) -> bool + Send + 'static,
    F: Fn(bool) + 'static,
{
    run_work_with(
        parent,
        key,
        title,
        header,
        "Window released: the operation finishes in the background.".to_string(),
        move |log, _cancelled| work(log),
        on_done,
    );
}

/// Like [`run_work`], but "Interrupt" is **real**: `work` also receives a
/// function that returns `true` as soon as the user has clicked, to be checked between
/// two steps to stop cleanly (the running command itself goes to
/// its end or its maximum timeout).
pub fn run_work_interruptible<W, F>(
    parent: Option<&gtk::Window>,
    key: &str,
    title: &str,
    header: Option<&str>,
    work: W,
    on_done: F,
) where
    W: FnOnce(&mut dyn FnMut(&str), &dyn Fn() -> bool) -> bool + Send + 'static,
    F: Fn(bool) + 'static,
{
    run_work_with(
        parent,
        key,
        title,
        header,
        "Stop requested: the operation stops after the current command.".to_string(),
        work,
        on_done,
    );
}

fn run_work_with<W, F>(
    parent: Option<&gtk::Window>,
    key: &str,
    title: &str,
    header: Option<&str>,
    interrupted_note: String,
    work: W,
    on_done: F,
) where
    W: FnOnce(&mut dyn FnMut(&str), &dyn Fn() -> bool) -> bool + Send + 'static,
    F: Fn(bool) + 'static,
{
    let key = format!("work:{key}");
    if present_existing(&key) {
        return;
    }
    let ui = output_window(parent, title, (680, 460), header, true);
    stream_job(
        ui,
        key,
        Some(interrupted_note),
        move |tx, cancel| {
            std::thread::spawn(move || {
                let sender = tx.clone();
                let mut log = move |text: &str| {
                    let _ = sender.send_blocking(Msg::Text(text.to_string()));
                };
                let is_cancelled = move || cancel.requested();
                let ok = work(&mut log, &is_cancelled);
                let _ = tx.send_blocking(Msg::Done(ok, String::new()));
            });
        },
        on_done,
    );
}

/// Progress window of the application update.
///
/// `work` runs on a worker thread: it receives a log function
/// and returns `(success, final message)`. The button becomes "Restart now"
/// on success. Only one at a time; it does not go through the
/// system command queue (it does not touch dpkg) and thus runs
/// in parallel with an uninstall, but it counts for [`jobs_active`].
/// `restart` does not depend on the main window: the button works even if
/// it has been closed in the meantime.
pub fn run_update<W, R>(parent: Option<&gtk::Window>, work: W, restart: R)
where
    W: FnOnce(&mut dyn FnMut(&str)) -> (bool, String) + Send + 'static,
    R: Fn() + 'static,
{
    const KEY: &str = "update";
    if present_existing(KEY) {
        return;
    }
    UPDATING.with(|u| u.set(true));
    let ui = output_window(parent, "Updating…", (620, 400), None, false);
    register(KEY, &ui.window);

    let (tx, rx) = async_channel::unbounded::<Msg>();
    std::thread::spawn(move || {
        let sender = tx.clone();
        let mut log = move |text: &str| {
            let _ = sender.send_blocking(Msg::Text(text.to_string()));
        };
        let (ok, msg) = work(&mut log);
        let _ = tx.send_blocking(Msg::Done(ok, msg));
    });

    glib::spawn_future_local(async move {
        let (mut ok, mut msg) = (false, "Failed.".to_string());
        while let Some(batch) = next_batch(&rx).await {
            if !batch.text.is_empty() {
                ui.append(&batch.text);
            }
            if let Some((final_ok, final_msg)) = batch.done {
                (ok, msg) = (final_ok, final_msg);
                break;
            }
        }
        ui.append(&format!("\n{msg}\n"));
        ui.finish();
        forget(KEY);
        UPDATING.with(|u| u.set(false));
        if ok {
            ui.append("Update installed. Restarting…\n");
            ui.close.set_label("Restart now");
            ui.close.add_css_class("suggested-action");
            ui.close.connect_clicked(move |_| restart());
        } else {
            let win = ui.window.clone();
            ui.close.connect_clicked(move |_| win.destroy());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn batch_of(msgs: Vec<Msg>) -> Vec<Batch> {
        let (tx, rx) = async_channel::unbounded();
        for m in msgs {
            tx.send_blocking(m).unwrap();
        }
        drop(tx);
        glib::MainContext::new().block_on(async {
            let mut out = Vec::new();
            while let Some(b) = next_batch(&rx).await {
                out.push(b);
            }
            out
        })
    }

    #[test]
    fn queued_lines_are_grouped_in_one_batch() {
        let batches = batch_of(vec![
            Msg::Text("a\n".into()),
            Msg::Text("b\n".into()),
            Msg::Text("c\n".into()),
        ]);
        assert_eq!(batches.len(), 1);
        assert_eq!(batches[0].text, "a\nb\nc\n");
        assert!(batches[0].done.is_none());
    }

    #[test]
    fn done_ends_the_batch_and_is_reported() {
        let batches = batch_of(vec![
            Msg::Text("x\n".into()),
            Msg::Done(true, "ok".into()),
            Msg::Text("after\n".into()),
        ]);
        assert_eq!(batches[0].text, "x\n");
        assert_eq!(batches[0].done, Some((true, "ok".to_string())));
        // The text posted after the end is not mixed into this batch.
        assert_eq!(batches[1].text, "after\n");
    }

    #[test]
    fn a_flood_is_split_in_bounded_batches() {
        let line = "y".repeat(1024) + "\n";
        let msgs = (0..200).map(|_| Msg::Text(line.clone())).collect();
        let batches = batch_of(msgs);
        assert!(batches.len() > 1);
        assert_eq!(
            batches.iter().map(|b| b.text.len()).sum::<usize>(),
            200 * 1025
        );
    }

    #[test]
    fn interrupting_stops_the_command_and_its_descendants() {
        let cancel = Cancel::default();
        // A shell that launches a descendant: both in the same group.
        let mut child = Command::new("sh")
            .args(["-c", "sleep 30 & wait"])
            .process_group(0)
            .spawn()
            .unwrap();
        cancel.pgid.store(child.id(), Ordering::Relaxed);
        assert!(!cancel.requested());
        cancel.interrupt();
        let status = child.wait().unwrap();
        assert!(cancel.requested());
        assert!(!status.success(), "killed by SIGTERM: {status:?}");
    }

    #[test]
    fn interrupting_without_a_running_command_only_flags_it() {
        let cancel = Cancel::default();
        cancel.interrupt();
        assert!(cancel.requested());
        assert_eq!(cancel.pgid.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn jobs_run_one_after_the_other() {
        let mut q = JobQueue::new();
        assert_eq!(q.submit("a"), Some("a"));
        assert_eq!(q.submit("b"), None);
        assert_eq!(q.submit("c"), None);
        assert!(q.running);
        // "a" finishes: "b" takes over, then "c", then the queue empties.
        assert_eq!(q.finish(), Some("b"));
        assert_eq!(q.finish(), Some("c"));
        assert!(q.running);
        assert_eq!(q.finish(), None);
        assert!(!q.running);
        // Empty queue: the next one starts immediately.
        assert_eq!(q.submit("d"), Some("d"));
    }

    #[test]
    fn an_update_in_progress_counts_as_an_active_job() {
        // Dedicated test thread: `thread_local`s are private to this test.
        assert!(!jobs_active());
        UPDATING.with(|u| u.set(true));
        assert!(jobs_active(), "blocks Quit, the idle shutdown, the restart");
        UPDATING.with(|u| u.set(false));
        assert!(!jobs_active());
        JOBS.with(|q| q.borrow_mut().running = true);
        assert!(jobs_active());
        JOBS.with(|q| q.borrow_mut().running = false);
    }

    #[test]
    fn failure_note_names_the_exit_code() {
        assert_eq!(failure_note("apt-get", Some(100)), "[exit code 100]\n");
        assert_eq!(failure_note("apt-get", None), "[exit code -1]\n");
    }

    #[test]
    fn failure_note_explains_pkexec_refusals_only_for_pkexec() {
        let denied = failure_note("/usr/bin/pkexec", Some(126));
        assert!(denied.starts_with("[exit code 126]\n"));
        assert_eq!(denied.lines().count(), 2);
        let missing = failure_note("pkexec", Some(127));
        assert_eq!(missing.lines().count(), 2);
        assert_ne!(denied, missing);
        // Another program returning 126 is not a refused authentication.
        assert_eq!(failure_note("rm", Some(126)).lines().count(), 1);
        assert_eq!(failure_note("pkexec", Some(1)).lines().count(), 1);
    }

    #[test]
    fn spawn_error_distinguishes_a_missing_program() {
        let missing = std::io::Error::from(std::io::ErrorKind::NotFound);
        let msg = spawn_error("flatpak", &missing);
        assert!(msg.contains("flatpak") && msg.ends_with('\n'));
        let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        let msg = spawn_error("flatpak", &denied);
        assert!(msg.starts_with("flatpak : ") && msg.ends_with('\n'));
        assert_ne!(msg, spawn_error("flatpak", &missing));
    }

    #[test]
    fn single_instance_lookup_finds_only_open_windows() {
        // `Some(true)`: open; `Some(false)`: still referenced but hidden.
        let open = |w: &Option<bool>| w.filter(|visible| *visible).map(|_| "win");
        let mut map: HashMap<String, Option<bool>> = HashMap::new();
        assert_eq!(open_entry(&map, "a", open), None, "nothing registered");
        map.insert("a".into(), Some(true));
        map.insert("hidden".into(), Some(false));
        map.insert("gone".into(), None);
        assert_eq!(open_entry(&map, "a", open), Some("win"));
        assert_eq!(open_entry(&map, "hidden", open), None);
        assert_eq!(open_entry(&map, "gone", open), None);
        // One key does not shadow another.
        assert_eq!(open_entry(&map, "b", open), None);
    }

    #[test]
    fn forget_drops_the_registered_window_so_the_operation_can_restart() {
        let empty = glib::WeakRef::<gtk::Window>::new();
        SINGLE.with(|m| m.borrow_mut().insert("k".into(), empty));
        assert!(SINGLE.with(|m| m.borrow().contains_key("k")));
        forget("k");
        assert!(!SINGLE.with(|m| m.borrow().contains_key("k")));
        forget("k"); // no effect the second time
                     // A released window is not "open".
        assert!(!present_existing("never-registered"));
    }
}
