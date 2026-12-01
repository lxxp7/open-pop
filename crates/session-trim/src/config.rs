//! Shared configuration: `~/.config/cosmic-resources/config.json`.
//!
//! The only key written by this tool is `idle_quit_minutes` (read by `cosmic-app-organizer` and other
//! resident tools). Any other key in the file is **preserved**: the whole JSON object is reread, one entry
//! modified, then rewritten atomically via [`common::config::save_atomic`].

use serde_json::{Map, Value};
use std::path::PathBuf;

pub const APP: &str = "cosmic-resources";

pub fn config_file() -> PathBuf {
    common::xdg::config_file(APP, "config.json")
}

/// Complete JSON object of the file, `{}` on any error (like `load_config`).
pub fn load() -> Map<String, Value> {
    match common::config::load_value(&config_file()) {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

/// Current value of `idle_quit_minutes` (0 if missing / wrongly typed).
pub fn idle_quit_minutes(cfg: &Map<String, Value>) -> u32 {
    cfg.get("idle_quit_minutes")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .min(u32::MAX as u64) as u32
}

/// Writes `idle_quit_minutes` keeping the other keys. Errors go to `stderr` without interrupting the window.
pub fn set_idle_quit_minutes(cfg: &mut Map<String, Value>, minutes: u32) {
    cfg.insert(
        "idle_quit_minutes".to_string(),
        Value::from(u64::from(minutes)),
    );
    if let Err(e) = common::config::save_atomic(&config_file(), cfg) {
        eprintln!("[warn] could not back up config: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_minutes_and_keeps_unknown_keys() {
        let mut cfg: Map<String, Value> =
            serde_json::from_str(r#"{"idle_quit_minutes": 5, "other": true}"#).unwrap();
        assert_eq!(idle_quit_minutes(&cfg), 5);
        // The update must not lose `other`.
        cfg.insert("idle_quit_minutes".into(), Value::from(10u64));
        assert_eq!(cfg.get("other"), Some(&Value::Bool(true)));
        assert_eq!(idle_quit_minutes(&cfg), 10);
    }

    #[test]
    fn missing_or_mistyped_is_zero() {
        let cfg: Map<String, Value> =
            serde_json::from_str(r#"{"idle_quit_minutes": "beaucoup"}"#).unwrap();
        assert_eq!(idle_quit_minutes(&cfg), 0);
        assert_eq!(idle_quit_minutes(&Map::new()), 0);
    }
}
