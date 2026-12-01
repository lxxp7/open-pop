//! Keyboard palette, consistent with `pop-tools-ui` (same tints as the organizer themes). Read-only: the `theme` key of the organizer's `config.json` (`system`, `dark`, `light`, `oled`, `oled-nebula`, `transparent`); the "system" theme follows COSMIC's light/dark mode.
//!
//! No GTK: `ui-common` is not used here, the tints are copied (reduced set: background, keys, ink, accent).

use tiny_skia::Color;

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub bg: Color,
    pub key: Color,
    pub key_special: Color,
    pub key_pressed: Color,
    pub ink: Color,
    pub dim: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub line: Color,
}

fn rgb(hex: u32) -> Color {
    Color::from_rgba8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8, 255)
}

fn rgba(hex: u32, a: f32) -> Color {
    let c = rgb(hex);
    Color::from_rgba(c.red(), c.green(), c.blue(), a).unwrap_or(c)
}

impl Theme {
    /// `opacity` (0.3-1) applies to the background and keys (keyboard opacity).
    pub fn from_key(key: &str, system_dark: bool, opacity: f32) -> Theme {
        let mut t = match key {
            "light" => Theme::light(),
            "dark" => Theme::slate(),
            "oled" => Theme::nebula(0xC8CDD6),
            "oled-nebula" => Theme::nebula(0x7ACBF5),
            "transparent" => Theme::glass(),
            _ if system_dark => Theme::nebula(0x7ACBF5),
            _ => Theme::light(),
        };
        t.apply_opacity(opacity);
        t
    }

    fn nebula(accent: u32) -> Theme {
        Theme {
            bg: rgb(0x030406),
            key: rgb(0x11151D),
            key_special: rgb(0x0B0E14),
            key_pressed: rgb(0x2A3140),
            ink: rgb(0xF2F4F8),
            dim: rgb(0x9AA2B0),
            accent: rgb(accent),
            on_accent: rgb(0x05070A),
            line: rgba(0xFFFFFF, 0.10),
        }
    }

    fn slate() -> Theme {
        Theme {
            bg: rgb(0x1F1F28),
            key: rgb(0x2C2C39),
            key_special: rgb(0x262631),
            key_pressed: rgb(0x454558),
            ink: rgb(0xF0F0F7),
            dim: rgb(0xAAAABF),
            accent: rgb(0x7ACBF5),
            on_accent: rgb(0x05070A),
            line: rgba(0xFFFFFF, 0.11),
        }
    }

    fn light() -> Theme {
        Theme {
            bg: rgb(0xE4E7EE),
            key: rgb(0xFFFFFF),
            key_special: rgb(0xD5D9E2),
            key_pressed: rgb(0xB9C0CE),
            ink: rgb(0x0E1117),
            dim: rgb(0x4B5362),
            accent: rgb(0x1F8AC9),
            on_accent: rgb(0x04121C),
            line: rgba(0x0E1117, 0.13),
        }
    }

    fn glass() -> Theme {
        Theme {
            bg: rgba(0x14141C, 0.72),
            key: rgba(0x0C0C14, 0.72),
            key_special: rgba(0x08080E, 0.68),
            key_pressed: rgba(0x2C2C3E, 0.88),
            ink: rgb(0xFFFFFF),
            dim: rgba(0xEAEAF5, 0.84),
            accent: rgb(0x7ACBF5),
            on_accent: rgb(0x05070A),
            line: rgba(0xFFFFFF, 0.15),
        }
    }

    fn apply_opacity(&mut self, opacity: f32) {
        let o = opacity.clamp(0.3, 1.0);
        for c in [&mut self.bg, &mut self.key, &mut self.key_special] {
            *c = Color::from_rgba(
                c.red(),
                c.green(),
                c.blue(),
                (c.alpha() * o).clamp(0.0, 1.0),
            )
            .unwrap_or(*c);
        }
    }

    pub fn load(opacity: f32) -> Theme {
        let org = common::config::load_value(&common::xdg::config_file(
            "cosmic-app-organizer",
            "config.json",
        ));
        let key = org
            .get("theme")
            .and_then(|v| v.as_str())
            .unwrap_or("system");
        Theme::from_key(key, cosmic_is_dark(), opacity)
    }
}

/// COSMIC dark mode (`CosmicTheme.Mode/v1/is_dark`); dark by default.
pub fn cosmic_is_dark() -> bool {
    let p = common::xdg::config_home()
        .join("cosmic")
        .join("com.system76.CosmicTheme.Mode")
        .join("v1")
        .join("is_dark");
    std::fs::read_to_string(p).map_or(true, |s| s.trim() != "false")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lum(c: Color) -> f32 {
        let lin = |v: f32| {
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(c.red()) + 0.7152 * lin(c.green()) + 0.0722 * lin(c.blue())
    }

    fn contrast(a: Color, b: Color) -> f32 {
        let (x, y) = (lum(a) + 0.05, lum(b) + 0.05);
        x.max(y) / x.min(y)
    }

    #[test]
    fn every_theme_has_readable_text_on_keys() {
        for k in [
            "system",
            "dark",
            "light",
            "oled",
            "oled-nebula",
            "transparent",
        ] {
            for dark in [true, false] {
                let t = Theme::from_key(k, dark, 1.0);
                assert!(contrast(t.ink, t.key) >= 4.5, "{k}");
                assert!(contrast(t.on_accent, t.accent) >= 4.0, "{k}");
            }
        }
    }

    #[test]
    fn unknown_key_follows_system_mode() {
        assert!(lum(Theme::from_key("zzz", true, 1.0).bg) < 0.2);
        assert!(lum(Theme::from_key("system", false, 1.0).bg) > 0.5);
    }

    #[test]
    fn opacity_scales_alpha_and_is_clamped() {
        let t = Theme::from_key("dark", true, 0.5);
        assert!((t.bg.alpha() - 0.5).abs() < 0.01);
        let t = Theme::from_key("dark", true, 0.0);
        assert!((t.bg.alpha() - 0.3).abs() < 0.01);
    }
}
