//! CSS templates are written with tokens `%s1%`, `%ink%`, `%ac%`... that
//! [`render`] replaces with the colors of a [`Palette`]. GTK 4.14 has no
//! CSS variables (`var()`), hence this mechanism.

pub struct Palette {
    pub rail: &'static str,
    pub s1: &'static str,
    pub s2: &'static str,
    pub s3: &'static str,
    pub ink: &'static str,
    pub ink2: &'static str,
    pub dim: &'static str,
    /// Subdued but readable text (counters): at least 4.5:1 on the rail and
    /// the background, checked by a test.
    pub faint: &'static str,
    /// Purely decorative elements (rail bullet, empty-message icon):
    /// no text, so exempt from the text contrast rule.
    pub deco: &'static str,
    pub line: &'static str,
    pub line2: &'static str,
    pub ac: &'static str,
    pub acw: &'static str,
    pub acs: &'static str,
    pub acb: &'static str,
    /// Main window background (`""`: the GTK theme's, untouched). The
    /// "transparent" theme puts `%op%` there, replaced by the chosen opacity.
    pub bg: &'static str,
    pub dlg: &'static str,
    pub pop: &'static str,
    pub dang: &'static str,
    pub dangw: &'static str,
    pub dangb: &'static str,
    pub onac: &'static str,
    pub grad: &'static str,
    /// Local backing under text placed directly on the background (tile
    /// names, group titles): transparent everywhere except on glass, where
    /// it keeps the text readable over any window underneath.
    pub scrim: &'static str,
    pub pad: &'static str,
}

/// System theme: no color imposed, everything derives from the current text and
/// the GTK theme selection color.
const SYSTEM: Palette = Palette {
    rail: "alpha(currentColor, 0.04)",
    s1: "alpha(currentColor, 0.06)",
    s2: "alpha(currentColor, 0.09)",
    s3: "alpha(currentColor, 0.13)",
    ink: "inherit",
    ink2: "inherit",
    dim: "alpha(currentColor, 0.84)",
    faint: "alpha(currentColor, 0.78)",
    deco: "alpha(currentColor, 0.5)",
    line: "alpha(currentColor, 0.09)",
    line2: "alpha(currentColor, 0.14)",
    ac: "@theme_selected_bg_color",
    acw: "alpha(@theme_selected_bg_color, 0.2)",
    acs: "alpha(@theme_selected_bg_color, 0.32)",
    acb: "alpha(@theme_selected_bg_color, 0.6)",
    bg: "",
    dlg: "",
    pop: "",
    dang: "@error_color",
    dangw: "alpha(@error_color, 0.14)",
    dangb: "alpha(@error_color, 0.5)",
    onac: "@theme_selected_fg_color",
    grad: "none",
    scrim: "transparent",
    pad: "0",
};

/// System theme on a dark GTK theme: same tints, lightened red
/// (Adwaita's `@error_color` stays dark on a dark background).
pub const SYSTEM_DARK: Palette = Palette {
    dang: "#FF8A94",
    dangw: "rgba(255,138,148,0.16)",
    dangb: "rgba(255,138,148,0.45)",
    ..SYSTEM
};

/// Refined OLED Nebula: pure black, surfaces #0B0E14 / #11151D / #171C26,
/// 6 % lines, accent #7ACBF5.
const NEBULA: Palette = Palette {
    rail: "#030406",
    s1: "#0B0E14",
    s2: "#11151D",
    s3: "#171C26",
    ink: "#F2F4F8",
    ink2: "#DDE1E8",
    dim: "#9AA2B0",
    faint: "#8890A0",
    deco: "#555D6B",
    line: "rgba(255,255,255,0.06)",
    line2: "rgba(255,255,255,0.10)",
    ac: "#7ACBF5",
    acw: "rgba(122,203,245,0.11)",
    acs: "rgba(122,203,245,0.20)",
    acb: "rgba(122,203,245,0.45)",
    bg: "#000000",
    dlg: "#05070A",
    pop: "#0B0E14",
    dang: "#FF7A85",
    dangw: "rgba(255,122,133,0.16)",
    dangb: "rgba(255,122,133,0.40)",
    onac: "#05070A",
    grad: "linear-gradient(120deg, #7ACBF5 0%, #B78AF5 100%)",
    scrim: "transparent",
    pad: "0",
};

const DAYLIGHT: Palette = Palette {
    rail: "#EDEFF4",
    s1: "#FFFFFF",
    s2: "#EEF0F5",
    s3: "#E4E7EE",
    ink: "#0E1117",
    ink2: "#2A303B",
    dim: "#4B5362",
    faint: "#5B6370",
    deco: "#9AA1AD",
    line: "rgba(14,17,23,0.08)",
    line2: "rgba(14,17,23,0.13)",
    ac: "#1F8AC9",
    acw: "rgba(31,138,201,0.09)",
    acs: "rgba(31,138,201,0.17)",
    acb: "rgba(31,138,201,0.5)",
    bg: "#F6F7FA",
    dlg: "#F6F7FA",
    pop: "#FFFFFF",
    dang: "#B3202F",
    dangw: "rgba(179,32,47,0.10)",
    dangb: "rgba(179,32,47,0.34)",
    onac: "#04121C",
    grad: "none",
    scrim: "transparent",
    pad: "0",
};

const SLATE: Palette = Palette {
    rail: "#191920",
    s1: "#262631",
    s2: "#2c2c39",
    s3: "#363645",
    ink: "#F0F0F7",
    ink2: "#E0E0EC",
    dim: "#AAAABF",
    faint: "#9494AE",
    deco: "#6E6E85",
    line: "rgba(255,255,255,0.07)",
    line2: "rgba(255,255,255,0.11)",
    ac: "#7ACBF5",
    acw: "rgba(122,203,245,0.13)",
    acs: "rgba(122,203,245,0.22)",
    acb: "rgba(122,203,245,0.5)",
    bg: "#1f1f28",
    dlg: "#1f1f28",
    pop: "#262631",
    dang: "#FF8A94",
    dangw: "rgba(255,138,148,0.16)",
    dangb: "rgba(255,138,148,0.42)",
    onac: "#05070A",
    grad: "none",
    scrim: "transparent",
    pad: "0",
};

const MONO: Palette = Palette {
    ac: "#C8CDD6",
    acw: "rgba(255,255,255,0.10)",
    acs: "rgba(255,255,255,0.18)",
    acb: "rgba(255,255,255,0.40)",
    grad: "none",
    ..NEBULA
};

/// Glass: a dark veil of adjustable opacity over the window, and surfaces
/// that are themselves dark and semi-opaque (rail, pills, hovered tiles) rather
/// than translucent whites, which vanish on a light window.
const GLASS: Palette = Palette {
    rail: "rgba(8,8,14,0.68)",
    s1: "rgba(12,12,20,0.58)",
    s2: "rgba(12,12,20,0.72)",
    s3: "rgba(44,44,62,0.82)",
    ink: "#FFFFFF",
    ink2: "#F0F0FA",
    dim: "rgba(234,234,245,0.84)",
    faint: "rgba(234,234,245,0.88)",
    deco: "rgba(234,234,245,0.46)",
    line: "rgba(255,255,255,0.09)",
    line2: "rgba(255,255,255,0.15)",
    ac: "#7ACBF5",
    acw: "rgba(122,203,245,0.16)",
    acs: "rgba(122,203,245,0.26)",
    acb: "rgba(122,203,245,0.55)",
    bg: "rgba(20,20,28,%op%)",
    dlg: "rgba(24,24,34,0.97)",
    pop: "rgba(24,24,34,0.98)",
    dang: "#FF8A94",
    dangw: "rgba(255,138,148,0.16)",
    dangb: "rgba(255,138,148,0.42)",
    onac: "#05070A",
    grad: "none",
    scrim: "rgba(10,10,18,0.52)",
    pad: "1px 6px",
};

/// Text size: coefficient applied to the system font (the `em` units of
/// all rules refer to it, so also COSMIC's text scale).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TextSize {
    Small,
    #[default]
    Normal,
    Large,
}

impl TextSize {
    /// `config.json` keys, in the order of the dropdown.
    pub const KEYS: [&'static str; 3] = ["small", "normal", "large"];

    pub fn from_key(key: &str) -> TextSize {
        match key {
            "small" => TextSize::Small,
            "large" => TextSize::Large,
            _ => TextSize::Normal,
        }
    }

    pub fn percent(self) -> u32 {
        match self {
            TextSize::Small => 90,
            TextSize::Normal => 100,
            TextSize::Large => 118,
        }
    }
}

pub const GLASS_OPACITY_MIN: i32 = 35;
pub const GLASS_OPACITY_MAX: i32 = 97;
pub const GLASS_OPACITY_DEFAULT: i32 = 72;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub text: TextSize,
    pub opacity: i32,
    pub system_dark: bool,
}

impl Default for Look {
    fn default() -> Look {
        Look {
            text: TextSize::Normal,
            opacity: GLASS_OPACITY_DEFAULT,
            system_dark: false,
        }
    }
}

/// Template rendered with palette `p`: replaces the `%token%`s and, for the
/// system theme, removes the `/*bg*/` rules that would impose a background.
pub fn render(template: &str, p: &Palette, look: &Look) -> String {
    let op = format!(
        "{:.2}",
        look.opacity.clamp(GLASS_OPACITY_MIN, GLASS_OPACITY_MAX) as f64 / 100.0
    );
    let tokens = [
        ("%rail%", p.rail),
        ("%s1%", p.s1),
        ("%s2%", p.s2),
        ("%s3%", p.s3),
        ("%ink2%", p.ink2),
        ("%ink%", p.ink),
        ("%dim%", p.dim),
        ("%faint%", p.faint),
        ("%deco%", p.deco),
        ("%line2%", p.line2),
        ("%line%", p.line),
        ("%acw%", p.acw),
        ("%acs%", p.acs),
        ("%acb%", p.acb),
        ("%ac%", p.ac),
        ("%bg%", p.bg),
        ("%dlg%", p.dlg),
        ("%pop%", p.pop),
        ("%dangw%", p.dangw),
        ("%dangb%", p.dangb),
        ("%dang%", p.dang),
        ("%onac%", p.onac),
        ("%grad%", p.grad),
        ("%scrim%", p.scrim),
        ("%pad%", p.pad),
    ];
    let mut out = String::with_capacity(template.len() + 512);
    for line in template.lines() {
        if p.bg.is_empty() && line.contains("/*bg*/") {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    for (token, value) in tokens {
        out = out.replace(token, value);
    }
    out.replace("%op%", &op)
}

/// Renders a CSS template written with tokens `%s1%`, `%ink%`, `%ac%`... with the
/// colors of theme `name`: the system menu (`menu/style.rs`) thus reuses
/// the grid palette instead of duplicating colors.
pub fn themed(name: &str, template: &str) -> String {
    render(template, palette(name), &Look::default())
}

pub const THEME_KEYS: &[&str] = &[
    "system",
    "dark",
    "light",
    "oled",
    "oled-nebula",
    "transparent",
];

pub fn palette_key(name: &str) -> &str {
    THEME_KEYS
        .iter()
        .find(|k| **k == name)
        .copied()
        .unwrap_or("system")
}

pub fn palette(name: &str) -> &'static Palette {
    match name {
        "dark" => &SLATE,
        "light" => &DAYLIGHT,
        "oled" => &MONO,
        "oled-nebula" => &NEBULA,
        "transparent" => &GLASS,
        _ => &SYSTEM,
    }
}

/// Palette actually used for theme `name` with these settings: the
/// system theme takes its dark variant on a dark GTK theme.
pub fn resolve_palette(name: &str, look: &Look) -> &'static Palette {
    if look.system_dark && palette_key(name) == "system" {
        &SYSTEM_DARK
    } else {
        palette(name)
    }
}
