//! Shared appearance: theme, text size and glass opacity, read from the
//! organizer configuration so the whole suite stays consistent, then
//! installed in a single CSS provider.

use std::cell::RefCell;
use std::path::PathBuf;

use gtk::gdk;

use crate::css::{build_css, AppLayer, BASE_CSS, EXTRAS};
use crate::palette::{
    palette_key, render, resolve_palette, Look, TextSize, GLASS_OPACITY_DEFAULT, GLASS_OPACITY_MAX,
    GLASS_OPACITY_MIN,
};

const OWNER_APP: &str = "cosmic-app-organizer";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Appearance {
    /// Theme key (see [`crate::THEME_KEYS`]); any unknown key means `system`.
    pub theme: String,
    pub text_size: TextSize,
    /// Opacity of the "transparent" theme veil, in percent.
    pub glass_opacity: i32,
}

impl Default for Appearance {
    fn default() -> Appearance {
        Appearance {
            theme: "system".to_string(),
            text_size: TextSize::Normal,
            glass_opacity: GLASS_OPACITY_DEFAULT,
        }
    }
}

/// Tolerant JSON integer (a float is truncated), clamped to `i32`.
pub fn json_i32(v: &serde_json::Value) -> Option<i32> {
    v.as_i64()
        .or_else(|| v.as_f64().map(|f| f as i64))
        .map(|n| n.clamp(i32::MIN as i64, i32::MAX as i64) as i32)
}

impl Appearance {
    pub fn shared_path() -> PathBuf {
        common::xdg::config_file(OWNER_APP, "config.json")
    }

    /// Reads the `theme`, `text_size` and `glass_opacity` keys of the organizer
    /// configuration. Read-only and tolerant: a missing file, invalid JSON or a
    /// key of the wrong type gives the default value.
    pub fn shared() -> Appearance {
        Appearance::from_value(&common::config::load_value(&Appearance::shared_path()))
    }

    pub fn from_value(value: &serde_json::Value) -> Appearance {
        let mut out = Appearance::default();
        let Some(obj) = value.as_object() else {
            return out;
        };
        if let Some(theme) = obj.get("theme").and_then(|v| v.as_str()) {
            out.theme = palette_key(theme).to_string();
        }
        if let Some(size) = obj.get("text_size").and_then(|v| v.as_str()) {
            out.text_size = TextSize::from_key(size);
        }
        if let Some(opacity) = obj.get("glass_opacity").and_then(json_i32) {
            out.glass_opacity = opacity.clamp(GLASS_OPACITY_MIN, GLASS_OPACITY_MAX);
        }
        out
    }

    pub fn look(&self, system_dark: bool) -> Look {
        Look {
            text: self.text_size,
            opacity: self.glass_opacity,
            system_dark,
        }
    }

    /// Complete stylesheet of an application without its own templates: base style,
    /// generic surfaces, text scale, then the extras
    /// ([`EXTRAS`]: text selection, chips).
    pub fn stylesheet(&self, system_dark: bool) -> String {
        let look = self.look(system_dark);
        let css = build_css(&self.theme, &look, &AppLayer::NONE);
        let extras = render(EXTRAS, resolve_palette(&self.theme, &look), &look);
        format!("{BASE_CSS}\n{css}{extras}")
    }
}

/// The system GTK theme is dark (name ending in `-dark` or dark preference): the
/// "system" theme takes its light reds there.
pub fn system_prefers_dark() -> bool {
    gtk::Settings::default().is_some_and(|s| {
        s.is_gtk_application_prefer_dark_theme()
            || s.gtk_theme_name()
                .is_some_and(|n| n.to_lowercase().contains("dark"))
    })
}

struct Applied {
    display: gdk::Display,
    provider: gtk::CssProvider,
    key: (Appearance, bool),
}

thread_local! {
    static APPLIED: RefCell<Option<Applied>> = const { RefCell::new(None) };
}

/// Installs the appearance on `display` (priority `APPLICATION`) in **a single**
/// CSS provider, created on first call and reloaded only when the
/// appearance (or the dark/light GTK theme) changed. Returns `true` if the CSS
/// was (re)loaded. Call after GTK initialisation, at startup and on every
/// settings change; no timer, no polling.
pub fn apply(appearance: &Appearance, display: &gdk::Display) -> bool {
    let key = (appearance.clone(), system_prefers_dark());
    APPLIED.with(|slot| {
        let mut slot = slot.borrow_mut();
        match slot.as_mut() {
            Some(a) if &a.display == display => {
                if a.key == key {
                    return false;
                }
                a.provider.load_from_string(&appearance.stylesheet(key.1));
                a.key = key;
            }
            _ => {
                if let Some(old) = slot.take() {
                    gtk::style_context_remove_provider_for_display(&old.display, &old.provider);
                }
                let provider = gtk::CssProvider::new();
                provider.load_from_string(&appearance.stylesheet(key.1));
                gtk::style_context_add_provider_for_display(
                    display,
                    &provider,
                    gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
                );
                *slot = Some(Applied {
                    display: display.clone(),
                    provider,
                    key,
                });
            }
        }
        true
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn missing_or_invalid_config_gives_the_defaults() {
        assert_eq!(Appearance::from_value(&json!(null)), Appearance::default());
        assert_eq!(
            Appearance::from_value(&json!([1, 2])),
            Appearance::default()
        );
        assert_eq!(Appearance::from_value(&json!({})), Appearance::default());
        let a = Appearance::from_value(&json!({
            "theme": 3, "text_size": ["large"], "glass_opacity": "beaucoup"
        }));
        assert_eq!(a, Appearance::default());
    }

    #[test]
    fn reads_the_organizer_keys_and_ignores_the_rest() {
        let a = Appearance::from_value(&json!({
            "theme": "oled-nebula", "text_size": "large",
            "glass_opacity": 50, "icon_size": 44
        }));
        assert_eq!(a.theme, "oled-nebula");
        assert_eq!(a.text_size, TextSize::Large);
        assert_eq!(a.glass_opacity, 50);
    }

    #[test]
    fn unknown_values_are_normalised_and_the_opacity_is_bounded() {
        let a = Appearance::from_value(&json!({
            "theme": "neon", "text_size": "huge", "glass_opacity": 4000
        }));
        assert_eq!(a.theme, "system");
        assert_eq!(a.text_size, TextSize::Normal);
        assert_eq!(a.glass_opacity, GLASS_OPACITY_MAX);
        let low = Appearance::from_value(&json!({ "glass_opacity": -3.7 }));
        assert_eq!(low.glass_opacity, GLASS_OPACITY_MIN);
        let float = Appearance::from_value(&json!({ "glass_opacity": 60.9 }));
        assert_eq!(float.glass_opacity, 60);
    }

    #[test]
    fn json_i32_accepts_integers_and_floats_only() {
        assert_eq!(json_i32(&json!(7)), Some(7));
        assert_eq!(json_i32(&json!(7.9)), Some(7));
        assert_eq!(json_i32(&json!(i64::MAX)), Some(i32::MAX));
        assert_eq!(json_i32(&json!("7")), None);
    }

    #[test]
    fn stylesheet_follows_the_theme_and_the_text_scale() {
        let mut a = Appearance {
            theme: "light".into(),
            ..Appearance::default()
        };
        let css = a.stylesheet(false);
        assert!(css.starts_with(BASE_CSS));
        assert!(css.contains("window.organizer-dialog {\n    background-color: #F6F7FA;"));
        assert!(!css.contains("window, popover { font-size"));
        a.text_size = TextSize::Small;
        assert!(a
            .stylesheet(false)
            .contains("window, popover { font-size: 90%; }"));
    }

    #[test]
    fn shared_reads_the_organizer_file_without_writing_anything() {
        let dir = std::env::temp_dir().join(format!("pop-tools-ui-{}", std::process::id()));
        let file = dir.join("config.json");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&file, r#"{"theme": "dark", "glass_opacity": 61}"#).unwrap();
        let a = Appearance::from_value(&common::config::load_value(&file));
        assert_eq!((a.theme.as_str(), a.glass_opacity), ("dark", 61));
        let none = common::config::load_value(&dir.join("absent.json"));
        assert_eq!(Appearance::from_value(&none), Appearance::default());
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(Appearance::shared_path().ends_with("cosmic-app-organizer/config.json"));
    }
}
