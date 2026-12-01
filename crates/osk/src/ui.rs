//! Keyboard logic, independent of Wayland: current page, sticky modifiers, pressed keys (multi-touch), repeat, xkb layout choice. Presses produce [`Emit`]s that the Wayland layer executes (text committed via the input method, or virtual keys).

use crate::keymap::{Keyboard, LayoutId, Typed, XkbNames};
use crate::layout::{self, Action, Key, ModKey, Page, Row};
use crate::mods::{ModSet, Mods, Stick};
use crate::render::{self, KeyRect, KeyView};

pub type PointId = i32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Emit {
    Text(String),
    Key { code: u32, mods: ModSet },
    Close,
    KeymapChanged,
}

struct Held {
    id: PointId,
    idx: usize,
    last: Vec<Emit>,
    repeats: bool,
}

pub struct Ui {
    pub page: Page,
    pub mods: Mods,
    pub im_active: bool,
    kb: Keyboard,
    /// Compositor layout: only this one gives the right reading of virtual key codes (the keymap sent to the virtual keyboard is not applied to clients, which read the compositor's keymap).
    sys: Keyboard,
    names: XkbNames,
    layouts: Vec<LayoutId>,
    cur: usize,
    rows: Vec<Row>,
    rects: Vec<KeyRect>,
    size: (f32, f32),
    held: Vec<Held>,
}

impl Ui {
    /// `system`: active compositor layout; `layouts`: offered layouts (at least one), the first whose keymap compiles is taken.
    pub fn new(
        names: XkbNames,
        system: &LayoutId,
        layouts: Vec<LayoutId>,
        page: Page,
    ) -> Option<Ui> {
        let (cur, kb) = layouts
            .iter()
            .enumerate()
            .find_map(|(i, id)| Keyboard::new(&names, id).map(|k| (i, k)))?;
        let sys = Keyboard::new(&names, system)?;
        Some(Ui {
            sys,
            page,
            mods: Mods::default(),
            im_active: false,
            kb,
            names,
            layouts,
            cur,
            rows: layout::rows(page),
            rects: Vec::new(),
            size: (0.0, 0.0),
            held: Vec::new(),
        })
    }

    #[cfg(test)]
    pub fn layout_label(&self) -> String {
        self.layouts[self.cur].label()
    }

    pub fn keymap_text(&self) -> &str {
        self.sys.keymap_text()
    }

    pub fn mask(&self, mods: ModSet) -> u32 {
        self.sys.mask(mods)
    }

    fn same_layout(&self) -> bool {
        self.kb.id == self.sys.id
    }

    /// Virtual keys that produce `text` in the compositor layout (characters absent from it: ignored).
    fn inject_text(&self, text: &str, extra: ModSet) -> Vec<Emit> {
        text.chars()
            .filter_map(|c| self.sys.find_char(c))
            .map(|(code, m)| Emit::Key {
                code,
                mods: m.merge(extra),
            })
            .collect()
    }

    pub fn set_size(&mut self, w: f32, h: f32) {
        self.size = (w, h);
        self.relayout();
    }

    fn relayout(&mut self) {
        self.rows = layout::rows(self.page);
        self.rects = render::compute(&self.rows, self.size.0, self.size.1);
    }

    pub fn set_page(&mut self, page: Page) {
        if self.page != page {
            self.page = page;
            self.held.clear();
            self.relayout();
        }
    }

    fn key(&self, idx: usize) -> Option<Key> {
        self.rows.iter().flatten().nth(idx).copied()
    }

    fn next_layout(&mut self) -> bool {
        for step in 1..=self.layouts.len() {
            let i = (self.cur + step) % self.layouts.len();
            if i == self.cur {
                break;
            }
            if let Some(kb) = Keyboard::new(&self.names, &self.layouts[i]) {
                self.kb = kb;
                self.cur = i;
                return true;
            }
        }
        false
    }

    /// Resets the keyboard (hiding): no modifier or pressed key left, composition abandoned.
    pub fn reset(&mut self) {
        self.mods.reset();
        self.held.clear();
        self.kb.reset_compose();
    }

    pub fn auto_shift(&mut self) {
        self.mods.set_once(ModKey::Shift);
    }

    pub fn views(&mut self) -> Vec<KeyView> {
        let mods = self.mods.effective();
        let keys: Vec<Key> = self.rows.iter().flatten().copied().collect();
        let mut out = Vec::with_capacity(keys.len());
        for (i, key) in keys.iter().enumerate() {
            let Some(rect) = self.rects.get(i).copied() else {
                break;
            };
            let mut v = KeyView {
                rect,
                label: String::new(),
                hint: None,
                look: key.look,
                pressed: self.held.iter().any(|h| h.idx == i),
                active: false,
                locked: false,
            };
            match key.action {
                Action::Phys(code) => {
                    v.label = self.kb.label(code, mods).unwrap_or_default();
                    let plain = !mods.has(ModKey::AltGr)
                        && !mods.has(ModKey::Shift)
                        && !mods.has(ModKey::Caps);
                    if plain {
                        let shifted = self
                            .kb
                            .label(code, ModSet::NONE.with(ModKey::Shift))
                            .filter(|h| {
                                h.chars().count() == 1 && !h.chars().all(char::is_alphabetic)
                            });
                        v.hint = shifted.or_else(|| {
                            self.kb
                                .label(code, ModSet::NONE.with(ModKey::AltGr))
                                .filter(|h| h != &v.label && h.chars().count() == 1)
                        });
                    }
                }
                Action::Fixed { label, .. } => v.label = label.to_string(),
                Action::Text(t) => v.label = t.to_string(),
                Action::Mod(m) => {
                    v.label = layout::mod_label(m).to_string();
                    v.locked = self.mods.stick(m) == Stick::Locked;
                    v.active = self.mods.is_active(m) && !v.locked;
                }
                Action::Page(p) => v.label = layout::page_label(p).to_string(),
                Action::NextLayout => {
                    v.label = if self.layouts.len() > 1 {
                        self.layouts[self.cur].layout.to_uppercase()
                    } else {
                        "🌐".to_string()
                    }
                }
                Action::Close => v.label = "⌄".to_string(),
            }
            out.push(v);
        }
        out
    }

    fn repeats(key: &Key) -> bool {
        match key.action {
            Action::Phys(_) => true,
            Action::Fixed { repeat, .. } => repeat,
            _ => false,
        }
    }

    pub fn press(&mut self, id: PointId, x: f32, y: f32, now_ms: u64) -> Vec<Emit> {
        self.held.retain(|h| h.id != id);
        let slop = render::pad_and_gap(self.size.1).1;
        let Some(idx) = render::hit(&self.rects, x, y, slop) else {
            return Vec::new();
        };
        let Some(key) = self.key(idx) else {
            return Vec::new();
        };
        let _ = now_ms;
        let mut emits = Vec::new();
        let mut held = Held {
            id,
            idx,
            last: Vec::new(),
            repeats: Self::repeats(&key),
        };
        match key.action {
            Action::Mod(m) => self.mods.press(m),
            Action::Page(p) => {
                self.set_page(p);
                return emits;
            }
            Action::NextLayout => {
                if self.next_layout() {
                    emits.push(Emit::KeymapChanged);
                }
            }
            Action::Close => {}
            Action::Phys(_) | Action::Fixed { .. } | Action::Text(_) => {
                emits = self.typed_key(&key);
                held.last = emits.clone();
                self.mods.key_typed();
            }
        }
        self.held.push(held);
        emits
    }

    fn typed_key(&mut self, key: &Key) -> Vec<Emit> {
        let mods = self.mods.effective();
        let command = [ModKey::Ctrl, ModKey::Alt, ModKey::Super]
            .into_iter()
            .filter(|m| mods.has(*m))
            .fold(ModSet::NONE, ModSet::with);
        let via_im = self.im_active && !mods.has_command();
        match key.action {
            Action::Phys(code) => {
                if via_im {
                    match self.kb.typed(code, mods) {
                        Typed::Text(t) => vec![Emit::Text(t)],
                        Typed::Pending | Typed::Nothing => Vec::new(),
                    }
                } else if self.same_layout() {
                    vec![Emit::Key { code, mods }]
                } else {
                    // Displayed layout differs from the compositor layout: find the keys from the produced character.
                    let text_mods = mods.without_command();
                    match self.kb.typed(code, text_mods) {
                        Typed::Text(t) => self.inject_text(&t, command),
                        Typed::Pending | Typed::Nothing => Vec::new(),
                    }
                }
            }
            Action::Fixed { code, .. } => vec![Emit::Key { code, mods }],
            Action::Text(t) => {
                if via_im {
                    vec![Emit::Text(t.to_string())]
                } else {
                    self.inject_text(t, command)
                }
            }
            _ => Vec::new(),
        }
    }

    pub fn release(&mut self, id: PointId, now_ms: u64) -> Vec<Emit> {
        let Some(pos) = self.held.iter().position(|h| h.id == id) else {
            return Vec::new();
        };
        let held = self.held.remove(pos);
        match self.key(held.idx).map(|k| k.action) {
            Some(Action::Mod(m)) => {
                self.mods.release(m, now_ms);
                Vec::new()
            }
            Some(Action::Close) => vec![Emit::Close],
            _ => Vec::new(),
        }
    }

    pub fn cancel(&mut self, id: PointId) {
        if let Some(pos) = self.held.iter().position(|h| h.id == id) {
            let held = self.held.remove(pos);
            if let Some(Action::Mod(m)) = self.key(held.idx).map(|k| k.action) {
                self.mods.release(m, u64::MAX / 2);
            }
        }
    }

    pub fn is_repeating(&self, id: PointId) -> bool {
        self.held
            .iter()
            .any(|h| h.id == id && h.repeats && !h.last.is_empty())
    }

    /// Repeat: replays the press effect ("once" modifiers were already consumed by the first press).
    pub fn repeat(&mut self, id: PointId) -> Vec<Emit> {
        self.held
            .iter()
            .find(|h| h.id == id && h.repeats)
            .map(|h| h.last.clone())
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub fn any_held(&self) -> bool {
        !self.held.is_empty()
    }
}

impl ModSet {
    pub fn without_command(self) -> ModSet {
        self.without(ModKey::Ctrl)
            .without(ModKey::Alt)
            .without(ModKey::Super)
    }

    pub fn merge(self, other: ModSet) -> ModSet {
        ModKey::ALL
            .into_iter()
            .filter(|m| self.has(*m) || other.has(*m))
            .fold(ModSet::NONE, ModSet::with)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::parse_cosmic_xkb;
    use crate::layout::code;

    fn ui() -> Option<Ui> {
        let names = parse_cosmic_xkb(
            "(layout: \"fr\", variant: \"azerty\", options: Some(\"lv3:ralt_switch\"))",
        );
        let mut ui = Ui::new(
            names,
            &LayoutId::parse("fr:azerty").unwrap(),
            vec![
                LayoutId::parse("fr:azerty").unwrap(),
                LayoutId::parse("us").unwrap(),
            ],
            Page::Letters,
        )?;
        ui.set_size(1920.0, 410.0);
        Some(ui)
    }

    fn find(ui: &Ui, f: impl Fn(&Action) -> bool) -> (f32, f32) {
        let idx = ui
            .rows
            .iter()
            .flatten()
            .position(|k| f(&k.action))
            .expect("key missing");
        let r = ui.rects[idx];
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    fn tap(ui: &mut Ui, id: PointId, at: (f32, f32), t: u64) -> Vec<Emit> {
        let mut e = ui.press(id, at.0, at.1, t);
        e.extend(ui.release(id, t + 50));
        e
    }

    #[test]
    fn letter_goes_through_the_input_method_when_active() {
        let Some(mut ui) = ui() else { return };
        ui.im_active = true;
        let a = find(&ui, |a| *a == Action::Phys(16));
        assert_eq!(tap(&mut ui, 0, a, 0), vec![Emit::Text("a".into())]);
        let shift = find(&ui, |a| *a == Action::Mod(ModKey::Shift));
        tap(&mut ui, 1, shift, 100);
        assert_eq!(tap(&mut ui, 0, a, 300), vec![Emit::Text("A".into())]);
        assert_eq!(tap(&mut ui, 0, a, 600), vec![Emit::Text("a".into())]);
    }

    #[test]
    fn without_input_method_letters_are_virtual_keys() {
        let Some(mut ui) = ui() else { return };
        let a = find(&ui, |a| *a == Action::Phys(16));
        assert_eq!(
            tap(&mut ui, 0, a, 0),
            vec![Emit::Key {
                code: 16,
                mods: ModSet::NONE
            }]
        );
    }

    #[test]
    fn ctrl_combination_is_always_a_virtual_key() {
        let Some(mut ui) = ui() else { return };
        ui.im_active = true;
        ui.set_page(Page::Fn);
        let ctrl = find(&ui, |a| *a == Action::Mod(ModKey::Ctrl));
        tap(&mut ui, 1, ctrl, 0);
        ui.set_page(Page::Letters);
        let c = find(&ui, |a| *a == Action::Phys(46));
        let e = tap(&mut ui, 0, c, 200);
        assert_eq!(
            e,
            vec![Emit::Key {
                code: 46,
                mods: ModSet::NONE.with(ModKey::Ctrl)
            }]
        );
        let e = tap(&mut ui, 0, c, 400);
        assert_eq!(e, vec![Emit::Text("c".into())]);
    }

    #[test]
    fn held_shift_makes_a_chord_with_two_fingers() {
        let Some(mut ui) = ui() else { return };
        ui.im_active = true;
        let shift = find(&ui, |a| *a == Action::Mod(ModKey::Shift));
        let a = find(&ui, |a| *a == Action::Phys(16));
        ui.press(1, shift.0, shift.1, 0);
        assert_eq!(ui.press(2, a.0, a.1, 10), vec![Emit::Text("A".into())]);
        ui.release(2, 60);
        assert_eq!(ui.press(2, a.0, a.1, 80), vec![Emit::Text("A".into())]);
        ui.release(2, 90);
        ui.release(1, 120);
        assert!(ui.mods.effective().is_empty());
    }

    #[test]
    fn symbols_without_im_use_the_layout_keys() {
        let Some(mut ui) = ui() else { return };
        ui.set_page(Page::Symbols);
        let one = find(&ui, |a| *a == Action::Text("1"));
        let e = tap(&mut ui, 0, one, 0);
        assert_eq!(e.len(), 1);
        match &e[0] {
            Emit::Key { code, mods } => {
                assert_eq!(*code, 2);
                assert!(mods.has(ModKey::Shift));
            }
            other => panic!("{other:?}"),
        }
        ui.im_active = true;
        assert_eq!(tap(&mut ui, 0, one, 100), vec![Emit::Text("1".into())]);
    }

    #[test]
    fn pages_switch_and_close_fires_on_release() {
        let Some(mut ui) = ui() else { return };
        let sym = find(&ui, |a| *a == Action::Page(Page::Symbols));
        assert!(ui.press(0, sym.0, sym.1, 0).is_empty());
        assert_eq!(ui.page, Page::Symbols);
        ui.release(0, 10);
        let close = find(&ui, |a| *a == Action::Close);
        assert!(ui.press(0, close.0, close.1, 100).is_empty());
        assert_eq!(ui.release(0, 150), vec![Emit::Close]);
    }

    #[test]
    fn repeat_replays_the_last_effect_only_for_repeatable_keys() {
        let Some(mut ui) = ui() else { return };
        ui.im_active = true;
        let bs = find(
            &ui,
            |a| matches!(a, Action::Fixed { code: c, .. } if *c == code::BACKSPACE),
        );
        ui.press(0, bs.0, bs.1, 0);
        assert!(ui.is_repeating(0));
        assert_eq!(
            ui.repeat(0),
            vec![Emit::Key {
                code: code::BACKSPACE,
                mods: ModSet::NONE
            }]
        );
        ui.release(0, 100);
        assert!(!ui.is_repeating(0));
        let enter = find(
            &ui,
            |a| matches!(a, Action::Fixed { code: c, .. } if *c == code::ENTER),
        );
        ui.press(0, enter.0, enter.1, 0);
        assert!(!ui.is_repeating(0), "Enter does not repeat");
    }

    #[test]
    fn next_layout_cycles_and_asks_for_a_new_keymap() {
        let Some(mut ui) = ui() else { return };
        let lang = find(&ui, |a| *a == Action::NextLayout);
        assert_eq!(ui.layout_label(), "fr:azerty");
        assert_eq!(ui.press(0, lang.0, lang.1, 0), vec![Emit::KeymapChanged]);
        assert_eq!(ui.layout_label(), "us");
        let views = ui.views();
        assert!(views.iter().any(|v| v.label == "q"));
    }

    #[test]
    fn azerty_views_show_accents_and_digit_hints() {
        let Some(mut ui) = ui() else { return };
        let views = ui.views();
        let e_acute = views.iter().find(|v| v.label == "é").expect("é");
        assert_eq!(e_acute.hint.as_deref(), Some("2"));
        assert!(views.iter().any(|v| v.label == "\u{f9}"));
        assert!(views.iter().any(|v| v.label == "\u{e7}"));
    }

    #[test]
    fn other_display_layout_injects_by_character() {
        let Some(mut ui) = ui() else { return };
        // Switch to "us": the key right of Tab (code 16) shows q.
        let lang = find(&ui, |a| *a == Action::NextLayout);
        ui.press(0, lang.0, lang.1, 0);
        ui.release(0, 10);
        let q = find(&ui, |a| *a == Action::Phys(16));
        // The compositor is AZERTY: "q" is typed there with key 30.
        assert_eq!(
            tap(&mut ui, 0, q, 100),
            vec![Emit::Key {
                code: 30,
                mods: ModSet::NONE
            }]
        );
    }

    #[test]
    fn reset_clears_modifiers_and_touches() {
        let Some(mut ui) = ui() else { return };
        let shift = find(&ui, |a| *a == Action::Mod(ModKey::Shift));
        tap(&mut ui, 0, shift, 0);
        ui.press(1, shift.0, shift.1, 10);
        ui.reset();
        assert!(ui.mods.effective().is_empty());
        assert!(!ui.any_held());
    }
}
