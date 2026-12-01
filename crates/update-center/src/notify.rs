//! Desktop notification via D-Bus (`org.freedesktop.Notifications`). `notify-send` is not installed by default
//! on Pop!_OS 24.04, so `Notify` is called directly (blocking `zbus`: the checker is a `oneshot`).

use std::collections::HashMap;
use zbus::zvariant::Value;

/// Sends a notification. Returns `false` (without panicking) if the D-Bus session or the notification
/// service is unavailable.
pub fn notify(title: &str, body: &str) -> bool {
    match try_notify(title, body) {
        Ok(()) => true,
        Err(e) => {
            eprintln!("[warn] could not send notification: {e}");
            false
        }
    }
}

fn try_notify(title: &str, body: &str) -> zbus::Result<()> {
    let connection = zbus::blocking::Connection::session()?;
    let hints: HashMap<&str, Value> = HashMap::new();
    let actions: Vec<&str> = Vec::new();
    connection.call_method(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        Some("org.freedesktop.Notifications"),
        "Notify",
        // (app_name, replaces_id, app_icon, summary, body, actions, hints, expire_timeout)
        &(
            "Update Center",
            0u32,
            "software-update-available-symbolic",
            title,
            body,
            actions,
            hints,
            15_000i32,
        ),
    )?;
    Ok(())
}
