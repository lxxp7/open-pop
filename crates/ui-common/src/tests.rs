use crate::css::{build_css, AppLayer};
use crate::palette::{
    palette, Look, TextSize, GLASS_OPACITY_DEFAULT, GLASS_OPACITY_MAX, GLASS_OPACITY_MIN,
    THEME_KEYS,
};
use crate::testkit::{check, contrast, extras_cases, palette_for, scenes, surface_cases, Rgba};

fn generic(name: &str, look: &Look) -> String {
    build_css(name, look, &AppLayer::NONE)
}

fn with_window(name: &str, look: &Look) -> String {
    let layer = AppLayer {
        window_class: "organizer-window",
        ..AppLayer::NONE
    };
    build_css(name, look, &layer)
}

#[test]
fn no_placeholder_survives_rendering() {
    for key in THEME_KEYS {
        let css = with_window(key, &Look::default());
        // A forgotten `%token%` in the `render` table would end up as invalid CSS.
        let stray = css.split('%').skip(1).step_by(2).any(|inner| {
            inner.starts_with(|c: char| c.is_ascii_lowercase())
                && inner.chars().all(|c| c.is_ascii_alphanumeric())
        });
        assert!(!stray, "unreplaced token in the CSS of {key}");
        assert!(!css.contains("/*bg*/") || *key != "system", "{key}");
    }
}

#[test]
fn system_theme_imposes_no_background() {
    let css = with_window("system", &Look::default());
    assert!(!css.contains("/*bg*/"));
    assert!(!css.contains("window.organizer-window {"));
    let block = &css[css.find("window.organizer-dialog {").unwrap()..];
    assert!(!block.split('}').next().unwrap().contains("background"));
    assert!(css.contains("popover > contents"));
    assert!(css.contains("window.organizer-dialog button"));
}

#[test]
fn every_theme_styles_the_same_shapes() {
    for key in THEME_KEYS {
        let c = generic(key, &Look::default());
        for shape in [
            "popover > contents",
            "popover button.flat.destructive-action",
            "window.organizer-dialog button.suggested-action",
            "window.organizer-dialog button.destructive-action",
            "window.organizer-dialog entry",
            "window.organizer-dialog switch:checked",
            ".setting-card",
            "textview.output-view",
        ] {
            assert!(c.contains(shape), "{key}: {shape}");
        }
    }
}

#[test]
fn window_background_follows_the_application_class() {
    let layer = AppLayer {
        window_class: "my-app",
        ..AppLayer::NONE
    };
    let css = build_css("dark", &Look::default(), &layer);
    assert!(css.contains("window.my-app { background-color: #1f1f28;"));
    assert!(!css.contains("organizer-window"));
    assert!(!generic("dark", &Look::default()).contains("window.my-app"));
}

#[test]
fn app_templates_sit_between_window_background_and_surfaces() {
    let layer = AppLayer {
        window_class: "w",
        templates: &[".mine { color: %ink%; }\n"],
        ..AppLayer::NONE
    };
    let css = build_css("dark", &Look::default(), &layer);
    let (bg, mine, surfaces) = (
        css.find("window.w {").unwrap(),
        css.find(".mine { color: #F0F0F7; }").unwrap(),
        css.find("popover > contents").unwrap(),
    );
    assert!(bg < mine && mine < surfaces);
}

#[test]
fn text_size_only_adds_a_root_rule_when_not_normal() {
    let css = |text| {
        let look = Look {
            text,
            ..Look::default()
        };
        let layer = AppLayer {
            scaled: &|_| ".extra { }\n".to_string(),
            ..AppLayer::NONE
        };
        build_css("dark", &look, &layer)
    };
    assert!(!css(TextSize::Normal).contains("window, popover { font-size"));
    assert!(!css(TextSize::Normal).contains(".extra"));
    assert!(css(TextSize::Large).contains("window, popover { font-size: 118%; }\n.extra { }\n"));
    assert!(css(TextSize::Small).contains("window, popover { font-size: 90%; }"));
    assert_eq!(TextSize::from_key("n'importe quoi"), TextSize::Normal);
}

#[test]
fn secondary_surfaces_reach_wcag_aa() {
    let mut failures = Vec::new();
    for key in THEME_KEYS {
        for s in scenes(key) {
            let p = palette_for(key, &s);
            check(key, &s, surface_cases(p, &s), &mut failures);
        }
    }
    assert!(
        failures.is_empty(),
        "contraste < 4,5:1 :\n{}",
        failures.join("\n")
    );
}

const MIN_FOCUS_CONTRAST: f64 = 3.0;

/// Known, unfixed gap: "transparent" theme at minimum opacity on
/// a white desktop, the veil (mid gray) is too close to the accent blue
/// (1.25:1 on the window). A two-tone ring (dark outline) would
/// fix it. The test fails if the gap disappears, so that
/// this exception gets removed.
const KNOWN_FOCUS_GAP: &str = "transparent white 35% window";

/// The focus ring (`outline: 2px solid %ac%`) takes its color from the palette
/// accent token; it must stand out from the backgrounds the focusable
/// elements sit on (window, rail, hovered tile, dialogs,
/// fields, buttons).
#[test]
fn focus_ring_reaches_3_to_1_on_every_background() {
    let mut failures = Vec::new();
    for key in THEME_KEYS {
        for s in scenes(key) {
            let p = palette_for(key, &s);
            if p.ac.starts_with('@') {
                continue;
            }
            let c = |css: &str| Rgba::parse(&css.replace("%op%", "0.5"), s.current);
            let ring = c(p.ac);
            let window = s.window;
            let rail = c(p.rail).over(window);
            let (dlg, _) = if p.dlg.is_empty() {
                (s.window, s.window)
            } else {
                (c(p.dlg).over(s.backdrop), c(p.pop).over(s.backdrop))
            };
            let grounds = [
                ("window", window),
                ("rail", rail),
                ("hovered rail", c(p.s2).over(rail)),
                ("hovered tile", c(p.s1).over(window)),
                ("dialogue", dlg),
                ("champ", c(p.s1).over(dlg)),
                ("button", c(p.s2).over(dlg)),
            ];
            for (what, ground) in grounds {
                let ratio = contrast(ring.over(ground), ground);
                if ratio < MIN_FOCUS_CONTRAST {
                    failures.push(format!("{key} {} {what}", s.name));
                }
            }
        }
    }
    // The known gap must still exist (otherwise the exception is stale).
    assert!(
        failures.iter().any(|f| f == KNOWN_FOCUS_GAP),
        "the known gap is gone: remove KNOWN_FOCUS_GAP"
    );
    failures.retain(|f| f != KNOWN_FOCUS_GAP);
    assert!(
        failures.is_empty(),
        "focus ring < 3:1 :\n{}",
        failures.join("\n")
    );
}

#[test]
fn rendered_opacity_is_bounded_by_the_glass_limits_not_by_0_100() {
    let veil = |opacity| {
        with_window(
            "transparent",
            &Look {
                opacity,
                ..Look::default()
            },
        )
    };
    let (min, max) = ("rgba(20,20,28,0.35)", "rgba(20,20,28,0.97)");
    // An out-of-range value never gives a near-zero or opaque veil.
    for out_of_range in [i32::MIN, -10, 0, 34] {
        assert!(veil(out_of_range).contains(min), "{out_of_range}");
    }
    for out_of_range in [98, 100, 101, 500, i32::MAX] {
        assert!(veil(out_of_range).contains(max), "{out_of_range}");
    }
    assert!(veil(GLASS_OPACITY_MIN).contains(min));
    assert!(veil(GLASS_OPACITY_MAX).contains(max));
    assert!((GLASS_OPACITY_MIN..=GLASS_OPACITY_MAX).contains(&GLASS_OPACITY_DEFAULT));
}

#[test]
fn only_glass_has_a_label_scrim() {
    for key in THEME_KEYS {
        let p = palette(key);
        assert_eq!(p.scrim != "transparent", *key == "transparent", "{key}");
    }
}

#[test]
fn system_dark_only_changes_the_system_theme() {
    let dark = Look {
        system_dark: true,
        ..Look::default()
    };
    assert!(generic("system", &dark).contains("#FF8A94"));
    assert!(!generic("system", &Look::default()).contains("#FF8A94"));
    assert_eq!(
        generic("light", &dark),
        generic("light", &Look::default()),
        "only the system theme follows the GTK theme"
    );
}

#[test]
fn extras_are_outside_build_css_so_other_stylesheets_are_unchanged() {
    use crate::appearance::Appearance;
    use crate::css::EXTRAS;
    for key in THEME_KEYS {
        let plain = with_window(key, &Look::default());
        assert!(!plain.contains("label.chip"), "{key}");
        let app = Appearance {
            theme: key.to_string(),
            ..Appearance::default()
        };
        let sheet = app.stylesheet(false);
        assert!(
            sheet.contains("window.organizer-dialog label.chip.accent"),
            "{key}"
        );
        assert!(sheet.contains("entry text selection"), "{key}");
        // Full render: the original template keeps its tokens, not the stylesheet.
        assert!(EXTRAS.contains("%acs%"));
        let stray = sheet.split('%').skip(1).step_by(2).any(|inner| {
            inner.starts_with(|c: char| c.is_ascii_lowercase())
                && inner.chars().all(|c| c.is_ascii_alphanumeric())
        });
        assert!(!stray, "unreplaced token in the extras of {key}");
        // The system theme imposes no background: neither do the extras.
        assert!(*key != "system" || !sheet.contains("/*bg*/"), "{key}");
    }
}

#[test]
fn chips_and_selected_text_reach_wcag_aa() {
    let mut failures = Vec::new();
    for key in THEME_KEYS {
        for s in scenes(key) {
            let p = palette_for(key, &s);
            check(key, &s, extras_cases(p, &s), &mut failures);
        }
    }
    assert!(
        failures.is_empty(),
        "contraste < 4,5:1 :\n{}",
        failures.join("\n")
    );
}
