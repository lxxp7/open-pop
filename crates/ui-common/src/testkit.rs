//! Test utilities: WCAG contrast computation and evaluation scenes (window
//! and desktop backgrounds per theme). Compiled for this crate's tests, or
//! with the `testkit` feature for applications that add their own
//! templates (the organizer grid).

use crate::palette::{
    palette, Palette, GLASS_OPACITY_DEFAULT, GLASS_OPACITY_MAX, GLASS_OPACITY_MIN, SYSTEM_DARK,
};

#[derive(Clone, Copy)]
pub struct Rgba(pub f64, pub f64, pub f64, pub f64);

impl Rgba {
    pub const fn opaque(hex: u32) -> Rgba {
        Rgba(
            ((hex >> 16) & 0xff) as f64,
            ((hex >> 8) & 0xff) as f64,
            (hex & 0xff) as f64,
            1.0,
        )
    }

    /// `#rrggbb`, `rgba(r,g,b,a)` or `alpha(currentColor, a)` (`current` =
    /// current text color, only useful for the system theme).
    pub fn parse(css: &str, current: Rgba) -> Rgba {
        let css = css.trim();
        if let Some(hex) = css.strip_prefix('#') {
            return Rgba::opaque(u32::from_str_radix(hex, 16).unwrap());
        }
        if let Some(inner) = css.strip_prefix("rgba(").and_then(|r| r.strip_suffix(')')) {
            assert!(!inner.contains('%'), "unresolved opacity: {css}");
            let n: Vec<f64> = inner
                .split(',')
                .map(|v| v.trim().parse().unwrap())
                .collect();
            return Rgba(n[0], n[1], n[2], n[3]);
        }
        if let Some(inner) = css
            .strip_prefix("alpha(currentColor,")
            .and_then(|r| r.strip_suffix(')'))
        {
            let a: f64 = inner.trim().parse().unwrap();
            return Rgba(current.0, current.1, current.2, current.3 * a);
        }
        if let Some(inner) = css
            .strip_prefix("alpha(@theme_selected_bg_color,")
            .and_then(|r| r.strip_suffix(')'))
        {
            let a: f64 = inner.trim().parse().unwrap();
            return Rgba(0x35 as f64, 0x84 as f64, 0xe4 as f64, a);
        }
        match css {
            "transparent" => return Rgba(0.0, 0.0, 0.0, 0.0),
            "inherit" => return current,
            "@theme_selected_fg_color" => return Rgba::opaque(0xffffff),
            // Adwaita's `@error_color`: red 5 on light, red 2 on dark.
            "@error_color" => {
                return if current.luminance() > 0.5 {
                    Rgba::opaque(0xff7b63)
                } else {
                    Rgba::opaque(0xc01c28)
                };
            }
            _ => {}
        }
        if let Some(inner) = css
            .strip_prefix("alpha(@error_color,")
            .and_then(|r| r.strip_suffix(')'))
        {
            let a: f64 = inner.trim().parse().unwrap();
            let base = Rgba::parse("@error_color", current);
            return Rgba(base.0, base.1, base.2, a);
        }
        panic!("color not handled by the test: {css}");
    }

    pub fn over(self, bg: Rgba) -> Rgba {
        let m = |f: f64, b: f64| f * self.3 + b * (1.0 - self.3);
        Rgba(m(self.0, bg.0), m(self.1, bg.1), m(self.2, bg.2), 1.0)
    }

    pub fn luminance(self) -> f64 {
        let lin = |c: f64| {
            let c = c / 255.0;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(self.0) + 0.7152 * lin(self.1) + 0.0722 * lin(self.2)
    }
}

/// WCAG 2.x contrast ratio of two opaque colors.
pub fn contrast(a: Rgba, b: Rgba) -> f64 {
    let (la, lb) = (a.luminance(), b.luminance());
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

#[cfg(test)]
#[test]
fn contrast_helper_matches_known_values() {
    let black = Rgba::opaque(0x000000);
    let white = Rgba::opaque(0xffffff);
    assert!((contrast(black, white) - 21.0).abs() < 1e-9);
    assert!((contrast(white, white) - 1.0).abs() < 1e-9);
    // WCAG reference value: #767676 on white ≈ 4.54:1.
    assert!((contrast(Rgba::opaque(0x767676), white) - 4.54).abs() < 0.01);
}

/// Evaluation scenario: **opaque** main window background (the
/// desktop underneath included), current text color, and the background a
/// secondary window (dialog, menu) sits on.
pub struct Scene {
    pub name: String,
    pub window: Rgba,
    pub current: Rgba,
    pub backdrop: Rgba,
}

/// Backgrounds a theme is evaluated on. The system theme imposes nothing:
/// we take Adwaita light and dark. The "transparent" theme depends on the
/// desktop behind the window (black, mid gray, **white**) and on the
/// chosen opacity (minimum, default, maximum).
pub fn scenes(key: &str) -> Vec<Scene> {
    let plain = |name: &str, window: u32, current: u32| Scene {
        name: name.to_string(),
        window: Rgba::opaque(window),
        current: Rgba::opaque(current),
        backdrop: Rgba::opaque(window),
    };
    match key {
        "dark" => vec![plain("", 0x1f1f28, 0xffffff)],
        "light" => vec![plain("", 0xF6F7FA, 0x000000)],
        "oled" | "oled-nebula" => vec![plain("", 0x000000, 0xffffff)],
        "transparent" => {
            let mut out = Vec::new();
            for opacity in [GLASS_OPACITY_MIN, GLASS_OPACITY_DEFAULT, GLASS_OPACITY_MAX] {
                for (n, hex) in [("black", 0x000000), ("gray", 0x808080), ("white", 0xffffff)] {
                    let veil = Rgba(20.0, 20.0, 28.0, opacity as f64 / 100.0);
                    out.push(Scene {
                        name: format!("{n} {opacity}%"),
                        window: veil.over(Rgba::opaque(hex)),
                        current: Rgba::opaque(0xffffff),
                        backdrop: Rgba::opaque(hex),
                    });
                }
            }
            out
        }
        _ => vec![
            plain("light", 0xfafafa, 0x323232),
            plain("dark", 0x242424, 0xffffff),
        ],
    }
}

pub const MIN_CONTRAST: f64 = 4.5;

pub type Case = (&'static str, Rgba, Vec<Rgba>);

/// Texts of the secondary surfaces: menus, tooltips, dialogs, settings,
/// command output, buttons. These windows sit on the desktop
/// (`backdrop`), not on the main window.
pub fn surface_cases(p: &Palette, s: &Scene) -> Vec<Case> {
    let c = |css: &str| Rgba::parse(&css.replace("%op%", "0.5"), s.current);
    // System theme: no imposed background, they are the GTK theme's.
    let (dlg, pop) = if p.dlg.is_empty() {
        (s.window, s.window)
    } else {
        (c(p.dlg).over(s.backdrop), c(p.pop).over(s.backdrop))
    };
    let field = c(p.s1).over(dlg);
    let btn = c(p.s2).over(dlg);
    let btn_hover = c(p.s3).over(dlg);
    let danger_btn = c(p.dangw).over(dlg);
    let danger_hover = c(p.dangb).over(dlg);
    let mut cases: Vec<Case> = vec![
        ("popover item", c(p.ink2), vec![pop]),
        ("popover item:hover", c(p.ink), vec![c(p.s2).over(pop)]),
        ("popover caption", c(p.dim), vec![pop]),
        (
            "popover destructive",
            c(p.dang),
            vec![pop, c(p.dangw).over(pop)],
        ),
        ("tooltip", c(p.ink), vec![pop]),
        ("dialog text", c(p.ink2), vec![dlg]),
        ("dialog title", c(p.ink), vec![dlg]),
        ("dialog dim-label", c(p.dim), vec![dlg]),
        ("section-title", c(p.dim), vec![dlg]),
        ("setting row", c(p.ink2), vec![field]),
        ("entry", c(p.ink), vec![field]),
        ("output view", c(p.ink2), vec![field]),
        ("button", c(p.ink), vec![btn, btn_hover]),
        ("destructive button", c(p.dang), vec![danger_btn]),
        ("destructive button:hover", c(p.ink), vec![danger_hover]),
        ("list row hover", c(p.ink2), vec![c(p.s2).over(field)]),
    ];
    if !p.bg.is_empty() {
        // Primary button: text on the accent (and on the end of the gradient).
        let mut grounds = vec![c(p.ac)];
        if p.grad != "none" {
            grounds.push(Rgba::opaque(0xB78AF5));
        }
        cases.push(("primary button", c(p.onac), grounds));
    }
    cases
}

/// Texts of the [`crate::css::EXTRAS`]: status chips (placed on
/// a card) and the selected text of an input.
pub fn extras_cases(p: &Palette, s: &Scene) -> Vec<Case> {
    let c = |css: &str| Rgba::parse(&css.replace("%op%", "0.5"), s.current);
    let dlg = if p.dlg.is_empty() {
        s.window
    } else {
        c(p.dlg).over(s.backdrop)
    };
    let card = c(p.s1).over(dlg);
    vec![
        ("chip", c(p.ink2), vec![c(p.s3).over(card)]),
        ("chip accent", c(p.ink), vec![c(p.acs).over(card)]),
        ("chip danger", c(p.ink), vec![c(p.dangb).over(card)]),
        ("selected text", c(p.ink), vec![c(p.acs).over(card)]),
    ]
}

/// Palette evaluated for a scene: the system theme takes its dark
/// variant on a dark GTK theme.
pub fn palette_for(key: &str, s: &Scene) -> &'static Palette {
    if key == "system" && s.current.luminance() > 0.5 {
        &SYSTEM_DARK
    } else {
        palette(key)
    }
}

pub fn check(key: &str, s: &Scene, cases: Vec<Case>, failures: &mut Vec<String>) {
    for (what, text, grounds) in cases {
        for ground in grounds {
            // Translucent text is composed over its background first.
            let ratio = contrast(text.over(ground), ground);
            if ratio < MIN_CONTRAST {
                failures.push(format!("{key} {} {what}: {ratio:.2}:1", s.name));
            }
        }
    }
}
