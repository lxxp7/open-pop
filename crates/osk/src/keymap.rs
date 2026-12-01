//! xkb keymap of the active layout: key labels, produced text (dead keys and Compose included), reverse character -> key lookup, keymap text sent to the virtual keyboard.
//!
//! The layout is read from the COSMIC configuration (`com.system76.CosmicComp/v1/xkb_config`) so the virtual keyboard types exactly what the physical keyboard types.

use std::collections::HashMap;
use std::path::PathBuf;

use xkbcommon::xkb;

use crate::layout::ModKey;
use crate::mods::ModSet;

const EVDEV_OFFSET: u32 = 8;

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct XkbNames {
    pub rules: String,
    pub model: String,
    pub layout: String,
    pub variant: String,
    pub options: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutId {
    pub layout: String,
    pub variant: String,
}

impl LayoutId {
    pub fn parse(s: &str) -> Option<LayoutId> {
        let s = s.trim();
        if s.is_empty() {
            return None;
        }
        let (layout, variant) = s.split_once(':').unwrap_or((s, ""));
        let ok = |t: &str| {
            t.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        };
        (!layout.is_empty() && ok(layout) && ok(variant)).then(|| LayoutId {
            layout: layout.to_string(),
            variant: variant.to_string(),
        })
    }

    pub fn label(&self) -> String {
        if self.variant.is_empty() {
            self.layout.clone()
        } else {
            format!("{}:{}", self.layout, self.variant)
        }
    }
}

fn ron_string(text: &str, field: &str) -> Option<String> {
    for line in text.lines() {
        let t = line.trim_start().trim_start_matches('(').trim_start();
        let Some(rest) = t.strip_prefix(field) else {
            continue;
        };
        let Some(rest) = rest.trim_start().strip_prefix(':') else {
            continue;
        };
        let q1 = rest.find('"')?;
        let q2 = rest[q1 + 1..].find('"')?;
        return Some(rest[q1 + 1..q1 + 1 + q2].to_string());
    }
    None
}

pub fn parse_cosmic_xkb(text: &str) -> XkbNames {
    let get = |f| ron_string(text, f).unwrap_or_default();
    let mut n = XkbNames {
        rules: get("rules"),
        model: get("model"),
        layout: get("layout"),
        variant: get("variant"),
        options: get("options"),
    };
    if n.layout.trim().is_empty() {
        n.layout = "us".into();
        n.variant.clear();
    }
    n
}

pub fn parse_repeat(text: &str) -> (u64, u64) {
    let num = |field: &str| -> Option<u64> {
        text.lines().find_map(|l| {
            let t = l.trim_start().trim_start_matches('(').trim_start();
            let rest = t.strip_prefix(field)?.trim_start().strip_prefix(':')?;
            rest.trim().trim_end_matches([',', ')']).trim().parse().ok()
        })
    };
    let delay = num("repeat_delay").unwrap_or(600).clamp(100, 2000);
    let rate = num("repeat_rate").unwrap_or(25).clamp(2, 60);
    (delay, 1000 / rate)
}

pub fn cosmic_xkb_path() -> PathBuf {
    common::xdg::config_home()
        .join("cosmic")
        .join("com.system76.CosmicComp")
        .join("v1")
        .join("xkb_config")
}

pub fn system_names() -> XkbNames {
    parse_cosmic_xkb(&std::fs::read_to_string(cosmic_xkb_path()).unwrap_or_default())
}

/// Offered layouts: the system's (`fr,us` with parallel variants `azerty,`), with `preferred` (`osk_layout` setting) first.
pub fn layout_list(names: &XkbNames, preferred: &str) -> Vec<LayoutId> {
    let layouts: Vec<&str> = names.layout.split(',').collect();
    let variants: Vec<&str> = names.variant.split(',').collect();
    let mut out: Vec<LayoutId> = Vec::new();
    if !preferred.eq_ignore_ascii_case("auto") {
        out.extend(LayoutId::parse(preferred));
    }
    for (i, l) in layouts.iter().enumerate() {
        let id = LayoutId::parse(&format!(
            "{}:{}",
            l.trim(),
            variants.get(i).copied().unwrap_or("").trim()
        ));
        if let Some(id) = id {
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
    if out.is_empty() {
        out.push(LayoutId {
            layout: "us".into(),
            variant: String::new(),
        });
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Typed {
    Text(String),
    /// Start of a sequence (dead key / Compose): nothing to commit yet.
    Pending,
    Nothing,
}

pub struct Keyboard {
    keymap: xkb::Keymap,
    state: xkb::State,
    compose: Option<xkb::compose::State>,
    masks: HashMap<ModKey, u32>,
    reverse: HashMap<char, (u32, ModSet)>,
    text: String,
    pub id: LayoutId,
}

fn is_dead(sym: u32) -> bool {
    (0xfe50..=0xfe93).contains(&sym)
}

fn dead_char(sym: u32) -> char {
    match sym {
        0xfe50 => '`',
        0xfe51 => '´',
        0xfe52 => '^',
        0xfe53 => '~',
        0xfe54 => '¯',
        0xfe55 => '˘',
        0xfe56 => '˙',
        0xfe57 => '¨',
        0xfe58 => '°',
        0xfe59 => '˝',
        0xfe5a => 'ˇ',
        0xfe5b => '¸',
        0xfe5c => '˛',
        _ => '◌',
    }
}

impl Keyboard {
    pub fn new(names: &XkbNames, id: &LayoutId) -> Option<Keyboard> {
        let ctx = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let options = (!names.options.is_empty()).then(|| names.options.clone());
        let keymap = xkb::Keymap::new_from_names(
            &ctx,
            names.rules.as_str(),
            names.model.as_str(),
            id.layout.as_str(),
            id.variant.as_str(),
            options,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )?;
        let state = xkb::State::new(&keymap);
        let mut masks = HashMap::new();
        for (m, name) in [
            (ModKey::Shift, "Shift"),
            (ModKey::Caps, "Lock"),
            (ModKey::Ctrl, "Control"),
            (ModKey::Alt, "Mod1"),
            (ModKey::Super, "Mod4"),
            (ModKey::AltGr, "Mod5"),
        ] {
            let idx = keymap.mod_get_index(name);
            if idx != xkb::MOD_INVALID {
                masks.insert(m, 1u32 << idx);
            }
        }
        let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
            .iter()
            .find_map(|v| std::env::var_os(v).filter(|s| !s.is_empty()))
            .unwrap_or_else(|| "C".into());
        let compose =
            xkb::compose::Table::new_from_locale(&ctx, &locale, xkb::compose::COMPILE_NO_FLAGS)
                .ok()
                .map(|t| xkb::compose::State::new(&t, xkb::compose::STATE_NO_FLAGS));
        let text = keymap.get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1);
        let mut kb = Keyboard {
            keymap,
            state,
            compose,
            masks,
            reverse: HashMap::new(),
            text,
            id: id.clone(),
        };
        kb.build_reverse();
        Some(kb)
    }

    pub fn keymap_text(&self) -> &str {
        &self.text
    }

    /// xkb mask of a set of modifiers (for the virtual keyboard's `modifiers`). A modifier absent from the keymap is ignored.
    pub fn mask(&self, mods: ModSet) -> u32 {
        ModKey::ALL
            .into_iter()
            .filter(|m| mods.has(*m))
            .filter_map(|m| self.masks.get(&m))
            .fold(0, |a, b| a | b)
    }

    fn set_mods(&mut self, mods: ModSet) {
        let mask = self.mask(mods);
        self.state.update_mask(mask, 0, 0, 0, 0, 0);
    }

    fn keycode(evdev: u32) -> xkb::Keycode {
        xkb::Keycode::new(evdev + EVDEV_OFFSET)
    }

    fn build_reverse(&mut self) {
        let combos = [
            ModSet::NONE,
            ModSet::NONE.with(ModKey::Shift),
            ModSet::NONE.with(ModKey::AltGr),
            ModSet::NONE.with(ModKey::Shift).with(ModKey::AltGr),
        ];
        let (min, max) = (
            self.keymap.min_keycode().raw(),
            self.keymap.max_keycode().raw(),
        );
        for mods in combos {
            self.set_mods(mods);
            for raw in min..=max {
                // Main keyboard keys only (evdev < 128): multimedia keys (XF86...) are not typed on a keyboard.
                if !(EVDEV_OFFSET..EVDEV_OFFSET + 128).contains(&raw) {
                    continue;
                }
                let kc = xkb::Keycode::new(raw);
                if is_dead(self.state.key_get_one_sym(kc).raw()) {
                    continue;
                }
                let s = self.state.key_get_utf8(kc);
                let mut chars = s.chars();
                if let (Some(c), None) = (chars.next(), chars.next()) {
                    if !c.is_control() {
                        self.reverse.entry(c).or_insert((raw - EVDEV_OFFSET, mods));
                    }
                }
            }
        }
        self.set_mods(ModSet::NONE);
    }

    pub fn find_char(&self, c: char) -> Option<(u32, ModSet)> {
        self.reverse.get(&c).copied()
    }

    /// Label of a physical key with the text modifiers (Shift, Caps Lock, AltGr); `None` if the key has no character.
    pub fn label(&mut self, evdev: u32, mods: ModSet) -> Option<String> {
        let text_mods = [ModKey::Shift, ModKey::Caps, ModKey::AltGr]
            .into_iter()
            .filter(|m| mods.has(*m))
            .fold(ModSet::NONE, ModSet::with);
        self.set_mods(text_mods);
        let kc = Self::keycode(evdev);
        let sym = self.state.key_get_one_sym(kc).raw();
        if is_dead(sym) {
            return Some(dead_char(sym).to_string());
        }
        let s = self.state.key_get_utf8(kc);
        (!s.is_empty() && !s.chars().any(|c| c.is_control())).then_some(s)
    }

    /// What typing `evdev` with `mods` produces (dead keys and Compose resolved). Only call when no command modifier is active.
    pub fn typed(&mut self, evdev: u32, mods: ModSet) -> Typed {
        self.set_mods(mods);
        let kc = Self::keycode(evdev);
        let sym = self.state.key_get_one_sym(kc);
        let plain = self.state.key_get_utf8(kc);
        if let Some(compose) = self.compose.as_mut() {
            if sym.raw() != 0 {
                compose.feed(sym);
                match compose.status() {
                    xkb::compose::Status::Composing => return Typed::Pending,
                    xkb::compose::Status::Composed => {
                        let out = compose.utf8();
                        compose.reset();
                        return out.map_or(Typed::Nothing, Typed::Text);
                    }
                    xkb::compose::Status::Cancelled => {
                        compose.reset();
                        // The key that cancels a sequence is itself a valid keystroke (except a dead key).
                        return if is_dead(sym.raw()) || plain.is_empty() {
                            Typed::Nothing
                        } else {
                            Typed::Text(plain)
                        };
                    }
                    xkb::compose::Status::Nothing => {}
                }
            }
        }
        if plain.is_empty() || plain.chars().any(|c| c.is_control()) {
            Typed::Nothing
        } else {
            Typed::Text(plain)
        }
    }

    pub fn reset_compose(&mut self) {
        if let Some(c) = self.compose.as_mut() {
            c.reset();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::code;

    const COSMIC: &str = "(\n    rules: \"\",\n    model: \"\",\n    layout: \"fr\",\n    variant: \"azerty\",\n    options: Some(\"lv3:ralt_switch,compose:rctrl\"),\n    repeat_delay: 600,\n    repeat_rate: 25,\n)";

    fn fr() -> Option<Keyboard> {
        let names = parse_cosmic_xkb(COSMIC);
        Keyboard::new(&names, &LayoutId::parse("fr:azerty").unwrap())
    }

    #[test]
    fn parses_cosmic_config() {
        let n = parse_cosmic_xkb(COSMIC);
        assert_eq!(n.layout, "fr");
        assert_eq!(n.variant, "azerty");
        assert_eq!(n.options, "lv3:ralt_switch,compose:rctrl");
        assert_eq!(n.rules, "");
    }

    #[test]
    fn parses_repeat_with_defaults_and_bounds() {
        assert_eq!(parse_repeat(COSMIC), (600, 40));
        assert_eq!(parse_repeat(""), (600, 40));
        assert_eq!(
            parse_repeat("(\n repeat_delay: 5,\n repeat_rate: 1000,\n)"),
            (100, 16)
        );
    }

    #[test]
    fn empty_config_falls_back_to_us() {
        let n = parse_cosmic_xkb("");
        assert_eq!(n.layout, "us");
        assert_eq!(layout_list(&n, "auto").len(), 1);
    }

    #[test]
    fn layout_list_merges_preferred_and_system() {
        let n = XkbNames {
            layout: "fr,us".into(),
            variant: "azerty,".into(),
            ..Default::default()
        };
        let l = layout_list(&n, "auto");
        assert_eq!(
            l.iter().map(|i| i.label()).collect::<Vec<_>>(),
            ["fr:azerty", "us"]
        );
        let l = layout_list(&n, "us");
        assert_eq!(
            l.iter().map(|i| i.label()).collect::<Vec<_>>(),
            ["us", "fr:azerty"]
        );
        assert!(LayoutId::parse("fr;rm -rf").is_none());
        assert!(LayoutId::parse("").is_none());
    }

    #[test]
    fn azerty_labels_and_levels() {
        let Some(mut kb) = fr() else { return };
        let none = ModSet::NONE;
        assert_eq!(kb.label(16, none).as_deref(), Some("a"));
        assert_eq!(kb.label(16, none.with(ModKey::Shift)).as_deref(), Some("A"));
        assert_eq!(kb.label(16, none.with(ModKey::Caps)).as_deref(), Some("A"));
        assert_eq!(kb.label(3, none).as_deref(), Some("\u{e9}"));
        assert_eq!(kb.label(8, none).as_deref(), Some("\u{e8}"));
        assert_eq!(kb.label(10, none).as_deref(), Some("\u{e7}"));
        assert_eq!(kb.label(11, none).as_deref(), Some("\u{e0}"));
        assert_eq!(kb.label(3, none.with(ModKey::Shift)).as_deref(), Some("2"));
        assert_eq!(kb.label(40, none).as_deref(), Some("\u{f9}"));
        assert_eq!(kb.label(18, none.with(ModKey::AltGr)).as_deref(), Some("€"));
        assert_eq!(kb.label(code::ISO, none).as_deref(), Some("<"));
    }

    #[test]
    fn reverse_lookup_finds_digits_and_symbols() {
        let Some(kb) = fr() else { return };
        let (code, mods) = kb.find_char('1').unwrap();
        assert_eq!(code, 2);
        assert!(mods.has(ModKey::Shift));
        let (code, mods) = kb.find_char('a').unwrap();
        assert_eq!(code, 16);
        assert!(mods.is_empty());
        let (_, mods) = kb.find_char('€').unwrap();
        assert!(mods.has(ModKey::AltGr));
        assert!(kb.find_char('☺').is_none());
    }

    #[test]
    fn typed_text_and_masks() {
        let Some(mut kb) = fr() else { return };
        assert_eq!(kb.typed(16, ModSet::NONE), Typed::Text("a".into()));
        assert_eq!(
            kb.typed(16, ModSet::NONE.with(ModKey::Shift)),
            Typed::Text("A".into())
        );
        assert_ne!(kb.mask(ModSet::NONE.with(ModKey::Shift)), 0);
        assert_eq!(kb.mask(ModSet::NONE), 0);
        assert!(kb.keymap_text().contains("xkb_keymap"));
    }

    #[test]
    fn dead_circumflex_then_vowel_composes() {
        let Some(mut kb) = fr() else { return };
        if kb.compose.is_none() {
            return;
        }
        // ^ (key 26 on AZERTY) then e (18).
        let first = kb.typed(26, ModSet::NONE);
        assert_eq!(first, Typed::Pending);
        match kb.typed(18, ModSet::NONE) {
            Typed::Text(t) => assert_eq!(t, "\u{ea}"),
            other => panic!("expected \u{ea}, got {other:?}"),
        }
    }
}
