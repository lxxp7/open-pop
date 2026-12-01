//! Prints the xkb_symbols name of the keymap the compositor announces to clients (wl_keyboard.keymap received as soon as the wl_keyboard is created). Read-only.
use smithay_client_toolkit::reexports::client::{
    globals::{registry_queue_init, GlobalListContents},
    protocol::{wl_keyboard, wl_registry, wl_seat},
    Connection, Dispatch, QueueHandle, WEnum,
};
use std::io::Read;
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
        _: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<wl_keyboard::WlKeyboard, ()> for S {
    fn event(
        _: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        e: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_keyboard::Event::Keymap { format, fd, size } = e {
            let _ = format as WEnum<_>;
            let mut f = std::fs::File::from(fd);
            let mut buf = vec![0u8; size as usize];
            f.read_exact(&mut buf).ok();
            let t = String::from_utf8_lossy(&buf);
            for l in t
                .lines()
                .filter(|l| l.contains("xkb_symbols") || l.contains("xkb_keymap"))
            {
                println!("{}", l.trim());
            }
            println!("({} octets)", size);
        }
    }
}
fn main() {
    let conn = Connection::connect_to_env().unwrap();
    let (g, mut q) = registry_queue_init::<S>(&conn).unwrap();
    let qh = q.handle();
    let seat: wl_seat::WlSeat = g.bind(&qh, 1..=7, ()).unwrap();
    let _kb = seat.get_keyboard(&qh, ());
    q.roundtrip(&mut S).unwrap();
    q.roundtrip(&mut S).unwrap();
}
