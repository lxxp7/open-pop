//! Library of `cosmic-widgets`: config schema and theme, shared with
//! `cosmic-widgets-settings`.

// `config::defaults()` builds the whole tree through `serde_json::json!` in a
// single expression: the macro exceeds the default expansion limit.
#![recursion_limit = "512"]

pub mod config;
pub mod theme;
