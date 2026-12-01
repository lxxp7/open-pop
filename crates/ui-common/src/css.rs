//! Generic stylesheet: secondary surfaces, window background, text scale,
//! and assembly ([`build_css`]).
//!
//! The CSS is written once as templates; an application adds its own
//! templates (the organizer grid) through [`AppLayer`]. No rule requires
//! the GL renderer (Cairo rendering). No `text-transform` (GTK <= 4.14).

use crate::palette::{render, resolve_palette, Look, TextSize};
use gtk::gdk;

/// Loads `css` in a new provider registered on `display` at `priority`.
pub fn install_css(display: &gdk::Display, css: &str, priority: u32) -> gtk::CssProvider {
    let provider = gtk::CssProvider::new();
    provider.load_from_string(css);
    gtk::style_context_add_provider_for_display(display, &provider, priority);
    provider
}

/// Loads the stylesheet at `path` in a new provider registered on `display`
/// at `USER` priority.
pub fn install_user_css(display: &gdk::Display, path: &std::path::Path) -> gtk::CssProvider {
    let provider = gtk::CssProvider::new();
    provider.load_from_path(path);
    gtk::style_context_add_provider_for_display(
        display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_USER,
    );
    provider
}

pub const BASE_CSS: &str = ".section-title{font-weight:bold;opacity:0.8;}";

/// CSS class of "dialog" windows: through it the surfaces below
/// (backgrounds, buttons, fields, switches, cards) reach a window. Set
/// by [`crate::dialogs::dialog_window`] and [`crate::widgets::style_window`].
pub const DIALOG_CLASS: &str = "organizer-dialog";

/// (confirmation, input, command output, settings, hidden apps).
/// All our secondary windows carry the `organizer-dialog` class
/// (`dialogs::dialog_window`): no rule touches the title-bar buttons of the
/// main window. Same radii (12 px controls, 16 px
/// cards and menus), same tokens and same states as the grid.
/// The `/*bg*/` rules set a background: they are omitted for the system theme.
pub const SURFACES: &str = r#"
/* --- context menus and tooltips --- */
popover > contents {
    background-color: %pop%; /*bg*/
    color: %ink%;
    border: 1px solid %line2%;
    border-radius: 16px;
    padding: 4px;
    box-shadow: 0 10px 28px rgba(0,0,0,0.35);
}
popover > arrow {
    background-color: %pop%; /*bg*/
    border: 1px solid %line2%;
}
popover modelbutton, popover button.flat {
    min-height: 34px;
    padding: 0 12px;
    border: none;
    border-radius: 10px;
    background-image: none;
    background-color: transparent;
    box-shadow: none;
    color: %ink2%;
    transition: background-color 140ms ease, color 140ms ease;
}
popover modelbutton:hover, popover button.flat:hover { background-color: %s2%; color: %ink%; }
popover button.flat:focus-visible, popover modelbutton:focus-visible {
    outline: 2px solid %ac%;
    outline-offset: -2px;
}
popover button.flat.destructive-action { background-image: none; background-color: transparent; color: %dang%; border: none; }
popover button.flat.destructive-action:hover { background-color: %dangw%; color: %dang%; }
popover .dim-label {
    font-size: 0.85em;
    font-weight: 600;
    letter-spacing: 1px;
    color: %dim%;
    opacity: 1;
    padding: 6px 12px 2px 12px;
}
popover separator { background-color: %line%; min-height: 1px; margin: 4px 6px; }
popover listview, popover list { background-color: transparent; }
popover listview > row, popover list > row {
    min-height: 34px;
    padding: 0 10px;
    border-radius: 10px;
    color: %ink2%;
}
popover listview > row:hover, popover list > row:hover { background-color: %s2%; color: %ink%; }
popover listview > row:selected, popover list > row:selected { background-color: %acw%; color: %ink%; }
tooltip.background {
    background-color: %pop%; /*bg*/
    color: %ink%;
    border: 1px solid %line2%;
    border-radius: 10px;
    box-shadow: 0 6px 18px rgba(0,0,0,0.30);
}
tooltip.background label { color: %ink%; padding: 2px 4px; }

/* --- secondary windows --- */
window.organizer-dialog {
    background-color: %dlg%; /*bg*/
    color: %ink%; /*bg*/
}
window.organizer-dialog headerbar {
    min-height: 46px;
    box-shadow: none;
    background-image: none;
    background-color: %dlg%; /*bg*/
    border-bottom: 1px solid %line%; /*bg*/
}
window.organizer-dialog headerbar windowtitle .title { font-weight: 600; color: %ink%; }
window.organizer-dialog headerbar button {
    min-width: 28px;
    min-height: 28px;
    padding: 0;
    border-radius: 999px;
    background-color: transparent;
    border-color: transparent;
    color: %dim%;
}
window.organizer-dialog headerbar button:hover { background-color: %s3%; color: %ink%; }
window.organizer-dialog label { color: %ink2%; }
window.organizer-dialog button label { color: inherit; }
window.organizer-dialog label.dialog-title { font-size: 1.15em; font-weight: 700; color: %ink%; }
window.organizer-dialog label.dim-label { color: %dim%; opacity: 1; }
window.organizer-dialog label.section-title {
    font-size: 0.85em;
    font-weight: 600;
    letter-spacing: 1.4px;
    color: %dim%;
    opacity: 1;
    margin: 6px 4px 0 4px;
}
window.organizer-dialog separator { background-color: %line%; min-height: 1px; }

/* boutons */
window.organizer-dialog button {
    min-height: 34px;
    padding: 0 16px;
    border-radius: 12px;
    background-image: none;
    background-color: %s2%;
    border: 1px solid %line2%;
    color: %ink%;
    box-shadow: none;
    transition: background-color 140ms ease, border-color 140ms ease, color 140ms ease;
}
window.organizer-dialog button:hover { background-color: %s3%; border-color: %acb%; }
window.organizer-dialog button:active, window.organizer-dialog button:checked { background-color: %acs%; }
window.organizer-dialog button:focus-visible { outline: 2px solid %ac%; outline-offset: 1px; }
window.organizer-dialog button:disabled { opacity: 0.45; }
window.organizer-dialog button.suggested-action {
    background-image: %grad%;
    background-color: %ac%;
    color: %onac%;
    border-color: transparent;
    font-weight: 600;
}
window.organizer-dialog button.suggested-action:hover { border-color: %ink%; }
window.organizer-dialog button.destructive-action {
    background-image: none;
    background-color: %dangw%;
    color: %dang%;
    border-color: %dangb%;
    font-weight: 600;
}
window.organizer-dialog button.destructive-action:hover {
    background-color: %dangb%;
    border-color: %dang%;
    color: %ink%;
}

/* saisie */
window.organizer-dialog entry, window.organizer-dialog spinbutton {
    min-height: 36px;
    padding: 0 12px;
    border-radius: 12px;
    background-image: none;
    background-color: %s1%;
    color: %ink%;
    border: 1px solid %line2%;
    box-shadow: none;
    transition: border-color 140ms ease, box-shadow 140ms ease;
}
window.organizer-dialog entry:focus-within, window.organizer-dialog spinbutton:focus-within {
    border-color: %ac%;
    box-shadow: 0 0 0 3px %acw%;
}
window.organizer-dialog spinbutton text { background-color: transparent; color: %ink%; }
window.organizer-dialog spinbutton button {
    min-height: 28px;
    min-width: 28px;
    padding: 0;
    border: none;
    border-radius: 8px;
    background-color: transparent;
    color: %dim%;
}
window.organizer-dialog spinbutton button:hover { background-color: %s3%; color: %ink%; }
window.organizer-dialog dropdown > button { padding: 0 12px; }

/* switch and slider */
window.organizer-dialog switch {
    min-width: 46px;
    min-height: 26px;
    border-radius: 999px;
    background-image: none;
    background-color: %s3%;
    border: 1px solid %line2%;
    transition: background-color 140ms ease;
}
window.organizer-dialog switch:checked { background-color: %ac%; border-color: transparent; }
window.organizer-dialog switch:focus-visible { outline: 2px solid %ac%; outline-offset: 2px; }
window.organizer-dialog switch slider {
    min-width: 20px;
    min-height: 20px;
    margin: 2px;
    border-radius: 999px;
    background-image: none;
    background-color: %ink%;
    border: none;
    box-shadow: none;
}
window.organizer-dialog switch:checked slider { background-color: %onac%; }
window.organizer-dialog scale trough {
    min-height: 6px;
    border-radius: 999px;
    background-image: none;
    background-color: %s3%;
}
window.organizer-dialog scale highlight { border-radius: 999px; background-image: none; background-color: %ac%; }
window.organizer-dialog scale slider {
    min-width: 20px;
    min-height: 20px;
    border-radius: 999px;
    background-image: none;
    background-color: %ink%;
    border: 2px solid %ac%;
    box-shadow: none;
}
window.organizer-dialog scale slider:focus-visible { outline: 2px solid %ac%; outline-offset: 2px; }

/* settings cards and lists */
.setting-card {
    background-color: %s1%;
    border: 1px solid %line%;
    border-radius: 16px;
}
.setting-row { padding: 10px 14px; min-height: 38px; }
.setting-row + .setting-row { border-top: 1px solid %line%; }
window.organizer-dialog list.boxed-list {
    background-color: %s1%;
    border: 1px solid %line%;
    border-radius: 16px;
}
window.organizer-dialog list.boxed-list > row {
    padding: 4px 6px;
    background-color: transparent;
    border-bottom: 1px solid %line%;
}
window.organizer-dialog list.boxed-list > row:last-child { border-bottom: none; }
window.organizer-dialog list.boxed-list > row:hover { background-color: %s2%; }

/* command output */
window.organizer-dialog textview.output-view,
window.organizer-dialog textview.output-view text {
    background-color: transparent;
    color: %ink2%;
}
window.organizer-dialog scrolledwindow.output-scroll {
    border: 1px solid %line%;
    border-radius: 14px;
    background-color: %s1%;
}
window.organizer-dialog textview.output-view { padding: 6px 8px; }
window.organizer-dialog spinner { color: %ac%; }
window.organizer-dialog scrollbar { background-color: transparent; border: none; }
window.organizer-dialog scrollbar slider { background-color: %line2%; border-radius: 8px; }
window.organizer-dialog scrollbar slider:hover { background-color: %acb%; }
"#;

/// Extras for the generic surfaces, **outside** [`build_css`]: the organizer
/// composes its own stylesheets so its CSS stays byte-for-byte
/// identical. [`crate::Appearance::stylesheet`] (simple applications) adds
/// them after the surfaces; an application that assembles its own CSS
/// renders them with [`crate::render`] if it needs them.
///
/// * input: readable text selection (the default tint of the GTK theme blends
///   into the field background);
/// * `label.chip`: rounded status chip (`accent`: highlight,
///   `danger`: alert).
pub const EXTRAS: &str = r#"
/* input: readable selection */
window.organizer-dialog entry text selection, window.organizer-dialog spinbutton text selection {
    background-color: %acs%;
    color: %ink%;
}

/* status chips */
window.organizer-dialog label.chip {
    padding: 1px 10px;
    border-radius: 999px;
    background-color: %s3%;
    color: %ink2%;
    font-size: 0.85em;
    font-weight: 600;
}
window.organizer-dialog label.chip.accent { background-color: %acs%; color: %ink%; }
window.organizer-dialog label.chip.danger { background-color: %dangb%; color: %ink%; }

/* color button: a rounded chip, without the text-button padding */
window.organizer-dialog colorbutton button { padding: 4px; min-width: 56px; }
window.organizer-dialog colorbutton colorswatch { border-radius: 8px; min-height: 22px; }
"#;

/// Main window backgrounds. Scrollers and the title bar are
/// transparent, except the rail (its own tint). `organizer-window` is the
/// application class here, substituted by [`build_css`].
const WINDOW_BG: &str = r#"
window.organizer-window { background-color: %bg%; color: %ink%; }
.organizer-window headerbar { background-image: none; background-color: transparent; border-bottom: none; color: %ink%; }
.organizer-window headerbar windowtitle { color: %ink%; }
.organizer-window scrolledwindow, .organizer-window viewport { background-color: transparent; }
.section-title { color: %dim%; }
"#;

/// Application-specific layer, composed on top of the generic CSS.
pub struct AppLayer<'a> {
    /// CSS class of its main window (`""`: no window background set;
    /// [`DIALOG_CLASS`] windows already get their background from [`SURFACES`]).
    pub window_class: &'a str,
    /// Token templates, rendered with the theme palette, between the window
    /// background and the generic surfaces.
    pub templates: &'a [&'a str],
    /// Rules added to the text scale when it is not "normal".
    pub scaled: &'a dyn Fn(TextSize) -> String,
}

impl AppLayer<'_> {
    /// No layer: generic CSS only.
    pub const NONE: AppLayer<'static> = AppLayer {
        window_class: "",
        templates: &[],
        scaled: &|_| String::new(),
    };
}

/// Complete CSS for theme `name`: application window background (if
/// the palette imposes one), application templates, generic surfaces,
/// then the text scale. The system theme imposes no background. Load in
/// **a single** provider, only when the theme or a setting changes.
pub fn build_css(name: &str, look: &Look, app: &AppLayer) -> String {
    let p = resolve_palette(name, look);
    let mut css = String::new();
    if !p.bg.is_empty() && !app.window_class.is_empty() {
        // A single veil, on the window: everything inside is transparent
        // (the stacked veils used before made the grid almost opaque).
        let tpl = WINDOW_BG.replace("organizer-window", app.window_class);
        css.push_str(&render(&tpl, p, look));
    }
    for template in app.templates {
        css.push_str(&render(template, p, look));
    }
    css.push_str(&render(SURFACES, p, look));
    if look.text != TextSize::Normal {
        // `window` and `popover`: the scale follows the system font and COSMIC's,
        // the `em` units of all rules refer to it.
        css.push_str(&format!(
            "window, popover {{ font-size: {}%; }}\n{}",
            look.text.percent(),
            (app.scaled)(look.text)
        ));
    }
    css
}
