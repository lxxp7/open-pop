use common::process;
use std::time::Duration;

pub trait Init {
    fn is_enabled(&self, unit: &str) -> bool;
    fn is_active(&self, unit: &str) -> bool;
    fn disable_now(&self, unit: &str) -> Result<(), String>;
    fn enable_now(&self, unit: &str) -> Result<(), String>;
    fn restart(&self, unit: &str) -> Result<(), String>;
    fn daemon_reload(&self) -> Result<(), String>;
}

pub struct SystemdUser;

const TIMEOUT: Duration = Duration::from_secs(30);

fn systemctl(args: &[&str]) -> Result<(), String> {
    let mut full = vec!["--user"];
    full.extend_from_slice(args);
    match process::run("systemctl", &full, TIMEOUT) {
        Ok(o) if o.ok() => Ok(()),
        Ok(o) => Err(o.error_message()),
        Err(e) => Err(format!("systemctl: {e}")),
    }
}

impl Init for SystemdUser {
    fn is_enabled(&self, unit: &str) -> bool {
        systemctl(&["is-enabled", "--quiet", unit]).is_ok()
    }

    fn is_active(&self, unit: &str) -> bool {
        systemctl(&["is-active", "--quiet", unit]).is_ok()
    }

    fn disable_now(&self, unit: &str) -> Result<(), String> {
        systemctl(&["disable", "--now", unit])
    }

    fn enable_now(&self, unit: &str) -> Result<(), String> {
        systemctl(&["enable", "--now", unit])
    }

    fn restart(&self, unit: &str) -> Result<(), String> {
        systemctl(&["restart", unit])
    }

    fn daemon_reload(&self) -> Result<(), String> {
        systemctl(&["daemon-reload"])
    }
}
