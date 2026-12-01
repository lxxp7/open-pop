//! Probe: binds input-method-v2 and virtual-keyboard-v1, listens to events
//! for a few seconds, sends NO key. Duration: argv[1] s.
#[path = "../src/proto.rs"]
mod proto;

use proto::input_method::{
    zwp_input_method_manager_v2::ZwpInputMethodManagerV2,
    zwp_input_method_v2::{self, ZwpInputMethodV2},
};
use proto::virtual_keyboard::{
    zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1,
    zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
};
use smithay_client_toolkit::reexports::client::{
    globals::{registry_queue_init, GlobalListContents},
    protocol::{wl_registry, wl_seat},
    Connection, Dispatch, QueueHandle,
};
use std::os::fd::AsFd;
use std::time::{Duration, Instant};

struct S;
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for S {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<wl_seat::WlSeat, ()> for S {
    fn event(
        _: &mut Self,
        _: &wl_seat::WlSeat,
        e: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        eprintln!("seat: {e:?}");
    }
}
impl Dispatch<ZwpInputMethodManagerV2, ()> for S {
    fn event(
        _: &mut Self,
        _: &ZwpInputMethodManagerV2,
        _: <ZwpInputMethodManagerV2 as smithay_client_toolkit::reexports::client::Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<ZwpVirtualKeyboardManagerV1, ()> for S {
    fn event(
        _: &mut Self,
        _: &ZwpVirtualKeyboardManagerV1,
        _: <ZwpVirtualKeyboardManagerV1 as smithay_client_toolkit::reexports::client::Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<ZwpVirtualKeyboardV1, ()> for S {
    fn event(
        _: &mut Self,
        _: &ZwpVirtualKeyboardV1,
        _: <ZwpVirtualKeyboardV1 as smithay_client_toolkit::reexports::client::Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<ZwpInputMethodV2, ()> for S {
    fn event(
        _: &mut Self,
        _: &ZwpInputMethodV2,
        e: zwp_input_method_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        eprintln!("input_method: {e:?}");
    }
}

fn main() {
    let secs: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(5);
    let conn = Connection::connect_to_env().unwrap();
    let (globals, mut q) = registry_queue_init::<S>(&conn).unwrap();
    let qh = q.handle();
    let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=7, ()).unwrap();
    let imm: ZwpInputMethodManagerV2 = globals.bind(&qh, 1..=1, ()).unwrap();
    let vkm: ZwpVirtualKeyboardManagerV1 = globals.bind(&qh, 1..=1, ()).unwrap();
    let im = imm.get_input_method(&seat, &qh, ());
    let vk = vkm.create_virtual_keyboard(&seat, &qh, ());
    let ctx = xkbcommon::xkb::Context::new(0);
    let km =
        xkbcommon::xkb::Keymap::new_from_names(&ctx, "evdev", "pc105", "fr", "", None, 0).unwrap();
    let s = km.get_as_string(xkbcommon::xkb::KEYMAP_FORMAT_TEXT_V1);
    let mut bytes = s.into_bytes();
    bytes.push(0);
    let fd = rustix::fs::memfd_create("km", rustix::fs::MemfdFlags::CLOEXEC).unwrap();
    rustix::io::write(&fd, &bytes).unwrap();
    vk.keymap(1, fd.as_fd(), bytes.len() as u32);
    let _ = &im;
    q.roundtrip(&mut S).unwrap();
    eprintln!(
        "OK: input method + virtual keyboard bound, keymap sent ({} bytes)",
        bytes.len()
    );
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(secs) {
        q.dispatch_pending(&mut S).unwrap();
        conn.flush().ok();
        if let Some(g) = q.prepare_read() {
            let _ = g.read();
        }
        q.dispatch_pending(&mut S).unwrap();
        std::thread::sleep(Duration::from_millis(50));
    }
    im.destroy();
    vk.destroy();
    q.roundtrip(&mut S).unwrap();
    eprintln!("clean exit");
}
