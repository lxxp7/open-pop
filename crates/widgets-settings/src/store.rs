//! Widget configuration, read and written like the `cosmic-widgets` daemon.
//!
//! The schema (`~/.config/cosmic-widgets/config.json`, `SCHEMA_VERSION = 3`) and its defaults are the daemon's: `config.rs` and `theme.rs` of the `widgets` crate are included verbatim (see `main.rs`), so there is a single schema definition.
//!
//! ## Writing
//!
//! The daemon also rewrites the file (sticky-note text, every 2 s of typing), so the [`Store`] keeps only the **modified keys**; [`Store::flush`] re-reads the file, applies those keys and writes atomically (`common::config::save_atomic`): a key this window did not touch is never overwritten.

use serde_json::Value;
use std::path::Path;

use crate::config;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Missing,
    Loaded,
    /// File present but not a JSON object: defaults apply; the original is copied to `.bak` before being replaced.
    Unreadable,
}

type KeyPath = Vec<String>;

pub struct Store {
    cfg: Value,
    dirty: Vec<(KeyPath, Value)>,
    origin: Origin,
}

fn probe(path: &Path) -> Origin {
    match std::fs::read(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Origin::Missing,
        Err(_) => Origin::Unreadable,
        Ok(bytes) => match serde_json::from_slice::<Value>(&bytes) {
            Ok(Value::Object(_)) => Origin::Loaded,
            _ => Origin::Unreadable,
        },
    }
}

fn navigate<'a>(root: &'a Value, path: &[&str]) -> Option<&'a Value> {
    path.iter().try_fold(root, |v, k| v.get(*k))
}

fn assign(root: &mut Value, path: &[String], value: Value) {
    let Some((last, parents)) = path.split_last() else {
        return;
    };
    let mut cur = root;
    for key in parents {
        if !cur.is_object() {
            *cur = Value::Object(Default::default());
        }
        let Some(obj) = cur.as_object_mut() else {
            return;
        };
        cur = obj.entry(key.clone()).or_insert(Value::Null);
    }
    if !cur.is_object() {
        *cur = Value::Object(Default::default());
    }
    if let Some(obj) = cur.as_object_mut() {
        obj.insert(last.clone(), value);
    }
}

impl Store {
    pub fn open() -> Store {
        Store {
            origin: probe(&config::config_path()),
            cfg: config::load(),
            dirty: Vec::new(),
        }
    }

    pub fn origin(&self) -> Origin {
        self.origin
    }

    #[cfg(test)]
    pub fn value(&self) -> &Value {
        &self.cfg
    }

    pub fn get(&self, path: &[&str]) -> Option<&Value> {
        navigate(&self.cfg, path)
    }

    /// Tolerant number (integer, float or numeric string), like the daemon.
    pub fn f64(&self, path: &[&str]) -> Option<f64> {
        config::as_f64(self.get(path))
    }

    pub fn bool(&self, path: &[&str]) -> bool {
        match self.get(path) {
            Some(Value::Bool(b)) => *b,
            Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
            _ => false,
        }
    }

    pub fn str(&self, path: &[&str]) -> Option<&str> {
        self.get(path).and_then(|v| v.as_str())
    }

    pub fn set(&mut self, path: &[&str], value: Value) {
        let owned: KeyPath = path.iter().map(|s| s.to_string()).collect();
        assign(&mut self.cfg, &owned, value.clone());
        self.dirty.retain(|(p, _)| p != &owned);
        self.dirty.push((owned, value));
    }

    pub fn is_dirty(&self) -> bool {
        !self.dirty.is_empty()
    }

    pub fn flush(&mut self) -> Result<(), String> {
        if self.dirty.is_empty() {
            return Ok(());
        }
        let path = config::config_path();
        if self.origin == Origin::Unreadable {
            // The original file was not configuration: set it aside before replacing it.
            let mut bak = path.clone().into_os_string();
            bak.push(".bak");
            std::fs::copy(&path, &bak).map_err(|e| e.to_string())?;
        }
        let mut fresh = config::load();
        for (p, v) in &self.dirty {
            assign(&mut fresh, p, v.clone());
        }
        config::save(&mut fresh).map_err(|e| e.to_string())?;
        self.cfg = fresh;
        self.dirty.clear();
        self.origin = Origin::Loaded;
        Ok(())
    }

    /// Resets to the original settings: the file is deleted then rewritten with the defaults.
    pub fn reset(&mut self) -> Result<(), String> {
        let path = config::config_path();
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
        self.dirty.clear();
        let mut fresh = config::load();
        config::save(&mut fresh).map_err(|e| e.to_string())?;
        self.cfg = fresh;
        self.origin = Origin::Loaded;
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::{Mutex, MutexGuard};

    /// `XDG_CONFIG_HOME` is process-global: tests that set it take turns.
    static ENV: Mutex<()> = Mutex::new(());

    pub(crate) struct Sandbox {
        _lock: MutexGuard<'static, ()>,
        _dir: tempfile::TempDir,
        pub file: std::path::PathBuf,
    }

    pub(crate) fn sandbox() -> Sandbox {
        let lock = ENV.lock().unwrap_or_else(|p| p.into_inner());
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("XDG_CONFIG_HOME", dir.path());
        let file = config::config_path();
        Sandbox {
            _lock: lock,
            _dir: dir,
            file,
        }
    }

    impl Sandbox {
        pub(crate) fn write(&self, text: &str) {
            std::fs::create_dir_all(self.file.parent().unwrap()).unwrap();
            std::fs::write(&self.file, text).unwrap();
        }
        pub(crate) fn read(&self) -> Value {
            serde_json::from_slice(&std::fs::read(&self.file).unwrap()).unwrap()
        }
    }

    const V1_FILE: &str = r##"{
  "_version": 3,
  "global": {
    "layer": "top",
    "monitor": 1,
    "monitor_key": "LG ULTRAGEAR|2560x1440+2560+0"
  },
  "appearance": {
    "font_display": "Inter",
    "font_text": "Inter",
    "weight_display": 200,
    "weight_text": 500,
    "tabular_numbers": false,
    "ink1": "#F0F0F0",
    "ink2": "#DDE1E8",
    "ink3": "#B9BFCA",
    "accent1": "#FFB068",
    "accent2": "#FF7A85",
    "scrim_enabled": true,
    "scrim_color": "#0B0E14",
    "scrim_opacity": 0.7,
    "scrim_radius": 24,
    "scrim_padding": 20,
    "content_padding": 18,
    "shadow_mode": "outline",
    "ui_scale": 1.25,
    "reduce_motion": true,
    "preset": "ember"
  },
  "widgets": {
    "spectrum": {
      "enabled": true,
      "style": "wave",
      "position": "bottom-center",
      "width": 1400,
      "height": 220,
      "margin_x": 0,
      "margin_y": 60,
      "opacity": 1.0,
      "scrim_enabled": false,
      "color1": "#7ACBF5",
      "color2": "#B78AF5",
      "bands": 64,
      "smoothing": 0.5,
      "orientation": "auto",
      "freq_direction": "low-first",
      "bar_width_max": 24,
      "bar_gap": 2,
      "bar_radius": "top",
      "mirror": true,
      "mirror_opacity": 0.35,
      "gradient_axis": "amplitude",
      "hot_peaks": false,
      "hot_threshold": 0.85,
      "hot_color": "#FFC24D",
      "peak_mode": "none",
      "peak_opacity": 0.4,
      "peak_min_gap": 0.06,
      "peak_decay": 1.4,
      "floor_level": 0.04,
      "glow_mode": "soft",
      "glow_opacity": 0.4,
      "glow_downscale": 8,
      "vignette": 0.0,
      "edge_fade": 0.1,
      "ring_start_angle": 270,
      "ring_direction": "cw",
      "ring_inner_gap": 3,
      "wave_fill_opacity": 0.12,
      "wave_line_width": 2.0
    },
    "clock": {
      "enabled": true,
      "position": "top-right",
      "width": 460,
      "height": 210,
      "margin_x": 70,
      "margin_y": 70,
      "opacity": 1.0,
      "color1": null,
      "color2": null,
      "size": 120,
      "format24": false,
      "seconds": false,
      "second_style": "digits",
      "show_date": true,
      "date_format": "%A %d %B %Y",
      "date_size_ratio": 0.2,
      "date_gap_ratio": 0.08,
      "uppercase_date": true,
      "blink_colon": true
    },
    "gauges": {
      "enabled": true,
      "position": "top-left",
      "width": 440,
      "height": 140,
      "margin_x": 70,
      "margin_y": 70,
      "opacity": 1.0,
      "color1": "#7ACBF5",
      "color2": "#B78AF5",
      "show": [
        "cpu",
        "ram"
      ],
      "layout": "grid",
      "gauge_style": "arc",
      "ring_thickness": 0.18,
      "arc_sweep": 300,
      "warn_at": 75,
      "crit_at": 90,
      "status_colors": true,
      "show_labels": true,
      "label_case": "upper",
      "net_scale": "auto",
      "show_gpu_temp": true,
      "decimals": 1
    },
    "nowplaying": {
      "enabled": false,
      "position": "bottom-left",
      "width": 440,
      "height": 140,
      "margin_x": 70,
      "margin_y": 70,
      "opacity": 1.0,
      "color1": null,
      "color2": null,
      "art": true,
      "art_size": 82,
      "art_radius": 10,
      "pulse": true,
      "pulse_strength": 0.5,
      "show_progress": true,
      "artist_uppercase": true,
      "state_encoding": "badge"
    },
    "weather": {
      "enabled": true,
      "position": "top-center",
      "width": 360,
      "height": 140,
      "margin_x": 0,
      "margin_y": 70,
      "opacity": 1.0,
      "color1": null,
      "color2": null,
      "city": "Saint-Etienne",
      "lat": 45.4397,
      "lon": 4.3872,
      "units": "celsius",
      "icon_style": "vector",
      "hero_size": 48,
      "show_minmax": true,
      "show_feels_like": false,
      "refresh_minutes": 15
    },
    "notes": {
      "enabled": true,
      "position": "middle-right",
      "width": 320,
      "height": 300,
      "margin_x": 70,
      "margin_y": 0,
      "opacity": 0.92,
      "color1": "#FFE9A8",
      "color2": "#3A3320",
      "text": "To do:\n  • write « hello »\n",
      "size": 14,
      "editable": true,
      "title_first_line": true,
      "paper_shadow": true,
      "save_indicator": true,
      "future_key": [1, 2, 3]
    }
  }
}"##;

    /// File value without the keys this program does not know.
    fn known(v: &Value) -> Value {
        let mut v = v.clone();
        v["widgets"]["notes"]
            .as_object_mut()
            .unwrap()
            .remove("future_key");
        v
    }

    #[test]
    fn a_v1_file_is_read_then_rewritten_unchanged_for_the_known_keys() {
        let sb = sandbox();
        sb.write(V1_FILE);
        let original: Value = serde_json::from_str(V1_FILE).unwrap();

        let mut store = Store::open();
        assert_eq!(store.origin(), Origin::Loaded);
        assert_eq!(known(store.value()), known(&original));
        assert_eq!(
            store.str(&["widgets", "weather", "city"]),
            Some("Saint-Etienne")
        );
        assert_eq!(store.f64(&["widgets", "gauges", "decimals"]), Some(1.0));

        store.set(&["widgets", "clock", "size"], json!(120));
        store.flush().unwrap();
        assert_eq!(sb.read(), original);

        let first = std::fs::read(&sb.file).unwrap();
        let mut again = Store::open();
        again.set(&["global", "layer"], json!("top"));
        again.flush().unwrap();
        assert_eq!(std::fs::read(&sb.file).unwrap(), first);
    }

    #[test]
    fn unknown_keys_are_kept_inside_a_known_widget() {
        let sb = sandbox();
        sb.write(V1_FILE);
        let mut store = Store::open();
        store.set(&["widgets", "notes", "size"], json!(16));
        store.flush().unwrap();
        let saved = sb.read();
        assert_eq!(saved["widgets"]["notes"]["future_key"], json!([1, 2, 3]));
        assert_eq!(saved["widgets"]["notes"]["size"], json!(16));
    }

    #[test]
    fn a_missing_file_gives_the_defaults_and_is_created_on_first_change() {
        let sb = sandbox();
        let mut store = Store::open();
        assert_eq!(store.origin(), Origin::Missing);
        assert_eq!(store.value(), &config::defaults());
        assert!(!sb.file.exists(), "opening writes nothing");
        store.flush().unwrap();
        assert!(!sb.file.exists(), "nothing to write without a change");

        store.set(&["widgets", "weather", "enabled"], json!(true));
        store.flush().unwrap();
        let mut expected = config::defaults();
        expected["widgets"]["weather"]["enabled"] = json!(true);
        assert_eq!(sb.read(), expected);
        assert_eq!(store.origin(), Origin::Loaded);
    }

    #[test]
    fn what_the_daemon_wrote_meanwhile_is_not_overwritten() {
        let sb = sandbox();
        sb.write(V1_FILE);
        let mut store = Store::open();
        store.set(&["widgets", "clock", "size"], json!(140));

        // The daemon saves the sticky-note text while the window is open.
        let mut on_disk: Value = serde_json::from_str(V1_FILE).unwrap();
        on_disk["widgets"]["notes"]["text"] = json!("written from the desktop");
        sb.write(&serde_json::to_string_pretty(&on_disk).unwrap());

        store.flush().unwrap();
        let saved = sb.read();
        assert_eq!(
            saved["widgets"]["notes"]["text"],
            json!("written from the desktop")
        );
        assert_eq!(saved["widgets"]["clock"]["size"], json!(140));
        assert_eq!(
            store.str(&["widgets", "notes", "text"]),
            Some("written from the desktop")
        );
    }

    #[test]
    fn the_last_value_of_a_key_wins() {
        let sb = sandbox();
        let mut store = Store::open();
        for size in [100, 110, 120] {
            store.set(&["widgets", "clock", "size"], json!(size));
        }
        store.flush().unwrap();
        assert_eq!(sb.read()["widgets"]["clock"]["size"], json!(120));
        assert!(!store.is_dirty());
    }

    #[test]
    fn an_unreadable_file_is_backed_up_before_being_replaced() {
        let sb = sandbox();
        sb.write("{ not json");
        let mut store = Store::open();
        assert_eq!(store.origin(), Origin::Unreadable);
        assert_eq!(store.value(), &config::defaults());
        store.set(&["global", "layer"], json!("top"));
        store.flush().unwrap();
        let bak = sb.file.with_file_name("config.json.bak");
        assert_eq!(std::fs::read_to_string(bak).unwrap(), "{ not json");
        assert_eq!(sb.read()["global"]["layer"], json!("top"));
    }

    #[test]
    fn a_json_array_is_unreadable_too() {
        let sb = sandbox();
        sb.write("[1, 2]");
        assert_eq!(Store::open().origin(), Origin::Unreadable);
    }

    #[test]
    fn an_old_schema_is_migrated_when_saved() {
        let sb = sandbox();
        sb.write(r#"{"_version": 1, "widgets": {"clock": {"opacity": 0.5, "font": "Inter"}}}"#);
        let mut store = Store::open();
        assert_eq!(store.f64(&["widgets", "clock", "opacity"]), Some(1.0));
        store.set(&["widgets", "clock", "size"], json!(90));
        store.flush().unwrap();
        let saved = sb.read();
        assert_eq!(saved["_version"], json!(3));
        assert_eq!(saved["widgets"]["clock"]["font_text"], json!("Inter"));
        assert!(saved["widgets"]["clock"].get("font").is_none());
    }

    #[test]
    fn reset_restores_the_defaults_on_disk() {
        let sb = sandbox();
        sb.write(V1_FILE);
        let mut store = Store::open();
        store.set(&["widgets", "clock", "size"], json!(500));
        store.reset().unwrap();
        assert_eq!(sb.read(), config::defaults());
        assert_eq!(store.value(), &config::defaults());
        assert!(!store.is_dirty());
    }

    #[test]
    fn typed_getters_are_tolerant() {
        let _sb = sandbox();
        let mut store = Store::open();
        store.set(&["widgets", "clock", "size"], json!("96"));
        store.set(&["widgets", "clock", "format24"], json!(1));
        assert_eq!(store.f64(&["widgets", "clock", "size"]), Some(96.0));
        assert!(store.bool(&["widgets", "clock", "format24"]));
        assert!(!store.bool(&["widgets", "clock", "absent"]));
        assert_eq!(
            store.str(&["widgets", "clock", "position"]),
            Some("top-right")
        );
    }

    #[test]
    fn assign_builds_missing_parents() {
        let mut v = json!({});
        assign(&mut v, &["a".into(), "b".into(), "c".into()], json!(1));
        assert_eq!(v, json!({"a": {"b": {"c": 1}}}));
        let mut scalar = json!({"a": 3});
        assign(&mut scalar, &["a".into(), "b".into()], json!(2));
        assert_eq!(scalar, json!({"a": {"b": 2}}));
    }
}
