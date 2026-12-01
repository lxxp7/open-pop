//! Loading and saving the widgets configuration.

use serde_json::{Map, Value};
use std::path::PathBuf;

pub const SCHEMA_VERSION: i64 = 3;

pub const ACCENT: &str = "#7ACBF5";
pub const ACCENT2: &str = "#B78AF5";

pub const SPECTRUM: &str = "spectrum";
pub const CLOCK: &str = "clock";
pub const GAUGES: &str = "gauges";
pub const NOWPLAYING: &str = "nowplaying";
pub const WEATHER: &str = "weather";
pub const NOTES: &str = "notes";

pub const ORDER: [&str; 6] = [SPECTRUM, CLOCK, GAUGES, NOWPLAYING, WEATHER, NOTES];

pub fn config_dir() -> PathBuf {
    common::xdg::config_dir("cosmic-widgets")
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

pub fn defaults() -> Value {
    serde_json::json!({
        "_version": SCHEMA_VERSION,
        "global": {
            "layer": "bottom",
            "monitor": 0
        },
        "appearance": Value::Object(crate::theme::appearance_defaults()),
        "widgets": {
            "spectrum": {
                "enabled": true,
                "style": "bars",
                "position": "bottom-center",
                "width": 1400, "height": 220,
                "margin_x": 0, "margin_y": 60,
                "opacity": 1.0,
                "scrim_enabled": false,
                "color1": ACCENT, "color2": ACCENT2,
                "bands": 56,
                "smoothing": 0.5,
                "orientation": "auto",
                "freq_direction": "low-first",
                "bar_width_max": 24,
                "bar_gap": 2,
                "bar_radius": "top",
                "mirror": false,
                "mirror_opacity": 0.35,
                "gradient_axis": "amplitude",
                "hot_peaks": false,
                "hot_threshold": 0.85,
                "hot_color": "#FFC24D",
                "peak_mode": "none",
                "peak_opacity": 0.40,
                "peak_min_gap": 0.06,
                "peak_decay": 1.4,
                "floor_level": 0.04,
                "glow_mode": "soft",
                "glow_opacity": 0.40,
                "glow_downscale": 8,
                "vignette": 0.0,
                "edge_fade": 0.10,
                "ring_start_angle": 270,
                "ring_direction": "cw",
                "ring_inner_gap": 3,
                "wave_fill_opacity": 0.12,
                "wave_line_width": 2.0
            },
            "clock": {
                "enabled": true,
                "position": "top-right",
                "width": 460, "height": 210,
                "margin_x": 70, "margin_y": 70,
                "opacity": 1.0,
                "color1": null, "color2": null,
                "size": 92,
                "format24": true,
                "seconds": false,
                "second_style": "none",
                "show_date": true,
                "date_format": "%A %d %B",
                "date_size_ratio": 0.20,
                "date_gap_ratio": 0.08,
                "uppercase_date": false,
                "blink_colon": true
            },
            "gauges": {
                "enabled": true,
                "position": "top-left",
                "width": 440, "height": 140,
                "margin_x": 70, "margin_y": 70,
                "opacity": 1.0,
                "color1": ACCENT, "color2": ACCENT2,
                "show": ["cpu", "ram", "gpu", "net"],
                "layout": "row",
                "gauge_style": "ring",
                "ring_thickness": 0.18,
                "arc_sweep": 300,
                "warn_at": 75,
                "crit_at": 90,
                "status_colors": true,
                "show_labels": true,
                "label_case": "upper",
                "net_scale": 12,
                "show_gpu_temp": true,
                "decimals": 0
            },
            "nowplaying": {
                "enabled": true,
                "position": "bottom-left",
                "width": 440, "height": 140,
                "margin_x": 70, "margin_y": 70,
                "opacity": 1.0,
                "color1": null, "color2": null,
                "art": true,
                "art_size": 82,
                "art_radius": 10,
                "pulse": true,
                "pulse_strength": 0.5,
                "show_progress": true,
                "artist_uppercase": true,
                "state_encoding": "art-opacity"
            },
            "weather": {
                "enabled": false,
                "position": "top-center",
                "width": 360, "height": 140,
                "margin_x": 0, "margin_y": 70,
                "opacity": 1.0,
                "color1": null, "color2": null,
                "city": "Paris",
                "lat": 48.8566, "lon": 2.3522,
                "units": "celsius",
                "icon_style": "vector",
                "hero_size": 48,
                "show_minmax": true,
                "show_feels_like": false,
                "refresh_minutes": 15
            },
            "notes": {
                "enabled": false,
                "position": "middle-right",
                "width": 320, "height": 300,
                "margin_x": 70, "margin_y": 0,
                "opacity": 0.92,
                "color1": "#FFE9A8", "color2": "#3A3320",
                "text": "Click to write…",
                "size": 14,
                "editable": true,
                "title_first_line": true,
                "paper_shadow": true,
                "save_indicator": true
            }
        }
    })
}

fn merge(base: &Value, over: &Value) -> Value {
    let (Value::Object(b), Value::Object(o)) = (base, over) else {
        return over.clone();
    };
    let mut out = b.clone();
    for (k, v) in o {
        match (v, out.get(k)) {
            (Value::Object(_), Some(Value::Object(_))) => {
                let merged = merge(out.get(k).unwrap_or(&Value::Null), v);
                out.insert(k.clone(), merged);
            }
            _ => {
                out.insert(k.clone(), v.clone());
            }
        }
    }
    Value::Object(out)
}

fn migrate(data: &mut Value) {
    let Some(obj) = data.as_object_mut() else {
        return;
    };
    if obj.is_empty() {
        return;
    }
    let version = as_f64(obj.get("_version")).unwrap_or(1.0) as i64;
    if version >= SCHEMA_VERSION {
        return;
    }

    if version < 2 {
        if let Some(Value::Object(widgets)) = obj.get_mut("widgets") {
            for wcfg in widgets.values_mut() {
                let Some(w) = wcfg.as_object_mut() else {
                    continue;
                };
                let opacity = as_f64(w.get("opacity")).unwrap_or(1.0);
                if opacity < 0.85 {
                    let v = (0.45 + (1.0 - opacity) * 0.5).min(0.85);
                    let rounded = (v * 100.0).round() / 100.0;
                    w.insert(
                        "scrim_opacity".into(),
                        serde_json::Number::from_f64(rounded)
                            .map(Value::Number)
                            .unwrap_or(Value::Null),
                    );
                    w.insert("opacity".into(), serde_json::json!(1.0));
                }
                if let Some(Value::String(font)) = w.remove("font") {
                    if font != "Fira Mono" && font != "monospace" {
                        w.entry("font_text")
                            .or_insert_with(|| Value::String(font.clone()));
                        w.entry("font_display")
                            .or_insert_with(|| Value::String(font.clone()));
                    }
                }
                w.remove("cap");
                w.remove("glow");
            }
        }
    }

    if version < 3 {
        if let Some(spectrum) = obj
            .get_mut("widgets")
            .and_then(|w| w.get_mut("spectrum"))
            .and_then(|s| s.as_object_mut())
        {
            if as_f64(spectrum.get("vignette")) == Some(0.35) {
                spectrum.insert("vignette".into(), serde_json::json!(0.0));
            }
        }
    }

    obj.insert("_version".into(), serde_json::json!(SCHEMA_VERSION));
}

pub fn load() -> Value {
    let mut data = common::config::load_value(&config_path());
    if !data.is_object() {
        data = Value::Object(Map::new());
    }
    migrate(&mut data);
    let mut cfg = merge(&defaults(), &data);

    let known: Vec<String> = ORDER.iter().map(|s| s.to_string()).collect();
    if let Some(Value::Object(widgets)) = cfg.get_mut("widgets") {
        widgets.retain(|k, _| known.contains(k));
    }
    cfg
}

pub fn save(cfg: &mut Value) -> std::io::Result<()> {
    if let Some(obj) = cfg.as_object_mut() {
        obj.insert("_version".into(), serde_json::json!(SCHEMA_VERSION));
    }
    common::config::save_atomic(&config_path(), cfg)
}

pub fn as_f64(v: Option<&Value>) -> Option<f64> {
    match v {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::Bool(b)) => Some(if *b { 1.0 } else { 0.0 }),
        Some(Value::String(s)) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_carry_schema_3() {
        assert_eq!(defaults()["_version"], serde_json::json!(3));
    }

    #[test]
    fn merge_is_recursive() {
        let base = serde_json::json!({"a": {"x": 1, "y": 2}, "b": 3});
        let over = serde_json::json!({"a": {"y": 9}});
        let out = merge(&base, &over);
        assert_eq!(out["a"]["x"], serde_json::json!(1));
        assert_eq!(out["a"]["y"], serde_json::json!(9));
        assert_eq!(out["b"], serde_json::json!(3));
    }

    #[test]
    fn v3_file_is_untouched() {
        let mut data = serde_json::json!({
            "_version": 3,
            "widgets": {"spectrum": {"vignette": 0.35, "opacity": 0.5}}
        });
        let before = data.clone();
        migrate(&mut data);
        assert_eq!(data, before);
    }

    #[test]
    fn v1_migrates_opacity_and_font() {
        let mut data = serde_json::json!({
            "_version": 1,
            "widgets": {"clock": {"opacity": 0.5, "font": "Inter", "cap": 1}}
        });
        migrate(&mut data);
        let c = &data["widgets"]["clock"];
        assert_eq!(c["opacity"], serde_json::json!(1.0));
        assert_eq!(c["scrim_opacity"], serde_json::json!(0.7));
        assert_eq!(c["font_text"], serde_json::json!("Inter"));
        assert!(c.get("cap").is_none());
        assert_eq!(data["_version"], serde_json::json!(3));
    }

    #[test]
    fn v2_drops_spectrum_vignette() {
        let mut data = serde_json::json!({
            "_version": 2, "widgets": {"spectrum": {"vignette": 0.35}}
        });
        migrate(&mut data);
        assert_eq!(
            data["widgets"]["spectrum"]["vignette"],
            serde_json::json!(0.0)
        );
    }

    #[test]
    fn tolerant_numbers() {
        assert_eq!(as_f64(Some(&serde_json::json!("12"))), Some(12.0));
        assert_eq!(as_f64(Some(&serde_json::json!(12))), Some(12.0));
        assert_eq!(as_f64(Some(&serde_json::json!("auto"))), None);
    }
}
