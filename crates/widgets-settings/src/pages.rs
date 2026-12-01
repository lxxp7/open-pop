//! Page contents: one control per row of [`crate::spec`], plus the few dedicated controls (gauges, network scale, city, font, screen, startup).
//!
//! Each callback holds only a `Weak<Ctx>` or a weak reference to a neighbouring widget: destroying the window frees everything.

use gtk::gdk;
use gtk::glib;
use gtk::pango::prelude::*;
use gtk::prelude::*;
use pop_tools_ui::widgets::{
    card, color_button, dropdown, group, margins, parse_hex, scrolled_page, section, slider, spin,
    titled_row, ButtonKind,
};
use serde_json::{json, Value};
use std::cell::Cell;
use std::rc::Rc;

use crate::geocode::{self, Lookup};
use crate::spec::{self, Field, Kind, Section};
use crate::system::Startup;
use crate::ui::{background, set_chip, with_daemon, Ctx, APPEARANCE, GENERAL};
use pop_tools_ui::i18n::tf;
use pop_tools_ui::widgets::ChipKind;

type Base = Vec<String>;

fn refs(path: &[String]) -> Vec<&str> {
    path.iter().map(String::as_str).collect()
}

fn key_path(base: &[String], key: &str) -> Vec<String> {
    let mut p = base.to_vec();
    p.push(key.to_string());
    p
}

fn setter(ctx: &Rc<Ctx>, path: Vec<String>) -> impl Fn(Value) + 'static {
    let weak = Rc::downgrade(ctx);
    move |value| {
        if let Some(ctx) = weak.upgrade() {
            ctx.set(&refs(&path), value);
        }
    }
}

/// Value of the key for this widget: its own, else the global appearance one (the daemon's resolution order).
fn effective(ctx: &Ctx, base: &[String], key: &str) -> Option<Value> {
    let store = ctx.store();
    let own = key_path(base, key);
    if let Some(v) = store.get(&refs(&own)).filter(|v| !v.is_null()) {
        return Some(v.clone());
    }
    if base.first().map(String::as_str) == Some("widgets") {
        return store
            .get(&["appearance", key])
            .filter(|v| !v.is_null())
            .cloned();
    }
    None
}

fn own(ctx: &Ctx, base: &[String], key: &str) -> Option<Value> {
    let path = key_path(base, key);
    ctx.store()
        .get(&refs(&path))
        .filter(|v| !v.is_null())
        .cloned()
}

fn number(v: &Option<Value>, fallback: f64) -> f64 {
    crate::config::as_f64(v.as_ref()).unwrap_or(fallback)
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn control(ctx: &Rc<Ctx>, base: &Base, field: &Field) -> gtk::Widget {
    let path = key_path(base, field.key);
    let value = effective(ctx, base, field.key);
    match field.kind {
        Kind::Switch => {
            let sw = gtk::Switch::new();
            sw.set_halign(gtk::Align::End);
            sw.set_active(matches!(&value, Some(Value::Bool(true))));
            let set = setter(ctx, path);
            sw.connect_active_notify(move |s| set(Value::Bool(s.is_active())));
            sw.upcast()
        }
        Kind::Spin { lo, hi, step } => {
            let set = setter(ctx, path);
            spin(lo, hi, step, 0, number(&value, lo), move |v| {
                set(json!(v.round() as i64))
            })
            .upcast()
        }
        Kind::Scale { lo, hi, step } => {
            let set = setter(ctx, path);
            slider(
                lo,
                hi,
                step,
                spec::digits_for(step),
                number(&value, lo),
                move |v| set(json!(round2(v))),
            )
            .upcast()
        }
        Kind::Choice(choices) => {
            let labels: Vec<(&str, String)> = choices
                .iter()
                .map(|c| (c.id, c.label.to_string()))
                .collect();
            let options: Vec<(&str, &str)> = labels.iter().map(|(k, l)| (*k, l.as_str())).collect();
            let set = setter(ctx, path);
            let active = value
                .as_ref()
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            dropdown(&options, &active, move |key| set(json!(key))).upcast()
        }
        Kind::Color { inherit } => color_control(ctx, base, field.key, inherit),
        Kind::Font { inherit } => font_control(ctx, path, inherit),
        Kind::Text => {
            let entry = gtk::Entry::new();
            entry.set_text(value.as_ref().and_then(|v| v.as_str()).unwrap_or(""));
            entry.set_width_chars(18);
            let set = setter(ctx, path);
            entry.connect_changed(move |e| set(json!(e.text().as_str())));
            entry.upcast()
        }
        Kind::GaugeSet => gauge_set(ctx, path, value),
        Kind::NetScale => net_scale(ctx, path, value),
        Kind::City => city(ctx, base),
    }
}

/// Tint shown when a color is inherited: what the daemon will use by default (the accent for widgets that have one, else the ink).
fn inherited_color(ctx: &Ctx, base: &[String], key: &str) -> String {
    let defaults = crate::config::defaults();
    let widget = base.get(1).map(String::as_str).unwrap_or("");
    let has_default = defaults["widgets"][widget]
        .get(key)
        .is_some_and(|v| !v.is_null());
    let global = match (key, has_default) {
        ("color1", true) => "accent1",
        ("color2", true) => "accent2",
        ("color1", false) => "ink1",
        ("color2", false) => "ink2",
        _ => key,
    };
    ctx.store()
        .str(&["appearance", global])
        .unwrap_or("#FFFFFF")
        .to_string()
}

fn color_control(ctx: &Rc<Ctx>, base: &Base, key: &str, inherit: bool) -> gtk::Widget {
    let path = key_path(base, key);
    let current = own(ctx, base, key);
    let fallback = inherited_color(ctx, base, key);
    let shown = current
        .as_ref()
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| fallback.clone());

    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let note = gtk::Label::new(Some("inherited"));
    note.add_css_class("dim-label");
    note.add_css_class("caption");
    note.set_visible(inherit && current.is_none());
    let reset = gtk::Button::with_label("Inherit");
    reset.set_tooltip_text(Some("Use the global color"));
    reset.set_sensitive(current.is_some());
    reset.set_visible(inherit);

    let set = setter(ctx, path.clone());
    let note_weak = note.downgrade();
    let reset_weak = reset.downgrade();
    let silent = Rc::new(Cell::new(false));
    let silent_in = silent.clone();
    let button = color_button(&shown, move |hex| {
        if silent_in.get() {
            return;
        }
        set(json!(hex));
        if let Some(n) = note_weak.upgrade() {
            n.set_visible(false);
        }
        if let Some(r) = reset_weak.upgrade() {
            r.set_sensitive(true);
        }
    });
    row.append(&button);
    row.append(&note);
    row.append(&reset);

    let set = setter(ctx, path);
    let button_weak = button.downgrade();
    let note_weak = note.downgrade();
    reset.connect_clicked(move |r| {
        set(Value::Null);
        if let Some(b) = button_weak.upgrade() {
            if let Some((red, green, blue)) = parse_hex(&fallback) {
                silent.set(true);
                b.set_rgba(&gdk::RGBA::new(red, green, blue, 1.0));
                silent.set(false);
            }
        }
        if let Some(n) = note_weak.upgrade() {
            n.set_visible(true);
        }
        r.set_sensitive(false);
    });
    row.upcast()
}

fn families(widget: &impl IsA<gtk::Widget>) -> Vec<String> {
    let mut names: Vec<String> = widget
        .pango_context()
        .list_families()
        .iter()
        .map(|f| f.name().to_string())
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    names
}

/// Font picker: a button that opens a searchable list. The list (and reading the system fonts) only exists from the first opening.
fn font_control(ctx: &Rc<Ctx>, path: Vec<String>, inherit: bool) -> gtk::Widget {
    let current = {
        let store = ctx.store();
        store
            .get(&refs(&path))
            .and_then(|v| v.as_str())
            .map(str::to_string)
    };
    let shown = current.clone().unwrap_or_else(|| {
        if inherit {
            inherit_label_text()
        } else {
            String::new()
        }
    });

    let menu = gtk::MenuButton::new();
    menu.set_label(&shown);
    menu.set_always_show_arrow(true);
    let set = Rc::new(setter(ctx, path));
    let selected = Rc::new(std::cell::RefCell::new(current));
    menu.set_create_popup_func(move |menu| {
        if menu.popover().is_some() {
            return;
        }
        let pop = gtk::Popover::new();
        let col = gtk::Box::new(gtk::Orientation::Vertical, 6);
        margins(&col, 6);
        let search = gtk::SearchEntry::new();
        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::None);
        let mut names = families(menu);
        if let Some(cur) = selected.borrow().as_ref() {
            if !names.contains(cur) {
                names.insert(0, cur.clone());
            }
        }
        let mut entries: Vec<Option<String>> = Vec::new();
        if inherit {
            entries.push(None);
        }
        entries.extend(names.into_iter().map(Some));
        for entry in &entries {
            let text = entry.clone().unwrap_or_else(inherit_label_text);
            let label = gtk::Label::new(Some(&text));
            label.set_xalign(0.0);
            list.append(&label);
        }
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_min_content_height(280);
        scroller.set_min_content_width(260);
        scroller.set_child(Some(&list));
        col.append(&search);
        col.append(&scroller);
        pop.set_child(Some(&col));

        let query = Rc::new(std::cell::RefCell::new(String::new()));
        let q = query.clone();
        let entries_for_filter = entries.clone();
        list.set_filter_func(move |row| {
            let q = q.borrow();
            if q.is_empty() {
                return true;
            }
            match entries_for_filter.get(row.index() as usize) {
                Some(Some(name)) => name.to_lowercase().contains(q.as_str()),
                _ => true,
            }
        });
        let list_weak = list.downgrade();
        search.connect_search_changed(move |s| {
            *query.borrow_mut() = s.text().to_lowercase();
            if let Some(list) = list_weak.upgrade() {
                list.invalidate_filter();
            }
        });

        let set = set.clone();
        let selected = selected.clone();
        let menu_weak = menu.downgrade();
        let pop_weak = pop.downgrade();
        list.connect_row_activated(move |_, row| {
            let Some(entry) = entries.get(row.index() as usize) else {
                return;
            };
            match entry {
                Some(name) => set(json!(name)),
                None => set(Value::Null),
            }
            *selected.borrow_mut() = entry.clone();
            if let Some(menu) = menu_weak.upgrade() {
                menu.set_label(&entry.clone().unwrap_or_else(inherit_label_text));
            }
            if let Some(pop) = pop_weak.upgrade() {
                pop.popdown();
            }
        });
        menu.set_popover(Some(&pop));
        // Keyboard search fallback: the field takes focus on opening.
        let search_weak = search.downgrade();
        pop.connect_map(move |_| {
            if let Some(s) = search_weak.upgrade() {
                s.grab_focus();
            }
        });
    });
    if let Some(child) = menu.first_child() {
        child.set_halign(gtk::Align::Fill);
    }
    menu.upcast()
}

fn inherit_label_text() -> String {
    "— Inherit the global setting —".to_string()
}

fn gauge_set(ctx: &Rc<Ctx>, path: Vec<String>, value: Option<Value>) -> gtk::Widget {
    let shown: Vec<String> = value
        .as_ref()
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let buttons: Rc<Vec<(String, gtk::ToggleButton)>> = Rc::new(
        spec::GAUGES
            .iter()
            .map(|c| {
                let b = gtk::ToggleButton::with_label(c.label);
                b.set_active(shown.iter().any(|s| s == c.id));
                row.append(&b);
                (c.id.to_string(), b)
            })
            .collect(),
    );
    let set = Rc::new(setter(ctx, path));
    for (_, b) in buttons.iter() {
        let weak: Vec<(String, glib::WeakRef<gtk::ToggleButton>)> = buttons
            .iter()
            .map(|(k, b)| (k.clone(), b.downgrade()))
            .collect();
        let set = set.clone();
        b.connect_toggled(move |_| {
            let on: Vec<Value> = weak
                .iter()
                .filter(|(_, b)| b.upgrade().is_some_and(|b| b.is_active()))
                .map(|(k, _)| json!(k))
                .collect();
            set(Value::Array(on));
        });
    }
    row.upcast()
}

fn net_scale(ctx: &Rc<Ctx>, path: Vec<String>, value: Option<Value>) -> gtk::Widget {
    let auto = value.as_ref().and_then(|v| v.as_str()) == Some("auto");
    let initial = if auto { 12.0 } else { number(&value, 12.0) };
    let set = Rc::new(setter(ctx, path));
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let toggle = gtk::ToggleButton::with_label("Auto");
    toggle.set_active(auto);
    let s = set.clone();
    let spinner = spin(1.0, 1000.0, 1.0, 0, initial, move |v| {
        s(json!(v.round() as i64))
    });
    spinner.set_sensitive(!auto);
    let spin_weak = spinner.downgrade();
    toggle.connect_toggled(move |t| {
        let Some(sp) = spin_weak.upgrade() else {
            return;
        };
        sp.set_sensitive(!t.is_active());
        if t.is_active() {
            set(json!("auto"));
        } else {
            set(json!(sp.value().round() as i64));
        }
    });
    row.append(&spinner);
    row.append(&toggle);
    row.upcast()
}

fn city(ctx: &Rc<Ctx>, base: &Base) -> gtk::Widget {
    let (name, lat, lon) = {
        let store = ctx.store();
        let get = |k: &str| {
            let p = key_path(base, k);
            store.get(&refs(&p)).cloned()
        };
        (
            get("city")
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_default(),
            number(&get("lat"), 0.0),
            number(&get("lon"), 0.0),
        )
    };
    let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let entry = gtk::Entry::new();
    entry.set_text(&name);
    entry.set_placeholder_text(Some("City name, then Enter"));
    entry.set_hexpand(true);
    entry.set_width_chars(16);
    let button = gtk::Button::with_label("Search");
    line.append(&entry);
    line.append(&button);
    let status = gtk::Label::new(Some(&format!("({lat}, {lon})")));
    status.set_xalign(0.0);
    status.set_wrap(true);
    status.add_css_class("dim-label");
    status.add_css_class("caption");
    col.append(&line);
    col.append(&status);

    let weak_ctx = Rc::downgrade(ctx);
    let base = base.clone();
    let entry_weak = entry.downgrade();
    let button_weak = button.downgrade();
    let status_weak = status.downgrade();
    let lookup = Rc::new(move || {
        let (Some(entry), Some(button), Some(status)) = (
            entry_weak.upgrade(),
            button_weak.upgrade(),
            status_weak.upgrade(),
        ) else {
            return;
        };
        let query = entry.text().trim().to_string();
        if query.is_empty() || !button.is_sensitive() {
            return;
        }
        status.set_text("Searching…");
        button.set_sensitive(false);
        entry.set_sensitive(false);
        let weak_ctx = weak_ctx.clone();
        let base = base.clone();
        let (entry_weak, button_weak, status_weak) =
            (entry.downgrade(), button.downgrade(), status.downgrade());
        background(
            move || geocode::search(&query),
            move |result| {
                if let Some(b) = button_weak.upgrade() {
                    b.set_sensitive(true);
                }
                if let Some(e) = entry_weak.upgrade() {
                    e.set_sensitive(true);
                }
                let Some(status) = status_weak.upgrade() else {
                    return;
                };
                match result {
                    Lookup::Found(place) => {
                        if let Some(ctx) = weak_ctx.upgrade() {
                            let write = |key: &str, v: Value| {
                                let p = key_path(&base, key);
                                ctx.set(&refs(&p), v);
                            };
                            write("city", json!(place.name));
                            write("lat", json!(place.lat));
                            write("lon", json!(place.lon));
                        }
                        if let Some(e) = entry_weak.upgrade() {
                            e.set_text(&place.name);
                        }
                        status.set_text(&tf(
                            "{name} — {country} ({lat}, {lon})",
                            &[
                                ("name", &place.name),
                                ("country", &place.country),
                                ("lat", &place.lat.to_string()),
                                ("lon", &place.lon.to_string()),
                            ],
                        ));
                    }
                    Lookup::NotFound => status.set_text("City not found"),
                    Lookup::Failed(_) => {
                        status.set_text("Search failed (network)");
                    }
                }
            },
        );
    });
    let l = lookup.clone();
    entry.connect_activate(move |_| l());
    button.connect_clicked(move |_| lookup());
    col.upcast()
}

fn fill(ctx: &Rc<Ctx>, card: &gtk::Box, base: &Base, section: &Section) {
    for field in section.fields {
        let widget = control(ctx, base, field);
        let hint = field.hint.map(String::from);
        titled_row(card, field.label, hint.as_deref(), &widget);
    }
}

fn add_section(ctx: &Rc<Ctx>, page: &gtk::Box, base: &Base, sec: &Section) {
    if sec.open {
        let card = section(page, sec.title);
        fill(ctx, &card, base, sec);
        return;
    }
    let expander = gtk::Expander::new(None);
    let title = gtk::Label::new(Some(&sec.title.to_string().to_uppercase()));
    title.add_css_class("section-title");
    expander.set_label_widget(Some(&title));
    let weak = Rc::downgrade(ctx);
    let base = base.clone();
    let sec = *sec;
    let built = Cell::new(false);
    expander.connect_expanded_notify(move |e| {
        if !e.is_expanded() || built.replace(true) {
            return;
        }
        let Some(ctx) = weak.upgrade() else { return };
        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        body.add_css_class("setting-card");
        body.set_margin_top(6);
        fill(&ctx, &body, &base, &sec);
        e.set_child(Some(&body));
    });
    page.append(&expander);
}

/// Adds the sections of a page: the first immediately, the others one per idle pass after the first render. The first display only pays for the top of the page; the rest exists before the hand moves.
fn add_sections(ctx: &Rc<Ctx>, page: &gtk::Box, base: &Base, sections: Vec<Section>) {
    let mut rest = sections.into_iter();
    if let Some(first) = rest.next() {
        add_section(ctx, page, base, &first);
    }
    let rest: Vec<Section> = rest.collect();
    if !rest.is_empty() {
        defer(Rc::downgrade(ctx), page.downgrade(), base.clone(), rest, 0);
    }
}

fn defer(
    ctx: std::rc::Weak<Ctx>,
    page: glib::WeakRef<gtk::Box>,
    base: Base,
    sections: Vec<Section>,
    at: usize,
) {
    glib::idle_add_local_once(move || {
        let (Some(strong), Some(box_)) = (ctx.upgrade(), page.upgrade()) else {
            return;
        };
        let Some(section) = sections.get(at) else {
            return;
        };
        add_section(&strong, &box_, &base, section);
        if at + 1 < sections.len() {
            defer(ctx, page, base, sections, at + 1);
        }
    });
}

fn page_box() -> gtk::Box {
    let col = gtk::Box::new(gtk::Orientation::Vertical, 8);
    margins(&col, 20);
    col
}

fn title_label(text: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.set_xalign(0.0);
    l.set_hexpand(true);
    l.add_css_class("title-2");
    l
}

fn note_label(text: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.set_xalign(0.0);
    l.set_wrap(true);
    l.add_css_class("dim-label");
    l
}

pub fn build(ctx: &Rc<Ctx>, name: &str) -> gtk::Widget {
    let page = match name {
        APPEARANCE => appearance(ctx),
        GENERAL => general(ctx),
        widget => widget_page(ctx, widget),
    };
    let scroller = scrolled_page(&page);
    scroller.set_vexpand(true);
    scroller.upcast()
}

fn widget_page(ctx: &Rc<Ctx>, widget: &str) -> gtk::Box {
    let page = page_box();
    let base: Base = vec!["widgets".into(), widget.into()];
    let title = spec::WIDGETS
        .iter()
        .find(|(n, _)| *n == widget)
        .map(|(_, t)| *t)
        .unwrap_or("");

    let head = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    head.append(&title_label(title));
    let enabled = gtk::Switch::new();
    enabled.set_valign(gtk::Align::Center);
    enabled.set_active(ctx.store().bool(&["widgets", widget, "enabled"]));
    let set = setter(ctx, key_path(&base, "enabled"));
    enabled.connect_active_notify(move |s| set(Value::Bool(s.is_active())));
    head.append(&enabled);
    page.append(&head);
    page.append(&note_label(&String::from(spec::intro(widget))));

    add_sections(ctx, &page, &base, spec::widget_sections(widget));
    page
}

fn appearance(ctx: &Rc<Ctx>) -> gtk::Box {
    let page = page_box();
    let base: Base = vec!["appearance".into()];
    page.append(&title_label("Appearance"));
    page.append(&note_label("These settings apply to every widget. Each widget can override them in its own “Typography and colors” section."));

    let presets = section(&page, "Preset");
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let current = ctx
        .store()
        .str(&["appearance", "preset"])
        .unwrap_or("")
        .to_string();
    let mut first: Option<gtk::ToggleButton> = None;
    for spec::Preset {
        key,
        label,
        accents: colors,
    } in spec::PRESETS
    {
        let b = gtk::ToggleButton::with_label(label);
        match &first {
            Some(f) => b.set_group(Some(f)),
            None => first = Some(b.clone()),
        }
        b.set_active(*key == current);
        let weak = Rc::downgrade(ctx);
        let (key, colors) = (*key, *colors);
        b.connect_toggled(move |b| {
            if !b.is_active() {
                return;
            }
            let Some(ctx) = weak.upgrade() else { return };
            if ctx.store().str(&["appearance", "preset"]) == Some(key) {
                return;
            }
            ctx.set(&["appearance", "preset"], json!(key));
            if let Some((a1, a2)) = colors {
                ctx.set(&["appearance", "accent1"], json!(a1));
                ctx.set(&["appearance", "accent2"], json!(a2));
                ctx.rebuild(APPEARANCE);
            }
        });
        row.append(&b);
    }
    titled_row(&presets, "Color theme", None, &row);

    add_sections(ctx, &page, &base, spec::appearance_sections());
    page
}

pub fn monitor_label(index: usize, model: &str, width: i32, height: i32) -> String {
    let size = format!("{width}×{height}");
    let detail = if model.is_empty() {
        size
    } else {
        format!("{model}, {size}")
    };
    tf(
        "Screen {n} — {detail}",
        &[("n", &(index + 1).to_string()), ("detail", &detail)],
    )
}

/// Stable identity of a screen, **the same as the daemon's** (`output_key`: model + logical size + position): the daemon finds the chosen screen again from one session to the next even if the detection order changes.
pub fn monitor_key(model: &str, width: i32, height: i32, x: i32, y: i32) -> String {
    let model = if model.is_empty() { "?" } else { model };
    format!("{model}|{width}x{height}+{x}+{y}")
}

fn monitors() -> Vec<(String, String)> {
    let Some(display) = gdk::Display::default() else {
        return Vec::new();
    };
    let list = display.monitors();
    (0..list.n_items())
        .filter_map(|i| list.item(i).and_downcast::<gdk::Monitor>().map(|m| (i, m)))
        .map(|(i, m)| {
            let g = m.geometry();
            let model = m.model().map(|s| s.to_string()).unwrap_or_default();
            (
                monitor_label(i as usize, &model, g.width(), g.height()),
                monitor_key(&model, g.width(), g.height(), g.x(), g.y()),
            )
        })
        .collect()
}

fn general(ctx: &Rc<Ctx>) -> gtk::Box {
    let page = page_box();
    page.append(&title_label("General"));

    let display = section(&page, "Display");
    let mut screens = monitors();
    if screens.is_empty() {
        screens.push((tf("Screen {n}", &[("n", "1")]), String::new()));
    }
    let ids: Vec<String> = (0..screens.len()).map(|i| i.to_string()).collect();
    let options: Vec<(&str, &str)> = ids
        .iter()
        .zip(&screens)
        .map(|(id, (label, _))| (id.as_str(), label.as_str()))
        .collect();
    let active = ctx
        .store()
        .f64(&["global", "monitor"])
        .map(|v| (v as i64).to_string())
        .unwrap_or_else(|| "0".into());
    let keys: Vec<String> = screens.iter().map(|(_, k)| k.clone()).collect();
    let weak = Rc::downgrade(ctx);
    let monitor = dropdown(&options, &active, move |id| {
        let Some(ctx) = weak.upgrade() else { return };
        let Ok(index) = id.parse::<usize>() else {
            return;
        };
        // The index AND a stable key: the index alone shifts when the screen detection order changes at startup.
        ctx.set(&["global", "monitor"], json!(index));
        if let Some(key) = keys.get(index).filter(|k| !k.is_empty()) {
            ctx.set(&["global", "monitor_key"], json!(key));
        }
    });
    titled_row(&display, "Screen", None, &monitor);
    let layer_labels: Vec<(&str, String)> = spec::LAYERS
        .iter()
        .map(|c| (c.id, c.label.to_string()))
        .collect();
    let layer_options: Vec<(&str, &str)> =
        layer_labels.iter().map(|(k, l)| (*k, l.as_str())).collect();
    let layer_now = ctx
        .store()
        .str(&["global", "layer"])
        .unwrap_or("bottom")
        .to_string();
    let set = setter(ctx, vec!["global".into(), "layer".into()]);
    let layer = dropdown(&layer_options, &layer_now, move |k| set(json!(k)));
    titled_row(&display, "Layer", None, &layer);

    let start = section(&page, "Startup");
    let startup = with_daemon(|d| d.startup());
    let hint = match startup {
        Startup::Unit(_) => "Managed by systemd.".to_string(),
        Startup::Desktop => "Managed by an entry in ~/.config/autostart.".to_string(),
    };
    let autostart = gtk::Switch::new();
    autostart.set_sensitive(false);
    titled_row(&start, "Launch at login", Some(&hint), &autostart);
    let silent = Rc::new(Cell::new(true));
    let weak_sw = autostart.downgrade();
    let weak_ctx = Rc::downgrade(ctx);
    let silent_in = silent.clone();
    autostart.connect_active_notify(move |s| {
        if silent_in.get() {
            return;
        }
        let on = s.is_active();
        s.set_sensitive(false);
        let (weak_sw, weak_ctx, silent) = (weak_sw.clone(), weak_ctx.clone(), silent_in.clone());
        background(
            move || with_daemon(|d| d.set_autostart(on)),
            move |result| {
                let Some(sw) = weak_sw.upgrade() else { return };
                sw.set_sensitive(true);
                if let Err(e) = result {
                    silent.set(true);
                    sw.set_active(!on);
                    silent.set(false);
                    if let Some(win) = weak_ctx.upgrade().and_then(|c| c.window()) {
                        pop_tools_ui::dialogs::error(
                            &win,
                            &tf(
                                "The launch at login could not be changed: {error}",
                                &[("error", &e)],
                            ),
                        );
                    }
                }
            },
        );
    });
    let weak_sw = autostart.downgrade();
    background(
        || with_daemon(|d| d.autostart_enabled()),
        move |enabled| {
            if let Some(sw) = weak_sw.upgrade() {
                sw.set_active(enabled);
                sw.set_sensitive(true);
                silent.set(false);
            }
        },
    );

    let daemon = section(&page, "Daemon");
    let state = pop_tools_ui::widgets::chip("Checking…", ChipKind::Neutral);
    titled_row(
        &daemon,
        "Status",
        Some("Settings are reloaded live: there is nothing to restart to apply them."),
        &state,
    );
    let restart = gtk::Button::with_label("Restart the widgets");
    let weak = Rc::downgrade(ctx);
    restart.connect_clicked(move |_| {
        if let Some(ctx) = weak.upgrade() {
            ctx.restart_daemon();
        }
    });
    titled_row(&daemon, "Restart", None, &restart);
    let weak_chip = state.downgrade();
    background(
        || with_daemon(|d| d.running()),
        move |running| {
            if let Some(chip) = weak_chip.upgrade() {
                if running {
                    set_chip(&chip, "running", ChipKind::Accent);
                } else {
                    set_chip(&chip, "stopped", ChipKind::Danger);
                }
            }
        },
    );

    group(&page, "Uninstall");
    let removal = card(&page);
    let info = gtk::Label::new(Some("Nothing was installed system-wide: no APT package, no file outside your home folder, and no COSMIC setting changed. Uninstalling removes the service, the launchers and the application; your settings are kept."));
    info.set_wrap(true);
    info.set_xalign(0.0);
    let button =
        pop_tools_ui::widgets::footer_button("Uninstall everything…", ButtonKind::Destructive);
    button.set_halign(gtk::Align::Start);
    let col = gtk::Box::new(gtk::Orientation::Vertical, 10);
    col.add_css_class("setting-row");
    col.append(&info);
    col.append(&button);
    removal.append(&col);
    let weak = Rc::downgrade(ctx);
    button.connect_clicked(move |_| {
        if let Some(ctx) = weak.upgrade() {
            ctx.uninstall();
        }
    });
    page
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitor_key_is_the_daemons() {
        assert_eq!(
            monitor_key("LG ULTRAGEAR", 2560, 1440, 2560, 0),
            "LG ULTRAGEAR|2560x1440+2560+0"
        );
        assert_eq!(monitor_key("", 1920, 1080, 0, 0), "?|1920x1080+0+0");
    }

    #[test]
    fn monitor_label_names_the_screen() {
        let label = monitor_label(0, "LG", 2560, 1440);
        assert!(label.contains('1') && label.contains("2560×1440"));
        assert!(!monitor_label(1, "", 1920, 1080).contains("()"));
    }

    #[test]
    fn rounding_matches_the_v1() {
        assert_eq!(round2(0.7000000000000001), 0.7);
        assert_eq!(round2(1.0), 1.0);
        assert_eq!(round2(0.125), 0.13);
    }

    #[test]
    fn hex_helpers_agree_with_the_daemon_format() {
        use pop_tools_ui::widgets::format_hex;
        let (r, g, b) = parse_hex("#7ACBF5").unwrap();
        assert_eq!(format_hex(r, g, b), "#7ACBF5");
    }
}
