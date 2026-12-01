//! Mode `cosmic-app-organizer --menu`: hierarchical system menu, filterable from the keyboard.
//!
//! Same binary and theme as the grid, but an **on-demand process**: it exits with
//! its window, with no daemon or resident timer. Everything except `window` and
//! `bench` is pure and tested.

pub(crate) mod bench;
pub(crate) mod exec;
mod filter;
mod icons;
mod jobs;
mod nav;
mod quick;
pub(crate) mod search;
mod smart;
mod state;
mod style;
mod tree;
mod window;

use gtk::glib;
use std::time::Instant;

/// Runs the menu; `start` is the instant `main()` was entered (timing).
pub fn run(start: Instant) -> glib::ExitCode {
    window::run(start)
}
