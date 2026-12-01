//! Periodic checker, launched by the systemd timer (`cosmic-update-center-rs.timer`: `OnStartupSec=5min`,
//! `OnUnitActiveSec=6h`). **Installs nothing**: counts the updates and notifies, without re-notifying
//! while nothing changed.
//!
//! State is written to `~/.cache/cosmic-update-center-rs/state`.

use crate::notify::notify;
use crate::updates::counts;
use std::path::PathBuf;

pub fn state_file() -> PathBuf {
    common::xdg::cache_home()
        .join("cosmic-update-center-rs")
        .join("state")
}

pub fn last_counts() -> Option<(usize, usize)> {
    let raw = std::fs::read_to_string(state_file()).ok()?;
    let (a, f) = raw.trim().split_once(':')?;
    Some((a.parse().ok()?, f.parse().ok()?))
}

pub fn run() -> i32 {
    let (apt, flat) = counts();
    let total = apt + flat;
    let signature = format!("{apt}:{flat}");

    let previous = std::fs::read_to_string(state_file())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    if let Some(parent) = state_file().parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(state_file(), &signature);

    println!("APT={apt} Flatpak={flat}");
    if total == 0 || signature == previous {
        return 0;
    }

    let mut details: Vec<String> = Vec::new();
    if apt > 0 {
        details.push(format!("{apt} system package(s)"));
    }
    if flat > 0 {
        details.push(format!("{flat} application(s) Flatpak"));
    }
    notify(
        &format!("{total} update(s) available"),
        &details.join(" · "),
    );
    0
}
