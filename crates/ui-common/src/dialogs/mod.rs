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

mod confirm;
mod run;

pub use confirm::{ask, ask_detached, busy, confirm, error, info, prompt, Busy, Confirmation};
pub use run::{run_process, run_steps, run_update, run_work, run_work_interruptible};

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

#[cfg(test)]
mod tests;
