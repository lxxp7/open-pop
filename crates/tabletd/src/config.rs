//! Tablet-mode configuration, `~/.config/cosmic-tablet-mode/config.json`.
//!
//! Keys: `output`, `auto_rotate`, `settle_ms`, `mapping`, `osk_command` (+ opt-in OSK keys).
//! Reading is tolerant per field: start from the defaults, apply each key only when present **and of the
//! right type**; unknown or mistyped keys are ignored without invalidating the rest.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const APP: &str = "cosmic-tablet-mode";
const CONFIG_NAME: &str = "config.json";

/// Sensor orientation -> `cosmic-randr` transform.
pub fn default_mapping() -> BTreeMap<String, String> {
    [
        ("normal", "normal"),
        ("bottom-up", "rotate180"),
        ("left-up", "rotate90"),
        ("right-up", "rotate270"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect()
}

const DEFAULT_SETTLE_MS: u64 = 700;

pub fn path() -> PathBuf {
    common::xdg::config_file(APP, CONFIG_NAME)
}

/// Daemon config. Field order = serialization order.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// Targeted screen; empty = auto-detection (first active screen).
    pub output: String,
    /// `false` = rotation lock.
    pub auto_rotate: bool,
    /// Stability required (ms) before applying a rotation (debounce).
    pub settle_ms: u64,
    /// Orientation capteur -> transformation `cosmic-randr`.
    pub mapping: BTreeMap<String, String>,
    /// Command of a virtual keyboard to launch in tablet mode (optional).
    pub osk_command: String,
    /// Opt-in. If `true` **and** `osk_command` is non-empty, the daemon launches the on-screen keyboard
    /// in rotated orientation and closes it on return to `normal`. Absent => `false`.
    #[serde(default)]
    pub osk_auto: bool,
    /// `pop-osk` auto-show on text fields: `tablet` (tablet mode only), `always`, `never`. See [`OSK_SHOW`].
    #[serde(default = "default_osk_show")]
    pub osk_show: String,
    /// `auto` (COSMIC's layout) or `fr`, `us`, `fr:azerty`...
    #[serde(default = "default_osk_layout")]
    pub osk_layout: String,
    /// Keyboard height in percent of the screen ([`OSK_HEIGHT_RANGE`]).
    #[serde(default = "default_osk_height")]
    pub osk_height: u32,
    /// Keyboard opacity in percent ([`OSK_OPACITY_RANGE`]).
    #[serde(default = "default_osk_opacity")]
    pub osk_opacity: u32,
}

pub const OSK_SHOW: [&str; 3] = ["tablet", "always", "never"];
pub const OSK_HEIGHT_RANGE: (u32, u32) = (25, 60);
pub const OSK_OPACITY_RANGE: (u32, u32) = (40, 100);

fn default_osk_show() -> String {
    "tablet".to_string()
}
fn default_osk_layout() -> String {
    "auto".to_string()
}
fn default_osk_height() -> u32 {
    38
}
fn default_osk_opacity() -> u32 {
    100
}

impl Default for Config {
    fn default() -> Self {
        Config {
            output: String::new(),
            auto_rotate: true,
            settle_ms: DEFAULT_SETTLE_MS,
            mapping: default_mapping(),
            osk_command: String::new(),
            osk_auto: false,
            osk_show: default_osk_show(),
            osk_layout: default_osk_layout(),
            osk_height: default_osk_height(),
            osk_opacity: default_osk_opacity(),
        }
    }
}

impl Config {
    pub fn load() -> Config {
        Self::from_value(&common::config::load_value(&path()))
    }

    pub fn from_value(value: &serde_json::Value) -> Config {
        let mut cfg = Config::default();
        let Some(obj) = value.as_object() else {
            return cfg;
        };

        if let Some(v) = obj.get("output").and_then(|v| v.as_str()) {
            cfg.output = v.to_string();
        }
        if let Some(v) = obj.get("auto_rotate").and_then(|v| v.as_bool()) {
            cfg.auto_rotate = v;
        }
        if let Some(v) = obj
            .get("settle_ms")
            .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f.max(0.0) as u64)))
        {
            cfg.settle_ms = v;
        }
        if let Some(v) = obj.get("osk_command").and_then(|v| v.as_str()) {
            cfg.osk_command = v.to_string();
        }
        if let Some(v) = obj.get("osk_auto").and_then(|v| v.as_bool()) {
            cfg.osk_auto = v;
        }
        if let Some(v) = obj.get("osk_show").and_then(|v| v.as_str()) {
            if OSK_SHOW.contains(&v) {
                cfg.osk_show = v.to_string();
            }
        }
        if let Some(v) = obj.get("osk_layout").and_then(|v| v.as_str()) {
            if !v.trim().is_empty() {
                cfg.osk_layout = v.trim().to_string();
            }
        }
        let pct = |key: &str, (lo, hi): (u32, u32), default: u32| {
            obj.get(key)
                .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f.max(0.0) as u64)))
                .map_or(default, |n| (n.min(u32::MAX as u64) as u32).clamp(lo, hi))
        };
        cfg.osk_height = pct("osk_height", OSK_HEIGHT_RANGE, cfg.osk_height);
        cfg.osk_opacity = pct("osk_opacity", OSK_OPACITY_RANGE, cfg.osk_opacity);
        // mapping falls back to the default unless it is a non-empty object.
        if let Some(map) = obj.get("mapping").and_then(|v| v.as_object()) {
            let parsed: BTreeMap<String, String> = map
                .iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect();
            if !parsed.is_empty() {
                cfg.mapping = parsed;
            }
        }
        cfg
    }

    /// Transform for an orientation, or `None` (missing from the mapping or empty value).
    pub fn transform_for(&self, orientation: &str) -> Option<&str> {
        match self.mapping.get(orientation) {
            Some(t) if !t.is_empty() => Some(t.as_str()),
            _ => None,
        }
    }
}

impl Config {
    /// Writes the config atomically to [`path`] (the six base keys in order, then `osk_auto`). The daemon
    /// rereads it on each event.
    pub fn save(&self) -> std::io::Result<()> {
        self.save_to(&path())
    }

    ///
    /// Keys this schema does not know (added by another version
    /// or another tool) are **kept**: we merge into the existing
    /// JSON instead of rewriting it.
    pub fn save_to(&self, path: &std::path::Path) -> std::io::Result<()> {
        let mut merged = match common::config::load_value(path) {
            serde_json::Value::Object(map) => map,
            _ => serde_json::Map::new(),
        };
        if let serde_json::Value::Object(mine) = serde_json::to_value(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?
        {
            for (k, v) in mine {
                merged.insert(k, v);
            }
        }
        common::config::save_atomic(path, &serde_json::Value::Object(merged))
    }

    pub fn load_from(path: &std::path::Path) -> Config {
        Self::from_value(&common::config::load_value(path))
    }
}

/// Writes the default config if the file does not exist. A write error is reported but not fatal.
pub fn ensure() {
    let p = path();
    if p.exists() {
        return;
    }
    if let Err(e) = common::config::save_atomic(&p, &Config::default()) {
        eprintln!("[warn] could not back up config: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn defaults_match_v1() {
        let c = Config::default();
        assert!(c.output.is_empty());
        assert!(c.auto_rotate);
        assert_eq!(c.settle_ms, 700);
        assert_eq!(
            c.mapping.get("left-up").map(String::as_str),
            Some("rotate90")
        );
        assert_eq!(
            c.mapping.get("right-up").map(String::as_str),
            Some("rotate270")
        );
        assert_eq!(
            c.mapping.get("bottom-up").map(String::as_str),
            Some("rotate180")
        );
        assert_eq!(c.mapping.get("normal").map(String::as_str), Some("normal"));
    }

    #[test]
    fn reads_v1_file_verbatim() {
        let v1 = json!({
            "output": "eDP-1",
            "auto_rotate": false,
            "settle_ms": 500,
            "mapping": {
                "normal": "normal",
                "bottom-up": "rotate180",
                "left-up": "rotate270",
                "right-up": "rotate90"
            },
            "osk_command": "onboard"
        });
        let c = Config::from_value(&v1);
        assert_eq!(c.output, "eDP-1");
        assert!(!c.auto_rotate);
        assert_eq!(c.settle_ms, 500);
        assert_eq!(c.osk_command, "onboard");
        assert_eq!(c.transform_for("left-up"), Some("rotate270"));
        // Key absent => opt-in disabled.
        assert!(!c.osk_auto);
    }

    #[test]
    fn osk_auto_is_opt_in() {
        assert!(!Config::default().osk_auto);
        assert!(!Config::from_value(&json!({ "osk_command": "onboard" })).osk_auto);
        assert!(Config::from_value(&json!({ "osk_auto": true })).osk_auto);
        // Wrongly typed => ignored, stays false.
        assert!(!Config::from_value(&json!({ "osk_auto": "yes" })).osk_auto);
    }

    #[test]
    fn serialization_keeps_v1_key_order() {
        // The six base keys come out in fixed order; `osk_auto` comes after.
        let json = serde_json::to_string_pretty(&Config::default()).unwrap();
        let pos = |k: &str| json.find(&format!("\"{k}\"")).expect("key present");
        let keys = [
            "output",
            "auto_rotate",
            "settle_ms",
            "mapping",
            "osk_command",
            "osk_auto",
            "osk_show",
        ];
        for w in keys.windows(2) {
            assert!(pos(w[0]) < pos(w[1]), "{} must precede {}", w[0], w[1]);
        }
    }

    #[test]
    fn bad_field_does_not_wipe_the_rest() {
        // mistyped settle_ms: fall back to the default without losing auto_rotate.
        let v = json!({ "auto_rotate": false, "settle_ms": "oops" });
        let c = Config::from_value(&v);
        assert!(!c.auto_rotate);
        assert_eq!(c.settle_ms, 700);
    }

    #[test]
    fn empty_mapping_falls_back_to_default() {
        let c = Config::from_value(&json!({ "mapping": {} }));
        assert_eq!(c.transform_for("normal"), Some("normal"));
    }

    #[test]
    fn save_then_load_round_trips_through_an_atomic_write() {
        let dir = std::env::temp_dir().join(format!("tabletd-cfg-{}", std::process::id()));
        let file = dir.join("config.json");
        let mut c = Config {
            auto_rotate: false,
            osk_command: "onboard".into(),
            ..Config::default()
        };
        c.mapping.insert("left-up".into(), "rotate270".into());
        c.save_to(&file).unwrap();
        let back = Config::load_from(&file);
        assert!(!back.auto_rotate);
        assert_eq!(back.osk_command, "onboard");
        assert_eq!(back.transform_for("left-up"), Some("rotate270"));
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
        assert_eq!(left.len(), 1);
        // Missing or invalid: the defaults.
        assert!(Config::load_from(&dir.join("absent.json")).auto_rotate);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn osk_keys_are_optional_tolerant_and_clamped() {
        let c = Config::default();
        assert_eq!(
            (
                c.osk_show.as_str(),
                c.osk_layout.as_str(),
                c.osk_height,
                c.osk_opacity
            ),
            ("tablet", "auto", 38, 100)
        );
        let c = Config::from_value(&json!({
            "osk_show": "always", "osk_layout": " fr:azerty ", "osk_height": 90, "osk_opacity": 5
        }));
        assert_eq!(c.osk_show, "always");
        assert_eq!(c.osk_layout, "fr:azerty");
        assert_eq!(c.osk_height, OSK_HEIGHT_RANGE.1);
        assert_eq!(c.osk_opacity, OSK_OPACITY_RANGE.0);
        // Wrongly typed or unknown: default values, the rest is read.
        let c = Config::from_value(&json!({
            "osk_show": "sometimes", "osk_height": "tall", "auto_rotate": false
        }));
        assert_eq!(c.osk_show, "tablet");
        assert_eq!(c.osk_height, 38);
        assert!(!c.auto_rotate);
    }

    #[test]
    fn save_keeps_unknown_keys_of_the_shared_file() {
        let dir = std::env::temp_dir().join(format!("tabletd-keep-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.json");
        std::fs::write(
            &file,
            r#"{"auto_rotate": true, "future_key": {"a": 1}, "osk_height": 50}"#,
        )
        .unwrap();
        let mut c = Config::load_from(&file);
        assert_eq!(c.osk_height, 50);
        c.auto_rotate = false;
        c.save_to(&file).unwrap();
        let v = common::config::load_value(&file);
        assert_eq!(v["future_key"]["a"], 1);
        assert_eq!(v["auto_rotate"], false);
        assert_eq!(v["osk_height"], 50);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unknown_keys_ignored() {
        let c = Config::from_value(&json!({ "wat": 1, "output": "X" }));
        assert_eq!(c.output, "X");
    }

    #[test]
    fn non_object_is_default() {
        assert_eq!(Config::from_value(&json!(null)).settle_ms, 700);
        assert_eq!(Config::from_value(&json!([1, 2])).settle_ms, 700);
    }
}
