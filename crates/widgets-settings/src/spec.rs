//! What the window offers, described as data: one page per widget plus the Appearance page, with their sections, controls, bounds and choices.
//!
//! Describing the pages as data makes it possible to **check** that they stay consistent with the daemon schema: every key exists in the defaults, every default is within its range or among its choices (see the tests).

#[derive(Debug)]
pub struct Choice {
    pub id: &'static str,
    pub label: &'static str,
}

pub type Choices = &'static [Choice];

pub const POSITIONS: Choices = &[
    Choice {
        id: "top-left",
        label: "Top left",
    },
    Choice {
        id: "top-center",
        label: "Top center",
    },
    Choice {
        id: "top-right",
        label: "Top right",
    },
    Choice {
        id: "middle-left",
        label: "Middle left",
    },
    Choice {
        id: "center",
        label: "Center",
    },
    Choice {
        id: "middle-right",
        label: "Middle right",
    },
    Choice {
        id: "bottom-left",
        label: "Bottom left",
    },
    Choice {
        id: "bottom-center",
        label: "Bottom center",
    },
    Choice {
        id: "bottom-right",
        label: "Bottom right",
    },
];

const ORIENTATIONS: Choices = &[
    Choice {
        id: "auto",
        label: "Automatic (from the position)",
    },
    Choice {
        id: "up",
        label: "Upwards",
    },
    Choice {
        id: "down",
        label: "Downwards",
    },
    Choice {
        id: "left",
        label: "Leftwards",
    },
    Choice {
        id: "right",
        label: "Rightwards",
    },
];

const SPECTRUM_STYLES: Choices = &[
    Choice {
        id: "bars",
        label: "Bars",
    },
    Choice {
        id: "ring",
        label: "Ring",
    },
    Choice {
        id: "wave",
        label: "Wave",
    },
];
const GAUGE_STYLES: Choices = &[
    Choice {
        id: "ring",
        label: "Ring",
    },
    Choice {
        id: "arc",
        label: "Arc",
    },
    Choice {
        id: "bar",
        label: "Bar",
    },
];
const LAYOUTS: Choices = &[
    Choice {
        id: "row",
        label: "In a row",
    },
    Choice {
        id: "grid",
        label: "In a grid",
    },
    Choice {
        id: "column",
        label: "In a column",
    },
];
const GRADIENTS: Choices = &[
    Choice {
        id: "amplitude",
        label: "By volume (recommended)",
    },
    Choice {
        id: "frequency",
        label: "By frequency",
    },
    Choice {
        id: "both",
        label: "Frequency and volume",
    },
    Choice {
        id: "none",
        label: "None",
    },
];
const PEAKS: Choices = &[
    Choice {
        id: "none",
        label: "None (recommended)",
    },
    Choice {
        id: "ledge",
        label: "Tinted ledge",
    },
    Choice {
        id: "line",
        label: "Thin line",
    },
];
const GLOWS: Choices = &[
    Choice {
        id: "none",
        label: "None",
    },
    Choice {
        id: "soft",
        label: "Soft",
    },
    Choice {
        id: "wide",
        label: "Wide",
    },
];
const RADII: Choices = &[
    Choice {
        id: "none",
        label: "Square",
    },
    Choice {
        id: "top",
        label: "Rounded top",
    },
    Choice {
        id: "full",
        label: "Fully rounded",
    },
];
pub const SHADOWS: Choices = &[
    Choice {
        id: "none",
        label: "None",
    },
    Choice {
        id: "soft",
        label: "Soft",
    },
    Choice {
        id: "outline",
        label: "Outline",
    },
];
const SECONDS: Choices = &[
    Choice {
        id: "none",
        label: "Hidden",
    },
    Choice {
        id: "digits",
        label: "Digits",
    },
    Choice {
        id: "ring",
        label: "Ring",
    },
];
const ICONS: Choices = &[
    Choice {
        id: "vector",
        label: "Vector",
    },
    Choice {
        id: "emoji",
        label: "Emoji",
    },
    Choice {
        id: "none",
        label: "None",
    },
];
const STATES: Choices = &[
    Choice {
        id: "art-opacity",
        label: "Dimmed cover",
    },
    Choice {
        id: "badge",
        label: "Badge",
    },
    Choice {
        id: "none",
        label: "None",
    },
];
const FREQ_DIRECTIONS: Choices = &[
    Choice {
        id: "low-first",
        label: "Lows first",
    },
    Choice {
        id: "high-first",
        label: "Highs first",
    },
];
const RING_DIRECTIONS: Choices = &[
    Choice {
        id: "cw",
        label: "Clockwise",
    },
    Choice {
        id: "ccw",
        label: "Counter-clockwise",
    },
];
const UNITS: Choices = &[
    Choice {
        id: "celsius",
        label: "°C",
    },
    Choice {
        id: "fahrenheit",
        label: "°F",
    },
];
pub const LAYERS: Choices = &[
    Choice {
        id: "background",
        label: "Wallpaper (lowest)",
    },
    Choice {
        id: "bottom",
        label: "Below windows (recommended)",
    },
    Choice {
        id: "top",
        label: "Above windows",
    },
];

pub const GAUGES: Choices = &[
    Choice {
        id: "cpu",
        label: "CPU",
    },
    Choice {
        id: "ram",
        label: "RAM",
    },
    Choice {
        id: "gpu",
        label: "GPU",
    },
    Choice {
        id: "net",
        label: "Network",
    },
];

/// A color preset; `accents` is `None` for `custom`, which touches no color.
pub struct Preset {
    pub key: &'static str,
    pub label: &'static str,
    pub accents: Option<(&'static str, &'static str)>,
}

pub const PRESETS: &[Preset] = &[
    Preset {
        key: "cosmic",
        label: "COSMIC",
        accents: Some(("#7ACBF5", "#B78AF5")),
    },
    Preset {
        key: "mono",
        label: "Monochrome",
        accents: Some(("#E6E9EF", "#9AA3B2")),
    },
    Preset {
        key: "ember",
        label: "Ember",
        accents: Some(("#FFB068", "#FF7A85")),
    },
    Preset {
        key: "mint",
        label: "Mint",
        accents: Some(("#5BE08B", "#7ACBF5")),
    },
    Preset {
        key: "custom",
        label: "Custom",
        accents: None,
    },
];

#[derive(Clone, Copy, Debug)]
pub enum Kind {
    Switch,
    Spin {
        lo: f64,
        hi: f64,
        step: f64,
    },
    Scale {
        lo: f64,
        hi: f64,
        step: f64,
    },
    Choice(Choices),
    /// `inherit`: may take the global value (`null`).
    Color {
        inherit: bool,
    },
    Font {
        inherit: bool,
    },
    Text,
    GaugeSet,
    NetScale,
    City,
}

#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub key: &'static str,
    pub label: &'static str,
    pub hint: Option<&'static str>,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug)]
pub struct Section {
    pub title: &'static str,
    pub open: bool,
    pub fields: &'static [Field],
}

const fn f(key: &'static str, label: &'static str, kind: Kind) -> Field {
    Field {
        key,
        label,
        hint: None,
        kind,
    }
}

const fn h(key: &'static str, label: &'static str, hint: &'static str, kind: Kind) -> Field {
    Field {
        key,
        label,
        hint: Some(hint),
        kind,
    }
}

const fn spin(lo: f64, hi: f64, step: f64) -> Kind {
    Kind::Spin { lo, hi, step }
}

const fn scale(lo: f64, hi: f64, step: f64) -> Kind {
    Kind::Scale { lo, hi, step }
}

pub struct WidgetSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub intro: &'static str,
    pub style: Section,
    pub advanced: Option<Section>,
}

pub const WIDGETS: [WidgetSpec; 6] = [
    WidgetSpec {
        id: "spectrum",
        label: "Audio spectrum",
        intro: "Reacts to the sound coming out of the speakers. The orientation follows the position by default: anchored to the right with a frame taller than wide, the bars grow to the left.",
        style: SPECTRUM_STYLE,
        advanced: Some(SPECTRUM_ADVANCED),
    },
    WidgetSpec {
        id: "clock",
        label: "Clock",
        intro: "Large time and date on the wallpaper.",
        style: CLOCK_STYLE,
        advanced: Some(CLOCK_ADVANCED),
    },
    WidgetSpec {
        id: "gauges",
        label: "System gauges",
        intro: "CPU, RAM, NVIDIA GPU and network throughput.",
        style: GAUGES_STYLE,
        advanced: Some(GAUGES_ADVANCED),
    },
    WidgetSpec {
        id: "nowplaying",
        label: "Now playing",
        intro: "Current track via MPRIS — Spotify, browser, Deezer, local player…",
        style: NOWPLAYING_STYLE,
        advanced: Some(NOWPLAYING_ADVANCED),
    },
    WidgetSpec {
        id: "weather",
        label: "Weather",
        intro: "Queries api.open-meteo.com. Only the coordinates below are sent.",
        style: WEATHER_STYLE,
        advanced: Some(WEATHER_ADVANCED),
    },
    WidgetSpec {
        id: "notes",
        label: "Sticky note",
        intro: "The only widget that takes clicks: you can type in it. The others let the mouse through.",
        style: NOTES_STYLE,
        advanced: None,
    },
];

pub fn intro(widget: &str) -> &'static str {
    find(widget).map_or("", |w| w.intro)
}

pub fn find(widget: &str) -> Option<&'static WidgetSpec> {
    WIDGETS.iter().find(|w| w.id == widget)
}

const PLACEMENT: Section = Section {
    title: "Placement",
    open: true,
    fields: &[
        f("position", "Position", Kind::Choice(POSITIONS)),
        f("width", "Width", spin(60.0, 6000.0, 10.0)),
        f("height", "Height", spin(40.0, 3000.0, 10.0)),
        f("margin_x", "Horizontal margin", spin(0.0, 3000.0, 5.0)),
        f("margin_y", "Vertical margin", spin(0.0, 3000.0, 5.0)),
    ],
};

const READABILITY: Section = Section {
    title: "Legibility",
    open: false,
    fields: &[
        h(
            "opacity",
            "Content opacity",
            "Leave it at 1 and use the plate below: lowering the text opacity ruins the contrast.",
            scale(0.1, 1.0, 0.01),
        ),
        h(
            "scrim_enabled",
            "Background plate",
            "Translucent backing under the content, to stay legible on a light wallpaper.",
            Kind::Switch,
        ),
        f("scrim_opacity", "Plate opacity", scale(0.0, 1.0, 0.01)),
        f("scrim_radius", "Plate corner radius", spin(0.0, 40.0, 1.0)),
        f("scrim_padding", "Plate margin", spin(0.0, 48.0, 2.0)),
        h(
            "content_padding",
            "Inner padding",
            "Gap between the content and the edge of the box.",
            spin(0.0, 60.0, 2.0),
        ),
        f("shadow_mode", "Text shadow", Kind::Choice(SHADOWS)),
    ],
};

const TYPOGRAPHY: Section = Section {
    title: "Typography and colors",
    open: false,
    fields: &[
        h(
            "font_display",
            "Display font",
            "Large numbers and titles.",
            Kind::Font { inherit: true },
        ),
        f("font_text", "Text font", Kind::Font { inherit: true }),
        f("ui_scale", "Scale", scale(0.5, 3.0, 0.05)),
        f("color1", "Main color", Kind::Color { inherit: true }),
        f("color2", "Secondary color", Kind::Color { inherit: true }),
    ],
};

const SPECTRUM_STYLE: Section = Section {
    title: "Style",
    open: true,
    fields: &[
        h(
            "style",
            "Style",
            "The ring needs a square frame, try 420 × 420.",
            Kind::Choice(SPECTRUM_STYLES),
        ),
        h(
            "orientation",
            "Orientation",
            "In automatic mode, corners are decided by the width/height ratio.",
            Kind::Choice(ORIENTATIONS),
        ),
        f(
            "freq_direction",
            "Frequency order",
            Kind::Choice(FREQ_DIRECTIONS),
        ),
        f("bands", "Number of bands", spin(8.0, 160.0, 4.0)),
        h(
            "gradient_axis",
            "Gradient",
            "Position already encodes frequency: color is better spent on volume.",
            Kind::Choice(GRADIENTS),
        ),
        f("peak_mode", "Peak markers", Kind::Choice(PEAKS)),
        f("glow_mode", "Glow", Kind::Choice(GLOWS)),
        f("mirror", "Reflection (mirror)", Kind::Switch),
        h(
            "edge_fade",
            "Edge fade",
            "Fades both ends of the row instead of cutting it off sharply on the wallpaper.",
            scale(0.0, 0.45, 0.01),
        ),
        h(
            "vignette",
            "Dark base",
            "0 = the spectrum floats, with no black gradient behind it.",
            scale(0.0, 1.0, 0.01),
        ),
        f("smoothing", "Smoothing", scale(0.0, 1.0, 0.01)),
    ],
};

const SPECTRUM_ADVANCED: Section = Section {
    title: "Advanced",
    open: false,
    fields: &[
        f("bar_width_max", "Maximum bar width", spin(2.0, 48.0, 1.0)),
        f("bar_gap", "Gap between bars", spin(0.0, 12.0, 1.0)),
        f("bar_radius", "Bar shape", Kind::Choice(RADII)),
        f(
            "mirror_opacity",
            "Reflection opacity",
            scale(0.0, 1.0, 0.01),
        ),
        h(
            "floor_level",
            "Silence threshold",
            "Below it, the bar is not drawn.",
            scale(0.0, 0.2, 0.01),
        ),
        f("peak_opacity", "Peak opacity", scale(0.1, 1.0, 0.01)),
        h(
            "peak_min_gap",
            "Minimum peak gap",
            "Keeps markers from floating above quiet areas.",
            scale(0.0, 0.3, 0.01),
        ),
        h(
            "peak_decay",
            "Peak fall",
            "Per second.",
            scale(0.2, 4.0, 0.1),
        ),
        f("glow_opacity", "Glow opacity", scale(0.0, 1.0, 0.01)),
        h(
            "glow_downscale",
            "Glow grain",
            "Larger = blurrier and cheaper.",
            spin(4.0, 16.0, 1.0),
        ),
        f("hot_peaks", "Highlight peaks", Kind::Switch),
        f(
            "hot_threshold",
            "Highlight threshold",
            scale(0.5, 1.0, 0.01),
        ),
        f(
            "hot_color",
            "Highlight color",
            Kind::Color { inherit: false },
        ),
        f(
            "ring_start_angle",
            "Ring — start angle",
            spin(0.0, 360.0, 5.0),
        ),
        f(
            "ring_direction",
            "Ring — direction",
            Kind::Choice(RING_DIRECTIONS),
        ),
        f("ring_inner_gap", "Ring — inner inset", spin(0.0, 20.0, 1.0)),
        f("wave_fill_opacity", "Wave — fill", scale(0.0, 0.5, 0.01)),
        f("wave_line_width", "Wave — thickness", scale(1.0, 6.0, 0.5)),
    ],
};

const CLOCK_STYLE: Section = Section {
    title: "Style",
    open: true,
    fields: &[
        f("size", "Time size", spin(20.0, 400.0, 4.0)),
        f("format24", "24-hour format", Kind::Switch),
        f("second_style", "Seconds", Kind::Choice(SECONDS)),
        f("blink_colon", "Blinking colon", Kind::Switch),
        f("show_date", "Show the date", Kind::Switch),
        h(
            "date_format",
            "Date format",
            "%A weekday, %d day of month, %B month, %Y year.",
            Kind::Text,
        ),
        f("uppercase_date", "Uppercase date", Kind::Switch),
    ],
};

const CLOCK_ADVANCED: Section = Section {
    title: "Advanced",
    open: false,
    fields: &[
        h(
            "date_size_ratio",
            "Date size",
            "Proportion of the time size.",
            scale(0.10, 0.40, 0.01),
        ),
        f("date_gap_ratio", "Time / date gap", scale(0.0, 0.3, 0.01)),
    ],
};

const GAUGES_STYLE: Section = Section {
    title: "Style",
    open: true,
    fields: &[
        f("show", "Gauges shown", Kind::GaugeSet),
        f("gauge_style", "Shape", Kind::Choice(GAUGE_STYLES)),
        f("layout", "Layout", Kind::Choice(LAYOUTS)),
        f("show_labels", "Show labels", Kind::Switch),
        h(
            "status_colors",
            "Threshold colors",
            "Orange above the warning threshold, red above the critical one, with an outline on top of the color.",
            Kind::Switch,
        ),
    ],
};

const GAUGES_ADVANCED: Section = Section {
    title: "Advanced",
    open: false,
    fields: &[
        f("warn_at", "Warning threshold", spin(0.0, 100.0, 1.0)),
        f("crit_at", "Critical threshold", spin(0.0, 100.0, 1.0)),
        f("ring_thickness", "Ring thickness", scale(0.08, 0.40, 0.01)),
        f("arc_sweep", "Arc opening", spin(180.0, 360.0, 10.0)),
        h(
            "net_scale",
            "Network full scale",
            "In MB/s. “Auto” follows the maximum of the last 60 seconds.",
            Kind::NetScale,
        ),
        f("show_gpu_temp", "GPU temperature", Kind::Switch),
        f("decimals", "Decimals", spin(0.0, 2.0, 1.0)),
    ],
};

const NOWPLAYING_STYLE: Section = Section {
    title: "Style",
    open: true,
    fields: &[
        f("art", "Show the cover art", Kind::Switch),
        f("art_size", "Cover art size", spin(32.0, 200.0, 2.0)),
        f("show_progress", "Progress bar", Kind::Switch),
        f("pulse", "Pulse with the sound", Kind::Switch),
        f("artist_uppercase", "Uppercase artist", Kind::Switch),
        f("state_encoding", "Pause indicator", Kind::Choice(STATES)),
    ],
};

const NOWPLAYING_ADVANCED: Section = Section {
    title: "Advanced",
    open: false,
    fields: &[
        f(
            "art_radius",
            "Cover art corner radius",
            spin(0.0, 40.0, 1.0),
        ),
        f("pulse_strength", "Pulse strength", scale(0.0, 1.0, 0.01)),
    ],
};

const WEATHER_STYLE: Section = Section {
    title: "Style",
    open: true,
    fields: &[
        f("city", "City", Kind::City),
        f("units", "Unit", Kind::Choice(UNITS)),
        h(
            "icon_style",
            "Icons",
            "Emoji are color images: they ignore your color settings.",
            Kind::Choice(ICONS),
        ),
        f("hero_size", "Temperature size", spin(24.0, 96.0, 2.0)),
        f("show_minmax", "Day min / max", Kind::Switch),
        f("show_feels_like", "Feels-like temperature", Kind::Switch),
    ],
};

const WEATHER_ADVANCED: Section = Section {
    title: "Advanced",
    open: false,
    fields: &[h(
        "refresh_minutes",
        "Update interval",
        "In minutes.",
        spin(5.0, 120.0, 5.0),
    )],
};

const NOTES_STYLE: Section = Section {
    title: "Style",
    open: true,
    fields: &[
        f("size", "Text size", spin(8.0, 48.0, 1.0)),
        f("editable", "Editable", Kind::Switch),
        f("title_first_line", "First line as title", Kind::Switch),
        h(
            "paper_shadow",
            "Drop shadow",
            "The main color is the paper, the secondary one the ink.",
            Kind::Switch,
        ),
    ],
};

pub fn widget_sections(widget: &str) -> Vec<Section> {
    let mut out = vec![PLACEMENT];
    out.extend(find(widget).map(|w| w.style));
    out.push(READABILITY);
    out.push(TYPOGRAPHY);
    out.extend(find(widget).and_then(|w| w.advanced));
    out
}

pub fn appearance_sections() -> Vec<Section> {
    const TYPE: Section = Section {
        title: "Typography",
        open: true,
        fields: &[
            h(
                "font_display",
                "Display font",
                "Time, temperature: the large sizes.",
                Kind::Font { inherit: false },
            ),
            h(
                "font_text",
                "Text font",
                "Titles, labels, captions.",
                Kind::Font { inherit: false },
            ),
            f(
                "weight_display",
                "Display weight",
                spin(100.0, 900.0, 100.0),
            ),
            f("weight_text", "Text weight", spin(100.0, 900.0, 100.0)),
            h(
                "tabular_numbers",
                "Fixed-width digits",
                "Stops the clock and the percentages from jumping around.",
                Kind::Switch,
            ),
            h(
                "ui_scale",
                "Overall scale",
                "Multiplies every size at once.",
                scale(0.5, 3.0, 0.05),
            ),
        ],
    };
    const COLORS: Section = Section {
        title: "Colors",
        open: true,
        fields: &[
            h(
                "ink1",
                "Main ink",
                "Values, time, titles.",
                Kind::Color { inherit: false },
            ),
            f("ink2", "Secondary ink", Kind::Color { inherit: false }),
            h(
                "ink3",
                "Tertiary ink",
                "Labels and captions.",
                Kind::Color { inherit: false },
            ),
            f("accent1", "Main accent", Kind::Color { inherit: false }),
            h(
                "accent2",
                "Secondary accent",
                "Reserved for marks (bars, rings): too low in contrast for text.",
                Kind::Color { inherit: false },
            ),
        ],
    };
    const LEGIBILITY: Section = Section {
        title: "Legibility on the wallpaper",
        open: true,
        fields: &[
            f("scrim_enabled", "Background plate", Kind::Switch),
            h(
                "scrim_opacity",
                "Plate opacity",
                "0.62 is the minimum to stay legible on a white wallpaper.",
                scale(0.0, 1.0, 0.01),
            ),
            f("scrim_color", "Plate color", Kind::Color { inherit: false }),
            f("scrim_radius", "Corner radius", spin(0.0, 40.0, 1.0)),
            f("scrim_padding", "Plate margin", spin(0.0, 48.0, 2.0)),
            h(
                "content_padding",
                "Content inner padding",
                "Keeps icons and cover art from touching the edge.",
                spin(0.0, 60.0, 2.0),
            ),
            f("shadow_mode", "Text shadow", Kind::Choice(SHADOWS)),
            h(
                "reduce_motion",
                "Reduce animations",
                "Turns off blinking and pulsing.",
                Kind::Switch,
            ),
        ],
    };
    vec![TYPE, COLORS, LEGIBILITY]
}

pub fn digits_for(step: f64) -> i32 {
    let mut d = 0;
    let mut s = step;
    while (s - s.round()).abs() > 1e-9 && d < 4 {
        s *= 10.0;
        d += 1;
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config;
    use serde_json::Value;

    fn all_fields(widget: &str) -> Vec<Field> {
        widget_sections(widget)
            .iter()
            .flat_map(|s| s.fields.iter().copied())
            .collect()
    }

    fn default_of(cfg: &Value, widget: &str, key: &str) -> Option<Value> {
        cfg["widgets"][widget]
            .get(key)
            .or_else(|| cfg["appearance"].get(key))
            .cloned()
    }

    fn check(field: &Field, default: &Value, context: &str) {
        match field.kind {
            Kind::Choice(choices) => {
                let d = default.as_str().unwrap_or("");
                assert!(
                    choices.iter().any(|c| c.id == d),
                    "{context}: default {d:?} missing from the choices"
                );
            }
            Kind::Spin { lo, hi, step } | Kind::Scale { lo, hi, step } => {
                let v = config::as_f64(Some(default)).unwrap_or(f64::NAN);
                assert!(
                    (lo..=hi).contains(&v),
                    "{context}: default {v} outside {lo}..{hi}"
                );
                assert!(step > 0.0 && lo < hi, "{context}: bornes");
            }
            Kind::Switch => assert!(default.is_boolean(), "{context}: {default}"),
            Kind::Color { .. } => {
                assert!(
                    default.is_null()
                        || pop_tools_ui::widgets::parse_hex(default.as_str().unwrap_or("-"))
                            .is_some(),
                    "{context}: couleur {default}"
                );
            }
            Kind::Font { .. } | Kind::Text => {
                assert!(default.is_string() || default.is_null(), "{context}");
            }
            Kind::GaugeSet => assert!(default.is_array(), "{context}"),
            Kind::NetScale => assert!(
                default.is_number() || default.as_str() == Some("auto"),
                "{context}"
            ),
            Kind::City => assert!(default.is_string(), "{context}"),
        }
    }

    #[test]
    fn every_widget_field_exists_in_the_daemon_defaults_and_is_in_range() {
        let cfg = config::defaults();
        for WidgetSpec { id: widget, .. } in WIDGETS {
            for field in all_fields(widget) {
                let ctx = format!("{widget}.{}", field.key);
                let default = default_of(&cfg, widget, field.key)
                    .unwrap_or_else(|| panic!("{ctx} : key unknown to the daemon"));
                check(&field, &default, &ctx);
            }
        }
    }

    #[test]
    fn every_appearance_field_exists_in_the_daemon_defaults_and_is_in_range() {
        let cfg = config::defaults();
        for section in appearance_sections() {
            for field in section.fields {
                let ctx = format!("appearance.{}", field.key);
                let default = cfg["appearance"]
                    .get(field.key)
                    .unwrap_or_else(|| panic!("{ctx} : key unknown to the daemon"));
                check(field, default, &ctx);
            }
        }
    }

    #[test]
    fn widget_list_matches_the_daemon_order() {
        let names: Vec<&str> = WIDGETS.iter().map(|w| w.id).collect();
        assert_eq!(names, config::ORDER);
    }

    #[test]
    fn no_key_is_offered_twice_on_a_page() {
        for WidgetSpec { id: widget, .. } in WIDGETS {
            let mut keys: Vec<&str> = all_fields(widget).iter().map(|f| f.key).collect();
            keys.sort_unstable();
            let n = keys.len();
            keys.dedup();
            assert_eq!(n, keys.len(), "{widget}");
        }
    }

    #[test]
    fn every_widget_page_has_placement_style_and_the_shared_sections() {
        for WidgetSpec { id: widget, .. } in WIDGETS {
            let titles: Vec<&str> = widget_sections(widget).iter().map(|s| s.title).collect();
            assert_eq!(&titles[..2], ["Placement", "Style"], "{widget}");
            assert!(titles.contains(&"Legibility") && titles.contains(&"Typography and colors"));
        }
        assert!(!widget_sections("notes")
            .iter()
            .any(|s| s.title == "Advanced"));
        assert!(widget_sections("spectrum")
            .iter()
            .any(|s| s.title == "Advanced"));
    }

    #[test]
    fn presets_match_the_theme_defaults() {
        let cosmic = PRESETS
            .iter()
            .find(|p| p.key == "cosmic")
            .unwrap()
            .accents
            .unwrap();
        let d = widgets_core::theme::appearance_defaults();
        assert_eq!(d["accent1"].as_str(), Some(cosmic.0));
        assert_eq!(d["accent2"].as_str(), Some(cosmic.1));
        for Preset {
            accents: colors, ..
        } in PRESETS
        {
            if let Some((a, b)) = colors {
                assert!(pop_tools_ui::widgets::parse_hex(a).is_some());
                assert!(pop_tools_ui::widgets::parse_hex(b).is_some());
            }
        }
    }

    #[test]
    fn digits_follow_the_step() {
        assert_eq!(digits_for(1.0), 0);
        assert_eq!(digits_for(10.0), 0);
        assert_eq!(digits_for(0.5), 1);
        assert_eq!(digits_for(0.1), 1);
        assert_eq!(digits_for(0.05), 2);
        assert_eq!(digits_for(0.01), 2);
    }

    #[test]
    fn choices_have_unique_keys() {
        let mut all: Vec<Choices> = vec![POSITIONS, LAYERS, GAUGES, SHADOWS];
        for WidgetSpec { id: widget, .. } in WIDGETS {
            for field in all_fields(widget) {
                if let Kind::Choice(c) = field.kind {
                    all.push(c);
                }
            }
        }
        for choices in all {
            let mut keys: Vec<&str> = choices.iter().map(|c| c.id).collect();
            keys.sort_unstable();
            let n = keys.len();
            keys.dedup();
            assert_eq!(n, keys.len());
        }
    }
}
