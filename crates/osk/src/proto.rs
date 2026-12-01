//! Generated Wayland bindings for `zwp_input_method_v2` and `zwp_virtual_keyboard_v1` from the descriptions in `protocols/` (`wayland-protocols-misc` is not available offline).

#![allow(dead_code, non_camel_case_types, unused_unsafe, unused_variables)]
#![allow(non_upper_case_globals, non_snake_case, unused_imports, missing_docs)]
#![allow(clippy::all)]

use smithay_client_toolkit::reexports::client as wayland_client;

macro_rules! protocol {
    ($modname:ident, $path:expr) => {
        pub mod $modname {
            use super::wayland_client;
            use wayland_client::protocol::*;

            pub mod __interfaces {
                use super::super::wayland_client;
                use wayland_client::backend as wayland_backend;
                use wayland_client::protocol::__interfaces::*;
                wayland_scanner::generate_interfaces!($path);
            }
            use self::__interfaces::*;

            wayland_scanner::generate_client_code!($path);
        }
    };
}

protocol!(input_method, "protocols/input-method-unstable-v2.xml");
protocol!(
    virtual_keyboard,
    "protocols/virtual-keyboard-unstable-v1.xml"
);
