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

/// Writes `idle_quit_minutes` keeping the other keys. Errors go to `stderr` without interrupting the window.
pub fn set_idle_quit_minutes(cfg: &mut Map<String, Value>, minutes: u32) {
    common::config::set_idle_quit_minutes(cfg, minutes);
    if let Err(e) = common::config::save_atomic(&config_file(), cfg) {
        eprintln!("[warn] could not back up config: {e}");
    }
}
