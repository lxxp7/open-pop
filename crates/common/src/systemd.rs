//! `systemctl --user` wrapper shared by every crate that drives units.

use crate::process;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(30);

/// Runs `systemctl --user <args>`; `Err` carries the command's error message.
pub fn user(args: &[&str]) -> Result<(), String> {
    let mut full = vec!["--user"];
    full.extend_from_slice(args);
    match process::run("systemctl", &full, TIMEOUT) {
        Ok(o) if o.ok() => Ok(()),
        Ok(o) => Err(o.error_message()),
        Err(e) => Err(format!("systemctl: {e}")),
    }
}
