//! "Maintenance" window.
//!
//! Analysis (`du`, `journalctl`, `apt-get -s`) and cleaning run on a **worker thread** (`async-channel` +
//! `glib::spawn_future_local`). Command output is read line by line (`stdout` + `stderr` drained by a
//! dedicated thread). Output is local (`Output`) because `dialogs::run_steps` stops at the first failure
//! whereas every ticked box must be attempted. The list is re-analysed when cleaning ends.

use gtk::gio;
use gtk::glib;
use gtk::prelude::*;
use pop_tools_ui::dialogs;
use pop_tools_ui::widgets::{card, footer, footer_button, margins, style_window, ButtonKind};
use pop_tools_ui::{apply, Appearance};
use std::cell::{Cell, RefCell};
use std::io::BufRead;
use std::process::{Command, Stdio};
use std::rc::Rc;

use crate::clean;
use crate::measure::{autoremove_count, du, human, journal_size};
use crate::tasks::{self, Sizer, Step, Task, TASKS};
use pop_tools_ui::i18n::tf;

pub const APP_ID: &str = "com.github.cosmicmaintenance.rs";

thread_local! {
    static WINDOW: RefCell<Option<Rc<Ui>>> = const { RefCell::new(None) };
}

struct RowRef {
    key: &'static str,
    check: gtk::CheckButton,
    size: gtk::Label,
}

struct Ui {
    window: gtk::ApplicationWindow,
    total: gtk::Label,
    spinner: gtk::Spinner,
    rescan: gtk::Button,
    clean_btn: gtk::Button,
    rows: Vec<RowRef>,
    scanning: Cell<bool>,
    /// A cleanup is open: a second click does not double it.
    cleaning: Cell<bool>,
}

pub fn run() -> glib::ExitCode {
    pop_tools_ui::prefer_software_renderer();
    let app = gtk::Application::builder().application_id(APP_ID).build();
    app.connect_startup(|_| {
        if let Some(display) = gtk::gdk::Display::default() {
            apply(&Appearance::shared(), &display);
        }
    });
    app.connect_activate(|app| {
        if let Some(w) = app.windows().first() {
            w.present();
            return;
        }
        let ui = Ui::new(app);
        WINDOW.with(|w| *w.borrow_mut() = Some(ui.clone()));
        ui.window.present();
    });
    app.run_with_args::<&str>(&[])
}

fn append(buffer: &gtk::TextBuffer, view: &gtk::TextView, text: &str) {
    let mut end = buffer.end_iter();
    buffer.insert(&mut end, text);
    let mark = buffer.create_mark(None, &buffer.end_iter(), false);
    view.scroll_to_mark(&mark, 0.0, false, 0.0, 1.0);
    buffer.delete_mark(&mark);
}

fn task_row(task: &Task) -> (gtk::Box, RowRef) {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.add_css_class("setting-row");

    let check = gtk::CheckButton::new();
    check.set_active(task.checked_by_default());
    check.set_valign(gtk::Align::Center);
    row.append(&check);

    let txt = gtk::Box::new(gtk::Orientation::Vertical, 2);
    txt.set_hexpand(true);
    let title = gtk::Label::new(Some(task.title));
    title.set_xalign(0.0);
    title.add_css_class("heading");
    let desc = gtk::Label::new(Some(task.desc));
    desc.set_xalign(0.0);
    desc.set_wrap(true);
    desc.add_css_class("dim-label");
    txt.append(&title);
    txt.append(&desc);
    row.append(&txt);

    let size = gtk::Label::new(Some("…"));
    size.set_xalign(1.0);
    size.set_valign(gtk::Align::Center);
    size.add_css_class("dim-label");
    row.append(&size);

    (
        row,
        RowRef {
            key: task.key,
            check,
            size,
        },
    )
}

impl Ui {
    fn new(app: &gtk::Application) -> Rc<Ui> {
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title("Maintenance".to_string())
            .build();
        window.set_default_size(620, 660);
        style_window(&window);

        let rescan = gtk::Button::from_icon_name("view-refresh-symbolic");
        rescan.set_tooltip_text(Some("Scan again"));
        if let Some(header) = window.titlebar().and_downcast::<gtk::HeaderBar>() {
            header.pack_end(&rescan);
        }

        let boxed = gtk::Box::new(gtk::Orientation::Vertical, 12);
        margins(&boxed, 20);
        window.set_child(Some(&boxed));

        // Title (reclaimable space) + activity indicator.
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let total = gtk::Label::new(None);
        total.set_xalign(0.0);
        total.set_hexpand(true);
        total.add_css_class("dialog-title");
        let spinner = gtk::Spinner::new();
        spinner.set_valign(gtk::Align::Center);
        spinner.set_visible(false);
        head.append(&total);
        head.append(&spinner);
        boxed.append(&head);

        let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let tasks_card = card(&list);
        let mut rows = Vec::with_capacity(TASKS.len());
        for task in TASKS {
            let (row, row_ref) = task_row(task);
            tasks_card.append(&row);
            rows.push(row_ref);
        }
        let sc = gtk::ScrolledWindow::new();
        sc.set_hexpand(true);
        sc.set_vexpand(true);
        sc.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        sc.set_child(Some(&list));
        boxed.append(&sc);

        let clean_btn = footer_button("Clean selection", ButtonKind::Suggested);
        boxed.append(&footer(&[&clean_btn]));

        let ui = Rc::new(Ui {
            window: window.clone(),
            total,
            spinner,
            rescan: rescan.clone(),
            clean_btn: clean_btn.clone(),
            rows,
            scanning: Cell::new(false),
            cleaning: Cell::new(false),
        });

        let weak = Rc::downgrade(&ui);
        rescan.connect_clicked(move |_| {
            if let Some(o) = weak.upgrade() {
                o.scan();
            }
        });
        let weak = Rc::downgrade(&ui);
        clean_btn.connect_clicked(move |_| {
            if let Some(o) = weak.upgrade() {
                o.confirm_clean();
            }
        });

        let key = gtk::EventControllerKey::new();
        let win = window.downgrade();
        key.connect_key_pressed(move |_, keyval, _, _| {
            if keyval == gtk::gdk::Key::Escape {
                if let Some(win) = win.upgrade() {
                    win.close();
                }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        window.add_controller(key);

        window.connect_close_request(|_| {
            WINDOW.with(|w| w.borrow_mut().take());
            glib::Propagation::Proceed
        });

        ui.scan();
        ui
    }

    fn set_scanning(&self, scanning: bool) {
        self.scanning.set(scanning);
        self.spinner.set_visible(scanning);
        if scanning {
            self.spinner.start();
        } else {
            self.spinner.stop();
        }
        self.rescan.set_sensitive(!scanning);
    }

    fn scan(self: &Rc<Self>) {
        if self.scanning.get() {
            return;
        }
        self.set_scanning(true);
        self.total.set_text("Scanning…");
        self.clean_btn.set_sensitive(false);
        for r in &self.rows {
            r.size.set_text("…");
        }

        let (tx, rx) = async_channel::bounded::<ScanResult>(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(ScanResult::measure());
        });

        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = rx.recv().await.ok();
            let Some(o) = weak.upgrade() else { return };
            o.set_scanning(false);
            match result {
                Some(result) => o.apply_scan(&result),
                // Measurement lost (dead thread): do not leave "Analyzing...".
                None => {
                    o.total.set_text("Nothing to clean ✓");
                    o.clean_btn.set_sensitive(true);
                }
            }
        });
    }

    fn apply_scan(&self, result: &ScanResult) {
        let mut total: u64 = 0;
        for (r, size) in self.rows.iter().zip(&result.sizes) {
            match size {
                Some(n) => {
                    r.size.set_text(&human(*n));
                    total += n;
                }
                None => {
                    if r.key == "orphans" && result.orphans > 0 {
                        r.size
                            .set_text(&tf("{n} packages", &[("n", &result.orphans.to_string())]));
                    } else {
                        r.size.set_text("(computed while cleaning)");
                    }
                }
            }
        }
        if total > 0 {
            self.total
                .set_text(&tf("Reclaimable space: {size}", &[("size", &human(total))]));
        } else {
            self.total.set_text("Nothing to clean ✓");
        }
        self.clean_btn.set_sensitive(true);
    }

    fn selected(&self) -> Vec<&'static Task> {
        let checked: Vec<bool> = self.rows.iter().map(|r| r.check.is_active()).collect();
        tasks::select(&checked)
    }

    fn confirm_clean(self: &Rc<Self>) {
        let chosen = self.selected();
        if chosen.is_empty() || self.cleaning.get() {
            return;
        }
        let items = chosen
            .iter()
            .map(|task| format!("• {}", task.title))
            .collect::<Vec<_>>()
            .join("\n");
        let body = tf("Clean the selected items?\n\n{items}", &[("items", &items)]);

        // Non-modal box, cancelled with the window: "Confirm" acts on it.
        // It runs exactly the displayed list (`chosen`, frozen here): ticking
        // a box while the dialog is open does not change what goes out.
        let weak = Rc::downgrade(self);
        dialogs::ask(&self.window, &body, move || {
            if let Some(o) = weak.upgrade() {
                o.run_clean(&chosen);
            }
        });
    }

    fn run_clean(self: &Rc<Self>, chosen: &[&'static Task]) {
        let steps = tasks::build_steps(chosen);
        if steps.is_empty() || self.cleaning.replace(true) {
            return;
        }
        self.run_steps(steps, "Cleaning…");
    }

    fn run_steps(self: &Rc<Self>, steps: Vec<Step>, title: &str) {
        let out = Output::open(&self.window, title);

        let (tx, rx) = async_channel::unbounded::<CleanMsg>();
        std::thread::spawn(move || {
            let mut ok = true;
            for step in &steps {
                match step {
                    Step::Command { argv, label } => {
                        let _ = tx.send_blocking(CleanMsg::Line(format!("\n$ {label}\n")));
                        if !run_command(argv, &tx) {
                            ok = false;
                        }
                    }
                    Step::UserCache => {
                        let _ =
                            tx.send_blocking(CleanMsg::Line("\n$ empty ~/.cache\n".to_string()));
                        ok &= report(&tx, clean::empty_dir(&common::xdg::home().join(".cache")));
                    }
                    Step::Trash => {
                        let _ =
                            tx.send_blocking(CleanMsg::Line("\n$ empty the trash\n".to_string()));
                        ok &= report(&tx, clean::empty_trash());
                    }
                }
            }
            let _ = tx.send_blocking(CleanMsg::Done(ok));
        });

        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let mut verdict = false;
            while let Ok(msg) = rx.recv().await {
                match msg {
                    CleanMsg::Line(text) => out.append(&text),
                    CleanMsg::Done(ok) => {
                        verdict = ok;
                        break;
                    }
                }
            }
            let verdict_text = if verdict {
                "Done ✓".to_string()
            } else {
                "Failed — see output.".to_string()
            };
            out.append(&format!("\n{verdict_text}\n"));
            out.finish();
            if let Some(o) = weak.upgrade() {
                o.cleaning.set(false);
                o.scan();
            }
        });
    }
}

/// Live output window (non-modal): spinner, text, "Close" active
/// once the cleanup is done. While it runs, the window cannot be closed and
/// holds the application (closing the main window does not interrupt it).
struct Output {
    window: gtk::Window,
    spinner: gtk::Spinner,
    buffer: gtk::TextBuffer,
    view: gtk::TextView,
    close: gtk::Button,
    finished: Rc<Cell<bool>>,
}

impl Output {
    fn open(parent: &gtk::ApplicationWindow, title: &str) -> Output {
        let window = dialogs::dialog_window(parent, title);
        window.set_default_size(680, 460);
        window.set_deletable(false);
        let finished = Rc::new(Cell::new(false));
        let done = finished.clone();
        window.connect_close_request(move |_| {
            if done.get() {
                glib::Propagation::Proceed
            } else {
                glib::Propagation::Stop
            }
        });
        if let Some(app) = gio::Application::default() {
            let hold = Cell::new(Some(app.hold()));
            window.connect_hide(move |_| drop(hold.take()));
        }

        let boxed = gtk::Box::new(gtk::Orientation::Vertical, 10);
        margins(&boxed, 16);
        let spinner = gtk::Spinner::new();
        spinner.start();
        boxed.append(&spinner);
        let buffer = gtk::TextBuffer::new(None);
        let view = gtk::TextView::with_buffer(&buffer);
        view.set_editable(false);
        view.set_cursor_visible(false);
        view.set_monospace(true);
        view.add_css_class("output-view");
        view.set_wrap_mode(gtk::WrapMode::WordChar);
        let sc = gtk::ScrolledWindow::new();
        sc.set_hexpand(true);
        sc.set_vexpand(true);
        sc.add_css_class("output-scroll");
        sc.set_child(Some(&view));
        boxed.append(&sc);
        let close = footer_button("Close", ButtonKind::Normal);
        close.set_sensitive(false);
        boxed.append(&footer(&[&close]));
        window.set_child(Some(&boxed));

        let win = window.downgrade();
        close.connect_clicked(move |_| {
            if let Some(win) = win.upgrade() {
                win.destroy();
            }
        });
        window.present();
        Output {
            window,
            spinner,
            buffer,
            view,
            close,
            finished,
        }
    }

    fn append(&self, text: &str) {
        append(&self.buffer, &self.view, text);
    }

    /// End of the cleanup: no more spinner, window closable (button or Escape).
    fn finish(&self) {
        self.spinner.stop();
        self.spinner.set_visible(false);
        self.finished.set(true);
        self.window.set_deletable(true);
        self.close.set_sensitive(true);
        dialogs::close_on_escape(&self.window);
    }
}

/// Result of a local step: "ok" or the error; returns `true` on success.
fn report(tx: &async_channel::Sender<CleanMsg>, result: std::io::Result<()>) -> bool {
    match result {
        Ok(()) => {
            let _ = tx.send_blocking(CleanMsg::Line("ok\n".to_string()));
            true
        }
        Err(e) => {
            let _ = tx.send_blocking(CleanMsg::Line(format!("{e}\n")));
            false
        }
    }
}

/// Explanation of a command failure: exit code, and for `pkexec` the
/// cause of a 126 (authentication refused or cancelled) or a 127.
fn failure_note(program: &str, code: Option<i32>) -> String {
    let mut note = format!("[code {}]\n", code.unwrap_or(-1));
    if program == "pkexec" {
        match code {
            Some(126) => {
                note.push_str("Authentication refused or cancelled.");
                note.push('\n');
            }
            Some(127) => {
                note.push_str(
                    "Authorization could not be obtained (authentication agent missing?).",
                );
                note.push('\n');
            }
            _ => {}
        }
    }
    note
}

/// Runs a command, sends its output line by line. Returns `false` on
/// failure (spawn failed or non-zero return code).
fn run_command(argv: &[String], tx: &async_channel::Sender<CleanMsg>) -> bool {
    let spawned = Command::new(&argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match spawned {
        Ok(c) => c,
        Err(e) => {
            let msg = if e.kind() == std::io::ErrorKind::NotFound {
                tf(
                    "\"{program}\" was not found on this system.",
                    &[("program", &argv[0])],
                )
            } else {
                e.to_string()
            };
            let _ = tx.send_blocking(CleanMsg::Line(format!("{msg}\n")));
            return false;
        }
    };

    // stderr drained by a dedicated thread (full pipe = blocked child process).
    let err_pipe = child.stderr.take();
    let err_tx = tx.clone();
    let err_thread = err_pipe.map(|pipe| {
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(pipe).lines().map_while(Result::ok) {
                let _ = err_tx.send_blocking(CleanMsg::Line(format!("{line}\n")));
            }
        })
    });
    if let Some(pipe) = child.stdout.take() {
        for line in std::io::BufReader::new(pipe).lines().map_while(Result::ok) {
            let _ = tx.send_blocking(CleanMsg::Line(format!("{line}\n")));
        }
    }
    if let Some(h) = err_thread {
        let _ = h.join();
    }
    let status = child.wait();
    let code = status.as_ref().ok().and_then(|s| s.code());
    let success = status.map(|s| s.success()).unwrap_or(false);
    if !success {
        let _ = tx.send_blocking(CleanMsg::Line(failure_note(&argv[0], code)));
    }
    success
}

enum CleanMsg {
    Line(String),
    Done(bool),
}

struct ScanResult {
    /// Reclaimable size per task (in the order of [`TASKS`]): `None` for
    /// tasks with no a priori computation (`orphans`, `flatpak`).
    sizes: Vec<Option<u64>>,
    orphans: usize,
}

impl ScanResult {
    fn measure() -> ScanResult {
        let sizes = TASKS
            .iter()
            .map(|task| match task.sizer {
                Sizer::Journal => Some(journal_size()),
                Sizer::DuAbs(_) | Sizer::DuHome(_) => {
                    Some(tasks::sizer_path(task.sizer).map(|p| du(&p)).unwrap_or(0))
                }
                Sizer::Deferred => None,
            })
            .collect();
        ScanResult {
            sizes,
            orphans: autoremove_count(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failure_note_names_the_code() {
        assert_eq!(failure_note("flatpak", Some(1)), "[code 1]\n");
        assert_eq!(failure_note("flatpak", None), "[code -1]\n");
    }

    #[test]
    fn failure_note_explains_pkexec_refusals_only_for_pkexec() {
        assert_eq!(failure_note("pkexec", Some(126)).lines().count(), 2);
        assert_eq!(failure_note("pkexec", Some(127)).lines().count(), 2);
        assert_eq!(failure_note("pkexec", Some(1)).lines().count(), 1);
        assert_eq!(failure_note("rm", Some(126)).lines().count(), 1);
    }
}
