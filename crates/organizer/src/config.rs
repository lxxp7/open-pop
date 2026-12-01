//! Settings (`config.json`), usage counter (`usage.json`) and user files
//! under `~/.config/cosmic-app-organizer/`. Reads are tolerant: defaults, and
//! each key applies only if present and well-typed.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const APP: &str = "cosmic-app-organizer";

pub fn config_dir() -> PathBuf {
    common::xdg::config_dir(APP)
}

pub fn config_file() -> PathBuf {
    config_dir().join("config.json")
}

pub fn layout_file() -> PathBuf {
    config_dir().join("layout.json")
}

pub fn style_file() -> PathBuf {
    config_dir().join("style.css")
}

pub fn usage_file() -> PathBuf {
    config_dir().join("usage.json")
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Config {
    /// `system` | `dark` | `light` | `oled` | `oled-nebula` | `transparent`.
    pub theme: String,
    pub window_width: i32,
    pub window_height: i32,
    pub icon_size: i32,
    pub tile_width: i32,
    pub tile_label_lines: i32,
    pub max_columns: i32,
    pub grid_spacing: u32,
    pub close_on_unfocus: bool,
    pub show_frequents: bool,
    pub frequents_count: usize,
    pub hidden: Vec<String>,
    /// `small` | `normal` | `large`. Only serialized when changed.
    #[serde(skip_serializing_if = "is_default_text_size")]
    pub text_size: String,
    /// Veil opacity of the `transparent` theme (35..=97 %). Only serialized when changed.
    #[serde(skip_serializing_if = "is_default_glass_opacity")]
    pub glass_opacity: i32,
}

fn is_default_text_size(v: &String) -> bool {
    *v == Config::default().text_size
}

fn is_default_glass_opacity(v: &i32) -> bool {
    *v == Config::default().glass_opacity
}

impl Default for Config {
    fn default() -> Self {
        Config {
            theme: "system".to_string(),
            window_width: 980,
            window_height: 720,
            icon_size: 44,
            tile_width: 92,
            tile_label_lines: 2,
            max_columns: 30,
            grid_spacing: 6,
            close_on_unfocus: true,
            show_frequents: true,
            frequents_count: 8,
            hidden: Vec::new(),
            text_size: "normal".to_string(),
            glass_opacity: crate::theme::GLASS_OPACITY_DEFAULT,
        }
    }
}

use pop_tools_ui::json_i32 as as_i32;

impl Config {
    pub fn load() -> Config {
        Self::from_value(&common::config::load_value(&config_file()))
    }

    fn from_value(value: &serde_json::Value) -> Config {
        let mut cfg = Config::default();
        let Some(obj) = value.as_object() else {
            return cfg;
        };
        let string = |key: &str, dest: &mut String| {
            if let Some(v) = obj.get(key).and_then(|v| v.as_str()) {
                *dest = v.to_string();
            }
        };
        string("theme", &mut cfg.theme);
        string("text_size", &mut cfg.text_size);
        if let Some(v) = obj.get("glass_opacity").and_then(as_i32) {
            cfg.glass_opacity = v.clamp(
                crate::theme::GLASS_OPACITY_MIN,
                crate::theme::GLASS_OPACITY_MAX,
            );
        }

        for (key, dest) in [
            ("window_width", &mut cfg.window_width),
            ("window_height", &mut cfg.window_height),
            ("icon_size", &mut cfg.icon_size),
            ("tile_width", &mut cfg.tile_width),
            ("tile_label_lines", &mut cfg.tile_label_lines),
            ("max_columns", &mut cfg.max_columns),
        ] {
            if let Some(v) = obj.get(key).and_then(as_i32) {
                *dest = v;
            }
        }
        if let Some(v) = obj.get("grid_spacing").and_then(as_i32) {
            cfg.grid_spacing = v.max(0) as u32;
        }
        if let Some(v) = obj.get("frequents_count").and_then(as_i32) {
            cfg.frequents_count = v.max(0) as usize;
        }
        for (key, dest) in [
            ("close_on_unfocus", &mut cfg.close_on_unfocus),
            ("show_frequents", &mut cfg.show_frequents),
        ] {
            if let Some(v) = obj.get(key).and_then(|v| v.as_bool()) {
                *dest = v;
            }
        }
        if let Some(arr) = obj.get("hidden").and_then(|v| v.as_array()) {
            cfg.hidden = arr
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect();
        }
        cfg
    }

    pub fn look(&self) -> crate::theme::Look {
        crate::theme::Look {
            text: crate::theme::TextSize::from_key(&self.text_size),
            opacity: self.glass_opacity,
            system_dark: false,
        }
    }

    /// Atomic write; errors are reported without interrupting the app.
    pub fn save(&self) {
        if let Err(e) = common::config::save_atomic(&config_file(), self) {
            eprintln!("[warn] saving config: {e}");
        }
    }
}

pub type Usage = BTreeMap<String, i64>;

/// Any error yields an empty table.
pub fn load_usage() -> Usage {
    let value = common::config::load_value(&usage_file());
    let Some(obj) = value.as_object() else {
        return Usage::new();
    };
    obj.iter()
        .filter_map(|(k, v)| {
            v.as_i64()
                .or_else(|| v.as_f64().map(|f| f as i64))
                .map(|n| (k.clone(), n))
        })
        .collect()
}

pub fn save_usage(usage: &Usage) {
    if let Err(e) = common::config::save_atomic(&usage_file(), usage) {
        eprintln!("[warn] saving usage: {e}");
    }
}

pub const DEFAULT_STYLE: &str = r#"/* style.css — customize the organizer appearance.
   Reload the app after editing. Examples (uncomment to try): */

/*
.organizer-window   { background: #1e1e2e; }
.section-title      { color: #89b4fa; font-size: 1.1em; }
.tile               { border-radius: 16px; }
.tile:hover         { background: rgba(137,180,250,0.20); }
.tile-label         { color: #cdd6f4; font-size: 0.85em; }
.page-tab           { font-weight: bold; }
*/
"#;

pub fn ensure_user_files() {
    if let Err(e) = std::fs::create_dir_all(config_dir()) {
        eprintln!("[warn] fichiers de config : {e}");
        return;
    }
    let cfg = config_file();
    if !cfg.exists() {
        if let Err(e) = common::config::save_atomic(&cfg, &Config::default()) {
            eprintln!("[warn] fichiers de config : {e}");
        }
    }
    let style = style_file();
    if !style.exists() {
        if let Err(e) = std::fs::write(&style, DEFAULT_STYLE) {
            eprintln!("[warn] fichiers de config : {e}");
        }
    }
}

/// Idle shutdown delay, read from the Resource Optimizer config
/// (`~/.config/cosmic-resources/config.json`, key
/// `idle_quit_minutes`). `0` = stay resident indefinitely.
pub fn idle_quit_minutes() -> u32 {
    let path = common::xdg::config_file("cosmic-resources", "config.json");
    match common::config::load_value(&path) {
        serde_json::Value::Object(map) => common::config::idle_quit_minutes(&map),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_stable() {
        let c = Config::default();
        assert_eq!(c.icon_size, 44);
        assert_eq!(c.max_columns, 30);
        assert!(c.close_on_unfocus);
        assert_eq!(c.frequents_count, 8);
    }

    #[test]
    fn unknown_and_mistyped_keys_are_ignored() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"icon_size": 64, "max_columns": "beaucoup", "inconnu": 1,
                "hidden": ["a.desktop", 3]}"#,
        )
        .unwrap();
        let c = Config::from_value(&v);
        assert_eq!(c.icon_size, 64);
        assert_eq!(c.max_columns, 30, "mistyped key => default value");
        assert_eq!(c.hidden, vec!["a.desktop".to_string()]);
    }

    #[test]
    fn file_is_read_unchanged_and_written_back_without_new_keys() {
        // Older config.json without the newer keys: defaults, not written until touched.
        let old = r#"{"theme":"oled-nebula","window_width":900,
            "window_height":600,"icon_size":52,"tile_width":96,"tile_label_lines":3,
            "max_columns":12,"grid_spacing":8,"close_on_unfocus":false,
            "show_frequents":false,"frequents_count":5,"hidden":["a.desktop"]}"#;
        let c = Config::from_value(&serde_json::from_str(old).unwrap());
        assert_eq!(c.theme, "oled-nebula");
        assert_eq!(c.icon_size, 52);
        assert_eq!(c.tile_width, 96);
        assert!(!c.show_frequents);
        assert_eq!(c.text_size, "normal");
        assert_eq!(c.glass_opacity, crate::theme::GLASS_OPACITY_DEFAULT);
        let out: serde_json::Value = serde_json::to_value(&c).unwrap();
        let orig: serde_json::Value = serde_json::from_str(old).unwrap();
        assert_eq!(out, orig, "read + write = identical file");
    }

    #[test]
    fn new_keys_round_trip_and_are_clamped() {
        let v: serde_json::Value =
            serde_json::from_str(r#"{"text_size":"large","glass_opacity":500}"#).unwrap();
        let c = Config::from_value(&v);
        assert_eq!(c.text_size, "large");
        assert_eq!(c.glass_opacity, crate::theme::GLASS_OPACITY_MAX);
        let json = serde_json::to_value(&c).unwrap();
        assert_eq!(json["text_size"], "large");
        assert_eq!(Config::from_value(&json), c);
    }

    #[test]
    fn serialised_key_order_is_stable() {
        let json = serde_json::to_string_pretty(&Config::default()).unwrap();
        let keys: Vec<&str> = json
            .lines()
            .filter_map(|l| l.trim().strip_prefix('"'))
            .filter_map(|l| l.split('"').next())
            .collect();
        assert_eq!(
            keys,
            vec![
                "theme",
                "window_width",
                "window_height",
                "icon_size",
                "tile_width",
                "tile_label_lines",
                "max_columns",
                "grid_spacing",
                "close_on_unfocus",
                "show_frequents",
                "frequents_count",
                "hidden",
            ]
        );
    }

    fn opacity_of(json: &str) -> i32 {
        Config::from_value(&serde_json::from_str(json).unwrap()).glass_opacity
    }

    #[test]
    fn glass_opacity_is_bounded_on_read() {
        use crate::theme::{GLASS_OPACITY_DEFAULT as DEF, GLASS_OPACITY_MAX, GLASS_OPACITY_MIN};
        assert_eq!(opacity_of("{}"), DEF, "absent");
        assert_eq!(opacity_of(r#"{"glass_opacity":0}"#), GLASS_OPACITY_MIN);
        assert_eq!(opacity_of(r#"{"glass_opacity":-20}"#), GLASS_OPACITY_MIN);
        assert_eq!(opacity_of(r#"{"glass_opacity":100}"#), GLASS_OPACITY_MAX);
        assert_eq!(opacity_of(r#"{"glass_opacity":101}"#), GLASS_OPACITY_MAX);
        assert_eq!(opacity_of(r#"{"glass_opacity":60}"#), 60);
        assert_eq!(
            opacity_of(&format!(r#"{{"glass_opacity":{GLASS_OPACITY_MIN}}}"#)),
            GLASS_OPACITY_MIN
        );
        assert_eq!(
            opacity_of(&format!(r#"{{"glass_opacity":{GLASS_OPACITY_MAX}}}"#)),
            GLASS_OPACITY_MAX
        );
        assert_eq!(opacity_of(r#"{"glass_opacity":"beaucoup"}"#), DEF);
        assert_eq!(opacity_of(r#"{"glass_opacity":null}"#), DEF);
    }

    #[test]
    fn a_file_with_unknown_keys_is_read_and_rewritten_cleanly() {
        let dir =
            std::env::temp_dir().join(format!("organizer-config-test-{}", std::process::id()));
        let path = dir.join("config.json");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            &path,
            r#"{"icon_size":60,"glass_opacity":10,"cle_future":{"a":1},"hidden":["x.desktop"]}"#,
        )
        .unwrap();

        let cfg = Config::from_value(&common::config::load_value(&path));
        assert_eq!(cfg.icon_size, 60);
        assert_eq!(cfg.glass_opacity, crate::theme::GLASS_OPACITY_MIN);
        common::config::save_atomic(&path, &cfg).unwrap();

        let back = common::config::load_value(&path);
        assert!(back.get("cle_future").is_none());
        assert_eq!(back["icon_size"], 60);
        assert_eq!(back["glass_opacity"], crate::theme::GLASS_OPACITY_MIN);
        assert_eq!(Config::from_value(&back), cfg);
        std::fs::remove_dir_all(&dir).ok();
    }
}
