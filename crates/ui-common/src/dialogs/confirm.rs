use super::*;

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
