//! Shared visual system: typography, ink ramp, legibility plate.

use serde_json::{Map, Value};

pub type Rgb = [f32; 3];

#[derive(Clone, Debug)]
pub struct RoleSpec {
    pub family: String,
    pub size: f32,
    pub weight: u16,
    pub upper: bool,
    pub tracking: f32,
}

pub const ROLES: &[(&str, f32, u16, bool, f32)] = &[
    ("display", 92.0, 300, false, -0.02),
    ("hero", 48.0, 300, false, -0.01),
    ("value", 26.0, 600, false, 0.0),
    ("title", 17.0, 600, false, 0.0),
    ("body", 14.0, 400, false, 0.0),
    ("label", 11.0, 500, true, 0.10),
    ("caption", 12.0, 400, false, 0.0),
];

pub const DISPLAY_ROLES: [&str; 2] = ["display", "hero"];

pub const STATUS_GOOD: &str = "#5BE08B";
pub const STATUS_WARNING: &str = "#FFC24D";
pub const STATUS_CRITICAL: &str = "#FF7A85";

fn role_spec(name: &str) -> (f32, u16, bool, f32) {
    for (n, s, w, u, t) in ROLES {
        if *n == name {
            return (*s, *w, *u, *t);
        }
    }
    (14.0, 400, false, 0.0)
}

pub fn appearance_defaults() -> Map<String, Value> {
    let v = serde_json::json!({
        "font_display": "Fira Sans",
        "font_text": "Fira Sans",
        "weight_display": 300,
        "weight_text": 400,
        "tabular_numbers": true,
        "ink1": "#FFFFFF",
        "ink2": "#DDE1E8",
        "ink3": "#B9BFCA",
        "accent1": "#7ACBF5",
        "accent2": "#B78AF5",
        "scrim_enabled": true,
        "scrim_color": "#0B0E14",
        "scrim_opacity": 0.68,
        "scrim_radius": 20,
        "scrim_padding": 24,
        "content_padding": 18,
        "shadow_mode": "soft",
        "ui_scale": 1.0,
        "reduce_motion": false,
        "preset": "cosmic"
    });
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

pub fn hex_rgb(value: Option<&Value>, fallback: Rgb) -> Rgb {
    let s = match value {
        Some(Value::String(s)) => s.trim().trim_start_matches('#').to_string(),
        _ => return fallback,
    };
    let s = match s.len() {
        3 => s.chars().flat_map(|c| [c, c]).collect::<String>(),
        6 => s,
        _ => return fallback,
    };
    let byte = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok();
    match (byte(0), byte(2), byte(4)) {
        (Some(r), Some(g), Some(b)) => [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0],
        _ => fallback,
    }
}

pub fn hex(s: &str) -> Rgb {
    hex_rgb(Some(&Value::String(s.to_string())), [1.0, 1.0, 1.0])
}

#[allow(dead_code)]
pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

#[derive(Clone, Debug)]
pub struct Style {
    app: Map<String, Value>,
    w: Map<String, Value>,
}

impl Style {
    pub fn new(appearance: Option<&Map<String, Value>>, wcfg: Option<&Map<String, Value>>) -> Self {
        let mut app = appearance_defaults();
        if let Some(a) = appearance {
            for (k, v) in a {
                if !v.is_null() {
                    app.insert(k.clone(), v.clone());
                }
            }
        }
        Style {
            app,
            w: wcfg.cloned().unwrap_or_default(),
        }
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        match self.w.get(key) {
            Some(v) if !v.is_null() => Some(v),
            _ => self.app.get(key),
        }
    }

    pub fn get_str(&self, key: &str, fallback: &str) -> String {
        match self.get(key) {
            Some(Value::String(s)) => s.clone(),
            _ => fallback.to_string(),
        }
    }

    pub fn get_f32(&self, key: &str, fallback: f32) -> f32 {
        crate::config::as_f64(self.get(key))
            .map(|v| v as f32)
            .unwrap_or(fallback)
    }

    pub fn get_bool(&self, key: &str, fallback: bool) -> bool {
        match self.get(key) {
            Some(Value::Bool(b)) => *b,
            _ => fallback,
        }
    }

    pub fn ink1(&self) -> Rgb {
        hex_rgb(self.get("ink1"), [1.0, 1.0, 1.0])
    }
    pub fn ink2(&self) -> Rgb {
        hex_rgb(self.get("ink2"), [1.0, 1.0, 1.0])
    }
    pub fn ink3(&self) -> Rgb {
        hex_rgb(self.get("ink3"), [1.0, 1.0, 1.0])
    }
    pub fn accent1(&self) -> Rgb {
        hex_rgb(self.get("accent1"), [1.0, 1.0, 1.0])
    }
    pub fn accent2(&self) -> Rgb {
        hex_rgb(self.get("accent2"), [1.0, 1.0, 1.0])
    }

    pub fn ink(&self, level: u8) -> Rgb {
        match level {
            2 => self.ink2(),
            3 => self.ink3(),
            _ => self.ink1(),
        }
    }

    pub fn status(&self, name: &str) -> Rgb {
        match name {
            "good" => hex(STATUS_GOOD),
            "warning" => hex(STATUS_WARNING),
            "critical" => hex(STATUS_CRITICAL),
            _ => [1.0, 1.0, 1.0],
        }
    }

    pub fn scale(&self) -> f32 {
        self.get_f32("ui_scale", 1.0).clamp(0.5, 3.0)
    }

    pub fn pad(&self) -> f32 {
        self.get_f32("scrim_padding", 24.0) * self.scale()
    }

    pub fn content_pad(&self) -> f32 {
        self.get_f32("content_padding", 18.0) * self.scale()
    }

    pub fn role(&self, name: &str, size_override: Option<f32>) -> RoleSpec {
        let (mut size, mut weight, upper, tracking) = role_spec(name);
        if let Some(s) = size_override {
            size = s;
        }
        size *= self.scale();
        let family = if DISPLAY_ROLES.contains(&name) {
            let w = self.get_f32("weight_display", weight as f32);
            if w > 0.0 {
                weight = w as u16;
            }
            self.get_str("font_display", "Fira Sans")
        } else {
            if name == "body" || name == "caption" {
                let w = self.get_f32("weight_text", weight as f32);
                if w > 0.0 {
                    weight = w as u16;
                }
            }
            self.get_str("font_text", "Fira Sans")
        };
        RoleSpec {
            family,
            size,
            weight,
            upper,
            tracking,
        }
    }

    #[allow(dead_code)]
    pub fn family_for(&self, name: &str) -> String {
        if DISPLAY_ROLES.contains(&name) {
            self.get_str("font_display", "Fira Sans")
        } else {
            self.get_str("font_text", "Fira Sans")
        }
    }
}
