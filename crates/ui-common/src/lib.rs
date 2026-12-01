//! Shared GTK4 front-end of the suite: themes, CSS, settings widgets, non-modal dialogs.
//! Depends only on `gtk4` and `pop-tools-common`; `common` stays GTK-free.
//!
//! Call [`apply`] with [`Appearance::shared`] at startup (see `examples/settings_window.rs`).
//! Any window to style carries [`DIALOG_CLASS`] (set by `style_window` and `dialogs::dialog_window`).
//! Call [`prefer_software_renderer`] first thing in `main`.

pub mod appearance;
pub mod bootstrap;
pub mod css;
pub mod dialogs;
pub mod i18n;
pub mod palette;
pub mod renderer;
pub mod widgets;

#[cfg(any(test, feature = "testkit"))]
pub mod testkit;
#[cfg(test)]
mod tests;

pub use appearance::{apply, json_i32, system_prefers_dark, Appearance};
pub use bootstrap::run_single_window;
pub use css::{
    build_css, install_css, install_user_css, AppLayer, BASE_CSS, DIALOG_CLASS, EXTRAS, SURFACES,
};
pub use palette::{
    palette, palette_key, render, resolve_palette, themed, Look, Palette, TextSize,
    GLASS_OPACITY_DEFAULT, GLASS_OPACITY_MAX, GLASS_OPACITY_MIN, THEME_KEYS,
};
pub use renderer::{prefer_software_renderer, scrub_child_env, software_renderer_forced};
