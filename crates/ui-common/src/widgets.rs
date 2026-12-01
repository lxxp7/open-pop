//! The classes (`section-title`, `setting-card`, `setting-row`) are styled by
//! [`crate::css::SURFACES`] in any [`DIALOG_CLASS`] window.

use gtk::prelude::*;

use crate::appearance::{apply, Appearance};
use crate::css::DIALOG_CLASS;
use crate::dialogs::{button_row, close_on_escape};

pub fn margins(w: &impl IsA<gtk::Widget>, m: i32) {
    let w = w.as_ref();
    w.set_margin_top(m);
    w.set_margin_bottom(m);
    w.set_margin_start(m);
    w.set_margin_end(m);
}

pub fn group(boxed: &gtk::Box, title: &str) {
    let lbl = gtk::Label::new(Some(&title.to_uppercase()));
    lbl.set_xalign(0.0);
    lbl.add_css_class("section-title");
    boxed.append(&lbl);
}

pub fn card(boxed: &gtk::Box) -> gtk::Box {
    let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
    card.add_css_class("setting-card");
    boxed.append(&card);
    card
}

pub fn section(boxed: &gtk::Box, title: &str) -> gtk::Box {
    group(boxed, title);
    card(boxed)
}

pub fn row(card: &gtk::Box, label_text: &str, widget: &impl IsA<gtk::Widget>) -> gtk::Box {
    let r = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    r.add_css_class("setting-row");
    let lab = gtk::Label::new(Some(label_text));
    lab.set_xalign(0.0);
    lab.set_hexpand(true);
    lab.set_wrap(true);
    widget.as_ref().set_valign(gtk::Align::Center);
    r.append(&lab);
    r.append(widget);
    card.append(&r);
    r
}

/// `title + hint | control` row of a card, for settings that
/// need an explanation: the hint is written under the title, small and
/// muted (size relative to the system's). Returns the row.
pub fn titled_row(
    card: &gtk::Box,
    title: &str,
    hint: Option<&str>,
    widget: &impl IsA<gtk::Widget>,
) -> gtk::Box {
    build_titled_row(card, title, hint, widget, false)
}

/// Same as [`titled_row`] with a bold title and a regular-size hint.
pub fn headed_row(
    card: &gtk::Box,
    title: &str,
    hint: Option<&str>,
    widget: &impl IsA<gtk::Widget>,
) -> gtk::Box {
    build_titled_row(card, title, hint, widget, true)
}

fn build_titled_row(
    card: &gtk::Box,
    title: &str,
    hint: Option<&str>,
    widget: &impl IsA<gtk::Widget>,
    heading: bool,
) -> gtk::Box {
    let r = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    r.add_css_class("setting-row");
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.set_valign(gtk::Align::Center);
    let head = gtk::Label::new(Some(title));
    head.set_xalign(0.0);
    head.set_wrap(true);
    if heading {
        head.add_css_class("heading");
    }
    text.append(&head);
    if let Some(hint) = hint {
        let sub = gtk::Label::new(Some(hint));
        sub.set_xalign(0.0);
        sub.set_wrap(true);
        sub.add_css_class("dim-label");
        if !heading {
            sub.add_css_class("caption");
        }
        text.append(&sub);
    }
    widget.as_ref().set_valign(gtk::Align::Center);
    r.append(&text);
    r.append(widget);
    card.append(&r);
    r
}

/// Horizontal slider with its value on the right. `digits`: decimals shown;
/// `on_change` is only called for a user change (not for
/// the initial value).
pub fn slider(
    lo: f64,
    hi: f64,
    step: f64,
    digits: i32,
    value: f64,
    on_change: impl Fn(f64) + 'static,
) -> gtk::Scale {
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, lo, hi, step);
    scale.set_digits(digits);
    scale.set_draw_value(true);
    scale.set_value_pos(gtk::PositionType::Right);
    scale.set_width_request(220);
    scale.set_value(value.clamp(lo, hi));
    scale.connect_value_changed(move |s| on_change(s.value()));
    scale
}

pub fn spin(
    lo: f64,
    hi: f64,
    step: f64,
    digits: u32,
    value: f64,
    on_change: impl Fn(f64) + 'static,
) -> gtk::SpinButton {
    let spin = gtk::SpinButton::with_range(lo, hi, step);
    spin.set_digits(digits);
    spin.set_numeric(true);
    spin.set_value(value.clamp(lo, hi));
    spin.connect_value_changed(move |s| on_change(s.value()));
    spin
}

/// Dropdown of `(key, label)` choices. `active`: the chosen key; a
/// key outside the list selects nothing (a hand-edited file's value
/// is not rewritten until the user chooses). `on_change`
/// receives the key chosen by the user.
pub fn dropdown(
    options: &[(&str, &str)],
    active: &str,
    on_change: impl Fn(&str) + 'static,
) -> gtk::DropDown {
    let labels: Vec<&str> = options.iter().map(|(_, label)| *label).collect();
    let keys: Vec<String> = options.iter().map(|(key, _)| key.to_string()).collect();
    let dd = gtk::DropDown::from_strings(&labels);
    dd.set_selected(
        keys.iter()
            .position(|k| k == active)
            .map_or(gtk::INVALID_LIST_POSITION, |i| i as u32),
    );
    dd.connect_selected_notify(move |d| {
        if let Some(key) = keys.get(d.selected() as usize) {
            on_change(key);
        }
    });
    dd
}

pub fn parse_hex(text: &str) -> Option<(f32, f32, f32)> {
    let digits = text.trim().strip_prefix('#').unwrap_or(text.trim());
    let full: String = match digits.len() {
        3 => digits.chars().flat_map(|c| [c, c]).collect(),
        6 => digits.to_string(),
        _ => return None,
    };
    if !full.is_ascii() {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&full[i..i + 2], 16).ok();
    Some((
        f32::from(byte(0)?) / 255.0,
        f32::from(byte(2)?) / 255.0,
        f32::from(byte(4)?) / 255.0,
    ))
}

pub fn format_hex(r: f32, g: f32, b: f32) -> String {
    let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02X}{:02X}{:02X}", byte(r), byte(g), byte(b))
}

/// Color button (non-modal chooser, no transparency) that returns and
/// takes `#RRGGBB`. Invalid text gives white.
pub fn color_button(hex: &str, on_change: impl Fn(String) + 'static) -> gtk::ColorDialogButton {
    let dialog = gtk::ColorDialog::builder()
        .modal(false)
        .with_alpha(false)
        .build();
    let button = gtk::ColorDialogButton::new(Some(dialog));
    set_color(&button, hex);
    button.connect_rgba_notify(move |b| {
        let c = b.rgba();
        on_change(format_hex(c.red(), c.green(), c.blue()));
    });
    button
}

fn set_color(button: &gtk::ColorDialogButton, hex: &str) {
    let (r, g, b) = parse_hex(hex).unwrap_or((1.0, 1.0, 1.0));
    button.set_rgba(&gtk::gdk::RGBA::new(r, g, b, 1.0));
}

pub fn scrolled_page(content: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    let scroller = gtk::ScrolledWindow::new();
    scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroller.set_propagate_natural_height(true);
    scroller.set_child(Some(content));
    scroller
}

/// Gives a window the suite's style: [`DIALOG_CLASS`] class (backgrounds,
/// buttons, fields, switches, text size) and a consistent
/// title bar (window title, window buttons).
///
/// The window rereads the shared organizer appearance on each focus gain
/// (a small file; [`apply`] only reloads the CSS if it changed): a
/// theme changed in the organizer reaches an already open window, without a timer.
pub fn style_window(win: &impl IsA<gtk::Window>) {
    let win = win.as_ref();
    win.add_css_class(DIALOG_CLASS);
    win.connect_is_active_notify(|w| {
        if w.is_active() {
            apply(&Appearance::shared(), &WidgetExt::display(w));
        }
    });
    let bar = gtk::HeaderBar::new();
    bar.set_show_title_buttons(true);
    win.set_titlebar(Some(&bar));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    Normal,
    Suggested,
    Destructive,
}

impl ButtonKind {
    pub(crate) fn css_class(self) -> Option<&'static str> {
        match self {
            ButtonKind::Normal => None,
            ButtonKind::Suggested => Some("suggested-action"),
            ButtonKind::Destructive => Some("destructive-action"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipKind {
    Neutral,
    Accent,
    Danger,
}

pub fn chip(text: &str, kind: ChipKind) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.add_css_class("chip");
    match kind {
        ChipKind::Neutral => {}
        ChipKind::Accent => label.add_css_class("accent"),
        ChipKind::Danger => label.add_css_class("danger"),
    }
    label.set_valign(gtk::Align::Center);
    label
}

pub fn footer_button(label: &str, kind: ButtonKind) -> gtk::Button {
    let b = gtk::Button::with_label(label);
    if let Some(class) = kind.css_class() {
        b.add_css_class(class);
    }
    b
}

pub fn footer(buttons: &[&gtk::Button]) -> gtk::Box {
    let row = button_row();
    row.set_margin_top(10);
    for b in buttons {
        row.append(*b);
    }
    row
}

pub struct SettingsWindow {
    pub window: gtk::Window,
    pub content: gtk::Box,
}

impl SettingsWindow {
    /// `parent`: window to attach this one to (`None`: independent).
    /// It is only shown by [`SettingsWindow::present`].
    pub fn new(parent: Option<&gtk::Window>, title: &str, size: (i32, i32)) -> SettingsWindow {
        let window = gtk::Window::builder().title(title).build();
        window.set_transient_for(parent);
        window.set_default_size(size.0, size.1);
        style_window(&window);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
        margins(&content, 20);
        window.set_child(Some(&scrolled_page(&content)));
        close_on_escape(&window);
        SettingsWindow { window, content }
    }

    pub fn section(&self, title: &str) -> gtk::Box {
        section(&self.content, title)
    }

    pub fn footer(&self, buttons: &[&gtk::Button]) {
        self.content.append(&footer(buttons));
    }

    pub fn present(&self) {
        self.window.present();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_colours_round_trip() {
        for hex in ["#7ACBF5", "#000000", "#FFFFFF", "#0B0E14", "#FFE9A8"] {
            let (r, g, b) = parse_hex(hex).unwrap();
            assert_eq!(format_hex(r, g, b), hex);
        }
        assert_eq!(parse_hex("#fff"), parse_hex("#FFFFFF"));
        assert_eq!(parse_hex("7acbf5"), parse_hex("#7ACBF5"));
        assert_eq!(parse_hex(" #7ACBF5 "), parse_hex("#7ACBF5"));
    }

    #[test]
    fn invalid_hex_is_refused() {
        for bad in ["", "#", "#12", "#12345", "#GGGGGG", "#1234567", "tea"] {
            assert_eq!(parse_hex(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn button_kinds_map_to_the_theme_classes() {
        assert_eq!(ButtonKind::Normal.css_class(), None);
        assert_eq!(ButtonKind::Suggested.css_class(), Some("suggested-action"));
        assert_eq!(
            ButtonKind::Destructive.css_class(),
            Some("destructive-action")
        );
    }
}
