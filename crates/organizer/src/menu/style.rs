//! Stylesheet of the system menu.
//!
//! Same look as the "hybrid" grid: rounded surfaces, search pill, accent-tinted
//! selection, 140 ms transitions. The tokens `%ink%`, `%s1%`, `%ac%`... are those
//! of [`crate::theme`] (one palette per theme, rendered by
//! [`crate::theme::themed`]). Text at 12 px minimum; ink contrast on the
//! background is the one already checked for the grid. No opacity or drop
//! shadow: Cairo rendering, and no "opacity" node that the Broadway backend
//! cannot replay.

const TEMPLATE: &str = r#"
.menu-window list, .menu-window row { color: inherit; }
.menu-head { min-height: 34px; }
.organizer-window button.menu-back {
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
.organizer-window button.menu-back:hover { background-color: %s3%; color: %ink%; }
.organizer-window button.menu-back:disabled {
    background-color: transparent;
    border-color: transparent;
    color: transparent;
}
.menu-crumb { font-size: 14px; color: %ink%; }

.organizer-window entry.menu-search {
    min-height: 40px;
    padding: 0 16px;
    border-radius: 14px;
    background-image: none;
    background-color: %s1%;
    border: 1px solid %line2%;
    color: %ink%;
    box-shadow: none;
    transition: border-color 140ms ease, box-shadow 140ms ease;
}
.organizer-window entry.menu-search:focus-within {
    border-color: %ac%;
    box-shadow: 0 0 0 3px %acw%;
}

scrolledwindow, .menu-window viewport { background-color: transparent; }
list.menu-list {
    background-color: transparent;
    background-image: none;
    border: none;
    border-radius: 0;
    box-shadow: none;
}
list.menu-list > row.menu-row {
    min-height: 40px;
    margin: 1px 0;
    padding: 0 12px;
    border: none;
    border-radius: 14px;
    background-color: transparent;
    color: %ink2%;
    transition: background-color 140ms ease, color 140ms ease;
}
list.menu-list > row.menu-row:selected { background-color: %acs%; color: %ink%; }
list.menu-list > row.menu-row:focus-visible { outline: 2px solid %ac%; outline-offset: -2px; }
.menu-label { font-size: 15px; }
.menu-icon { color: %dim%; }
list.menu-list > row.menu-row:selected .menu-icon { color: %ac%; }
.menu-hint { font-size: 13px; color: %dim%; }
list.menu-list > row.menu-row:selected .menu-hint { color: %ink2%; }
.menu-chev { color: %dim%; }
.menu-key {
    font-family: monospace;
    font-size: 12px;
    min-width: 18px;
    padding: 1px 5px;
    border-radius: 7px;
    border: 1px solid %line2%;
    color: %faint%;
}
list.menu-list > row.menu-row.menu-info,
list.menu-list > row.menu-row.menu-info:hover { background-color: transparent; }
.menu-info .menu-label { color: %dim%; font-size: 14px; }

.menu-footer { font-size: 12px; color: %faint%; padding: 2px 4px; }
.menu-footer.menu-error { color: %ink%; font-weight: 600; }
"#;

pub fn css(theme: &str) -> String {
    crate::theme::themed(theme, TEMPLATE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_theme_renders_without_leftover_tokens() {
        for key in crate::theme::THEME_KEYS {
            let c = css(key);
            assert!(!c.contains('%'), "unresolved token in {key}");
            assert!(c.contains("menu-search"));
        }
    }

    #[test]
    fn text_is_never_smaller_than_twelve_pixels() {
        for line in TEMPLATE.lines().filter(|l| l.contains("font-size")) {
            let px: u32 = line
                .split("font-size:")
                .nth(1)
                .and_then(|r| r.trim().split("px").next())
                .and_then(|n| n.trim().parse().ok())
                .expect("font-size in px");
            assert!(px >= 12, "{line}");
        }
    }
}
