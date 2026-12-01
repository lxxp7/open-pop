//! D-Bus: `com.github.poposk` service on the daemon side (Show / Hide / Toggle / Quit, `Visible` property) and client used by the command line. The bus name also serves as the single-instance lock.

use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use smithay_client_toolkit::reexports::calloop::channel::Sender;
use zbus::blocking::{Connection, Proxy};

use crate::app::Cmd;

pub const NAME: &str = "com.github.poposk";
pub const PATH: &str = "/com/github/poposk";
pub const IFACE: &str = "com.github.poposk";

struct Service {
    tx: Sender<Cmd>,
    visible: Arc<AtomicBool>,
}

#[zbus::interface(name = "com.github.poposk")]
impl Service {
    fn show(&self) {
        let _ = self.tx.send(Cmd::Show);
    }

    fn hide(&self) {
        let _ = self.tx.send(Cmd::Hide);
    }

    fn toggle(&self) {
        let _ = self.tx.send(Cmd::Toggle);
    }

    fn quit(&self) {
        let _ = self.tx.send(Cmd::Quit);
    }

    fn debug_tap(&self, label: String) {
        let _ = self.tx.send(Cmd::Tap(label));
    }

    #[zbus(property)]
    fn visible(&self) -> bool {
        self.visible.load(Ordering::SeqCst)
    }
}

/// Takes the bus name and publishes the object. Error if another instance already holds it (the daemon then exits without doing anything).
pub fn serve(tx: Sender<Cmd>, visible: Arc<AtomicBool>) -> Result<Connection, String> {
    zbus::blocking::connection::Builder::session()
        .and_then(|b| b.name(NAME))
        .and_then(|b| b.serve_at(PATH, Service { tx, visible }))
        .and_then(|b| b.build())
        .map_err(|e| format!("{e}"))
}

fn proxy(conn: &Connection) -> Result<Proxy<'_>, String> {
    Proxy::new(conn, NAME, PATH, IFACE).map_err(|e| e.to_string())
}

pub fn is_running() -> bool {
    let Ok(conn) = Connection::session() else {
        return false;
    };
    zbus::blocking::fdo::DBusProxy::new(&conn)
        .ok()
        .and_then(|p| {
            let name: zbus::names::BusName<'_> = NAME.try_into().ok()?;
            p.name_has_owner(name).ok()
        })
        .unwrap_or(false)
}

/// Launches the daemon (detached process) and waits until it holds the name.
pub fn start_daemon() -> Result<(), String> {
    if is_running() {
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Command::new(exe)
        .arg("daemon")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|e| format!("cannot launch the daemon: {e}"))?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if is_running() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    Err("the daemon did not start (see `pop-osk daemon` in a terminal)".into())
}

pub fn call(method: &str) -> Result<(), String> {
    let conn = Connection::session().map_err(|e| format!("session bus: {e}"))?;
    let p = proxy(&conn)?;
    p.call_method(method, &())
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub fn call_with(method: &str, arg: &str) -> Result<(), String> {
    let conn = Connection::session().map_err(|e| format!("session bus: {e}"))?;
    let p = proxy(&conn)?;
    p.call_method(method, &(arg,))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub fn visible() -> Option<bool> {
    if !is_running() {
        return None;
    }
    let conn = Connection::session().ok()?;
    let p = proxy(&conn).ok()?;
    p.get_property::<bool>("Visible").ok()
}
