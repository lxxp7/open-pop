//! Organizer themes: generic style (palettes, surfaces, dialogs, text scale) comes from
//! `pop-tools-ui`; this module adds the grid. Stacked CSS providers: [`BASE_CSS`], the
//! chosen theme ([`app_css`]; [`css`] is the `--menu` window background only), then the
//! user `style.css`. Rendering must never require GL (Cairo).

use pop_tools_ui::{build_css, AppLayer};
pub use pop_tools_ui::{
    themed, Look, TextSize, BASE_CSS, GLASS_OPACITY_DEFAULT, GLASS_OPACITY_MAX, GLASS_OPACITY_MIN,
    THEME_KEYS,
};

const WINDOW_CLASS: &str = "organizer-window";

/// Typographic scale, in `em` (relative to the system font and to the
/// "Text size" setting): body = 1em (rail, pills, tile names),
/// captions = 0.85em (group titles, counters, hints), titles = 1.15em.
/// Each distinct font visible on first render cost ~4 ms (measured): the
/// body has no `font-size`, captions share a single size and a
/// single weight (600), counters use tabular figures instead of `monospace`.
const HYBRID: &str = r#"
.organizer-window headerbar { min-height: 52px; box-shadow: none; }

.organizer-window entry.search-pill {
    min-height: 38px;
    padding: 0 10px 0 14px;
    border-radius: 19px;
    background-image: none;
    background-color: %s1%;
    border: 1px solid %line2%;
    color: %ink%;
    box-shadow: none;
    transition: border-color 140ms ease, box-shadow 140ms ease;
}
.organizer-window entry.search-pill:focus-within {
    border-color: %ac%;
    box-shadow: 0 0 0 3px %acw%;
}
.organizer-window button.round-btn {
    min-width: 32px;
    min-height: 32px;
    padding: 0;
    border-radius: 999px;
    background-image: none;
    background-color: %s1%;
    border: 1px solid %line%;
    color: %dim%;
    box-shadow: none;
    transition: background-color 140ms ease, color 140ms ease;
}
.organizer-window button.round-btn:hover { background-color: %s3%; color: %ink%; }

.organizer-window scrolledwindow.rail-scroll {
    background-color: %rail%;
    border-right: 1px solid %line%;
}
.organizer-window .rail-scroll viewport { background-color: transparent; }
.rail { padding: 12px 10px; }
.rail-title {
    font-size: 0.85em;
    font-weight: 600;
    letter-spacing: 1.4px;
    color: %dim%;
    padding: 6px 10px;
}
list.rail-list {
    background-color: transparent;
    background-image: none;
    border: none;
    border-radius: 0;
    box-shadow: none;
}
list.rail-list > row.rail-item {
    min-height: 34px;
    margin: 1px 0;
    padding: 0 10px;
    border: none;
    border-radius: 12px;
    background-color: transparent;
    color: %dim%;
    transition: background-color 140ms ease, color 140ms ease;
}
list.rail-list > row.rail-item:hover { background-color: %s2%; color: %ink%; }
list.rail-list > row.rail-item:selected {
    background-color: %acw%;
    color: %ink%;
    font-weight: 600;
}
list.rail-list > row.rail-item:focus-visible { outline: 2px solid %ac%; outline-offset: -2px; }
list.rail-list > row.rail-item:drop(active) { background-color: %acs%; color: %ink%; }
.rail-dot {
    min-width: 6px;
    min-height: 6px;
    border-radius: 50%;
    background-color: %deco%;
}
list.rail-list > row.rail-item:selected .rail-dot { background-color: %ac%; }
.rail-count { font-size: 0.85em; font-weight: 600; font-feature-settings: "tnum"; color: %faint%; }
.organizer-window button.rail-add {
    min-height: 34px;
    padding: 0 10px;
    border: none;
    border-radius: 12px;
    background-image: none;
    background-color: transparent;
    box-shadow: none;
    color: %dim%;
    font-weight: 400;
    transition: background-color 140ms ease, color 140ms ease;
}
.organizer-window button.rail-add:hover { background-color: %s2%; color: %ink%; }

.chip {
    min-height: 34px;
    padding: 0 14px 0 5px;
    border-radius: 999px;
    background-color: %s1%;
    border: 1px solid %line%;
    color: %ink2%;
    transition: background-color 140ms ease, border-color 140ms ease;
}
.chip:hover { background-color: %s3%; border-color: %acb%; color: %ink%; }
.chip:focus-visible { outline: 2px solid %ac%; outline-offset: 1px; }

.tile {
    border: 1px solid transparent;
    border-radius: 16px;
    padding: 8px 2px 6px 2px;
    background-color: transparent;
    transition: background-color 140ms ease, border-color 140ms ease;
}
.tile:hover { background-color: %s1%; border-color: %line2%; }
.tile:active { background-color: %acs%; }
flowboxchild:focus-visible { outline: none; }
flowboxchild:focus-visible .tile, .tile:focus-visible {
    background-color: %acw%;
    border-color: %ac%;
}
.tile-label {
    color: %dim%;
    background-color: %scrim%;
    border-radius: 8px;
    padding: %pad%;
    transition: color 140ms ease;
}
.tile:hover .tile-label, flowboxchild:focus-visible .tile-label, .tile:focus-visible .tile-label {
    color: %ink%;
}

.empty-title { font-size: 1.15em; font-weight: 600; color: %ink%; background-color: %scrim%; border-radius: 8px; padding: %pad%; }
.empty-hint { font-size: 0.85em; color: %dim%; background-color: %scrim%; border-radius: 8px; padding: %pad%; }
.empty-state image { color: %deco%; }

.group-title {
    font-size: 0.85em;
    font-weight: 600;
    letter-spacing: 1.4px;
    color: %dim%;
    background-color: %scrim%;
    border-radius: 8px;
    padding: %pad%;
    margin: 0;
    opacity: 1;
}
.group-count { font-size: 0.85em; font-weight: 600; font-feature-settings: "tnum"; color: %faint%; }
separator.group-line { min-height: 1px; background-color: %line%; }
.organizer-window button.fold-btn,
.organizer-window menubutton.fold-btn > button {
    min-width: 26px;
    min-height: 26px;
    padding: 0;
    border: none;
    border-radius: 9px;
    background-image: none;
    background-color: transparent;
    box-shadow: none;
    color: %dim%;
    transition: background-color 140ms ease, color 140ms ease;
}
.organizer-window button.fold-btn:hover,
.organizer-window menubutton.fold-btn > button:hover { background-color: %s2%; color: %ink%; }
"#;

pub fn app_css(name: &str, look: &Look) -> String {
    build_css(
        name,
        look,
        &AppLayer {
            window_class: WINDOW_CLASS,
            templates: &[HYBRID],
            scaled: &|text| {
                // The rail grows with the text, otherwise folder names are
                // truncated.
                let rail = crate::ui::window::RAIL_WIDTH * text.percent() as i32 / 100;
                format!("scrolledwindow.rail-scroll {{ min-width: {rail}px; }}\n")
            },
        },
    )
}

const DARK: &str = r#"
        window.organizer-window,
        .organizer-window headerbar,
        .organizer-window scrolledwindow { background-color: #1f1f28; }
        .section-title { color: #c8c8e0; }
    "#;

const LIGHT: &str = r#"
        window.organizer-window,
        .organizer-window headerbar,
        .organizer-window scrolledwindow { background-color: #F6F7FA; }
        .section-title { color: #2a2a35; }
    "#;

const OLED: &str = r#"
        window.organizer-window,
        .organizer-window headerbar,
        .organizer-window scrolledwindow { background-color: #000000; }
        .section-title { color: #d0d0d0; }
    "#;
// The veil `rgba(20,20,28,0.55)` applies to the window, the title bar
// and the scrollers; scrollers that overlay another veil (the
// "Frequents" strip, `.freq-scroll`) stay transparent, otherwise the layers
// add up and the background becomes almost opaque.
const TRANSPARENT: &str = r#"
        window.organizer-window,
        .organizer-window headerbar,
        .organizer-window scrolledwindow,
        .organizer-window viewport { background-color: rgba(20,20,28,0.55); }
        .organizer-window scrolledwindow.freq-scroll,
        .organizer-window scrolledwindow.freq-scroll viewport { background-color: transparent; }
        .section-title { color: #eaeaf5; }
    "#;

// Remix of the OLED theme, matched to the desktop widgets: absolute black kept
// (pixels off), ink ramp #FFFFFF / #DDE1E8 / #B9BFCA, accents
// #7ACBF5 -> #B78AF5, raised surfaces #0B0E14 and 6 % white hairlines.
// Generic controls are not prefixed by .organizer-window:
// the CSS provider only acts on this process, so dialogs
// inherit the same style.
const OLED_NEBULA: &str = r#"
        window,
        window.organizer-window,
        .organizer-window headerbar,
        .organizer-window scrolledwindow,
        .organizer-window viewport {
            background-color: #000000;
            color: #DDE1E8;
        }
        .organizer-window headerbar {
            border-bottom: none;
            box-shadow: none;
            min-height: 52px;
        }
        headerbar windowtitle { color: #FFFFFF; font-weight: 600; }

        .section-title {
            color: #B9BFCA;
            font-size: 0.82em;
            font-weight: 700;
            letter-spacing: 1.4px;
            margin: 8px 2px 2px 2px;
        }

        button {
            background-image: none;
            background-color: #0B0E14;
            color: #DDE1E8;
            border: 1px solid rgba(255,255,255,0.08);
            border-radius: 12px;
            padding: 6px 14px;
            min-height: 30px;
            box-shadow: none;
            transition: background-color 140ms ease,
                        border-color 140ms ease,
                        color 140ms ease;
        }
        button:hover {
            background-color: #141922;
            border-color: rgba(122,203,245,0.45);
            color: #FFFFFF;
        }
        button:active, button:checked {
            background-color: rgba(122,203,245,0.20);
            border-color: rgba(122,203,245,0.60);
            color: #FFFFFF;
        }
        button:disabled {
            background-color: #05070A;
            color: rgba(185,191,202,0.40);
            border-color: rgba(255,255,255,0.04);
        }
        button.flat, headerbar button {
            background-color: transparent;
            border-color: transparent;
        }
        button.flat:hover, headerbar button:hover {
            background-color: rgba(255,255,255,0.09);
            border-color: transparent;
        }

        button.suggested-action {
            background-image: linear-gradient(120deg, #7ACBF5 0%, #B78AF5 100%);
            background-color: #7ACBF5;
            color: #05070A;
            border: 1px solid rgba(255,255,255,0.20);
            font-weight: 700;
        }
        button.suggested-action:hover {
            background-image: linear-gradient(120deg, #96D8F8 0%, #C7A2F8 100%);
            color: #05070A;
        }

        button.destructive-action {
            background-image: none;
            background-color: rgba(255,122,133,0.16);
            color: #FF7A85;
            border: 1px solid rgba(255,122,133,0.40);
            font-weight: 700;
        }
        button.destructive-action:hover {
            background-color: rgba(255,122,133,0.30);
            color: #FFFFFF;
        }

        .boxed-list, list {
            background-color: #0B0E14;
            border: 1px solid rgba(255,255,255,0.06);
            border-radius: 14px;
        }
        list > row {
            background-color: transparent;
            border-bottom: 1px solid rgba(255,255,255,0.05);
            padding: 6px 4px;
        }
        list > row:last-child { border-bottom: none; }
        list > row:hover { background-color: rgba(255,255,255,0.04); }
        list > row:selected {
            background-color: rgba(122,203,245,0.20);
            color: #FFFFFF;
        }

        entry, spinbutton {
            background-color: #0B0E14;
            color: #FFFFFF;
            border: 1px solid rgba(255,255,255,0.10);
            border-radius: 12px;
            padding: 6px 10px;
            box-shadow: none;
        }
        entry:focus-within, spinbutton:focus-within {
            border-color: #7ACBF5;
            box-shadow: 0 0 0 2px rgba(122,203,245,0.22);
        }

        dropdown > button { border-radius: 12px; }
        popover > contents {
            background-color: #0B0E14;
            border: 1px solid rgba(255,255,255,0.08);
            border-radius: 14px;
            box-shadow: 0 12px 32px rgba(0,0,0,0.85);
            padding: 6px;
        }

        switch {
            background-color: rgba(255,255,255,0.12);
            border: 1px solid rgba(255,255,255,0.08);
            border-radius: 14px;
        }
        switch:checked {
            background-color: #7ACBF5;
            border-color: #7ACBF5;
        }
        switch > slider { background-color: #FFFFFF; border-radius: 12px; }

        /* Scrollbars: leave slider sizes and borders alone. Adwaita
           builds the slider with a transparent border and a negative margin,
           and overriding them makes GTK compute a negative minimum size. */
        scrollbar { background-color: transparent; border: none; }
        scrollbar slider {
            background-color: rgba(255,255,255,0.18);
            border-radius: 8px;
        }
        scrollbar slider:hover { background-color: rgba(122,203,245,0.55); }

        .dim-label { color: #B9BFCA; }
        separator { background-color: rgba(255,255,255,0.06); }
    "#;

/// CSS of a theme (`""` for `system`; any unknown key returns
/// an empty string too): window backgrounds and generic widgets.
pub fn css(name: &str) -> &'static str {
    match name {
        "dark" => DARK,
        "light" => LIGHT,
        "oled" => OLED,
        "oled-nebula" => OLED_NEBULA,
        "transparent" => TRANSPARENT,
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pop_tools_ui::testkit::{check, palette_for, scenes, Case, Rgba, Scene};
    use pop_tools_ui::{palette, render, Palette};

    fn grid_css(name: &str) -> String {
        render(HYBRID, palette(name), &Look::default())
    }

    #[test]
    fn menu_css_is_kept_for_the_menu_window() {
        // `menu::window` charge `css()` tel quel.
        for key in THEME_KEYS {
            let c = css(key);
            if *key == "system" {
                assert!(c.is_empty());
            } else {
                assert!(!c.is_empty(), "theme {key} empty");
            }
        }
        assert!(css("inexistant").is_empty());
    }

    #[test]
    fn no_placeholder_survives_rendering() {
        for key in THEME_KEYS {
            let css = app_css(key, &Look::default());
            // A `%token%` missing from the `render` table would end up as invalid CSS.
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
        let css = app_css("system", &Look::default());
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
            let c = app_css(key, &Look::default());
            for shape in [
                "list.rail-list > row.rail-item:selected",
                ".chip:hover",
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
    fn text_size_only_adds_a_root_rule_when_not_normal() {
        let css = |text| {
            app_css(
                "dark",
                &Look {
                    text,
                    ..Look::default()
                },
            )
        };
        assert!(!css(TextSize::Normal).contains("window, popover { font-size"));
        assert!(css(TextSize::Large).contains("window, popover { font-size: 118%; }"));
        assert!(css(TextSize::Small).contains("window, popover { font-size: 90%; }"));
        assert_eq!(TextSize::from_key("n'importe quoi"), TextSize::Normal);
    }

    #[test]
    fn glass_opacity_drives_the_single_window_veil() {
        let css = |opacity| {
            app_css(
                "transparent",
                &Look {
                    opacity,
                    ..Look::default()
                },
            )
        };
        assert!(css(40).contains("rgba(20,20,28,0.40)"));
        assert!(css(90).contains("rgba(20,20,28,0.90)"));
        // The veil is single: the grid, the scroller and the title bar are
        // transparent (otherwise the layers add up).
        assert_eq!(css(72).matches("rgba(20,20,28,0.72)").count(), 1);
    }

    #[test]
    fn palettes_differ_between_light_and_dark() {
        assert!(grid_css("light").contains("#EDEFF4"));
        assert!(grid_css("oled-nebula").contains("#030406"));
        assert!(app_css("light", &Look::default()).contains("#F6F7FA"));
    }

    /// Snapshot of all generated CSS, to prove that a refactor
    /// does not change a byte: `CSS_SNAPSHOT=/path cargo test css_snapshot`,
    /// then `sha256sum` before/after. Without the variable, does nothing.
    #[test]
    fn css_snapshot() {
        let Some(path) = std::env::var_os("CSS_SNAPSHOT") else {
            return;
        };
        let all_tokens = "%rail% %s1% %s2% %s3% %ink% %ink2% %dim% %faint% %deco% %line% %line2% \
            %ac% %acw% %acs% %acb% %bg% %dlg% %pop% %dang% %dangw% %dangb% %onac% %grad% %scrim% %pad% %op%";
        let mut out = String::new();
        for key in THEME_KEYS.iter().chain(&["inconnu"]) {
            out.push_str(&format!("=== css({key})\n{}\n", css(key)));
            out.push_str(&format!("=== themed({key})\n{}\n", themed(key, all_tokens)));
            for text in [TextSize::Small, TextSize::Normal, TextSize::Large] {
                for opacity in [GLASS_OPACITY_MIN, 50, GLASS_OPACITY_DEFAULT, 97, -5, 400] {
                    for system_dark in [false, true] {
                        let look = Look {
                            text,
                            opacity,
                            system_dark,
                        };
                        out.push_str(&format!(
                            "=== app_css({key},{text:?},{opacity},{system_dark})\n{}\n",
                            app_css(key, &look)
                        ));
                    }
                }
            }
        }
        std::fs::write(path, out).unwrap();
    }

    /// **Purely decorative** elements, exempt from the text contrast check: they
    /// only use the `%deco%` token (rail dot, empty-message icon).
    /// This test checks that no text uses that token.
    const DECORATIVE: &[&str] = &[".rail-dot", ".empty-state image"];

    fn grid_cases(p: &Palette, s: &Scene) -> Vec<Case> {
        let c = |css: &str| Rgba::parse(&css.replace("%op%", "0.5"), s.current);
        let window = s.window;
        let rail = c(p.rail).over(window);
        let hovered = c(p.s2).over(rail);
        let selected = c(p.acw).over(rail);
        let tile_hover = c(p.s1).over(window);
        let scrim = |ground: Rgba| c(p.scrim).over(ground);
        vec![
            (".rail-title", c(p.dim), vec![rail]),
            (".rail-add", c(p.dim), vec![rail]),
            (".rail-count", c(p.faint), vec![rail, hovered, selected]),
            (".rail-item", c(p.dim), vec![rail]),
            (".rail-item:hover", c(p.ink), vec![hovered]),
            (".group-title", c(p.dim), vec![scrim(window)]),
            (".group-count", c(p.faint), vec![scrim(window)]),
            (
                ".tile-label",
                c(p.dim),
                vec![scrim(window), scrim(tile_hover)],
            ),
            (".empty-hint", c(p.dim), vec![scrim(window)]),
            (".empty-title", c(p.ink), vec![scrim(window)]),
            (".chip", c(p.ink2), vec![c(p.s1).over(window)]),
            (".chip:hover", c(p.ink), vec![c(p.s3).over(window)]),
            (".search-pill", c(p.ink), vec![c(p.s1).over(window)]),
        ]
    }

    #[test]
    fn grid_text_reaches_wcag_aa() {
        let mut failures = Vec::new();
        for key in THEME_KEYS {
            for s in scenes(key) {
                let p = palette_for(key, &s);
                check(key, &s, grid_cases(p, &s), &mut failures);
            }
        }
        assert!(
            failures.is_empty(),
            "contraste < 4,5:1 :\n{}",
            failures.join("\n")
        );
    }

    #[test]
    fn faint_is_not_used_for_the_add_label_and_deco_is_not_text() {
        let css = grid_css("light");
        let block = |sel: &str| {
            let start = css.find(sel).unwrap();
            css[start..].split('}').next().unwrap().to_string()
        };
        let add = block(".organizer-window button.rail-add {");
        assert!(add.contains("color: #4B5362"), "{add}");
        for sel in DECORATIVE {
            assert!(css.contains(sel), "{sel}");
        }
        for key in THEME_KEYS {
            let deco = palette(key).deco;
            for line in grid_css(key).lines().filter(|l| l.contains(deco)) {
                assert!(
                    line.contains("rail-dot")
                        || line.contains("empty-state")
                        || line.contains("background-color"),
                    "{key}: `{deco}` is used for text: {line}"
                );
            }
        }
    }
}
