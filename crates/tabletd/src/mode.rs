//! "Tablet mode" marker shared with the `pop-osk` virtual keyboard.
//!
//! The daemon writes a small file in `$XDG_RUNTIME_DIR` when the screen is
//! rotated (tablet mode) and removes it on return to `normal`. The virtual
//! keyboard checks it when a text field takes focus (setting
//! `osk_show = tablet`): no polling, a simple `stat`.

use std::path::{Path, PathBuf};

const NAME: &str = "cosmic-tablet-mode.active";

pub fn marker_path() -> PathBuf {
    marker_in(&common::xdg::runtime_dir())
}

fn marker_in(dir: &Path) -> PathBuf {
    dir.join(NAME)
}

pub fn is_active() -> bool {
    marker_path().exists()
}

/// Sets (`true`) or removes (`false`) the marker. Errors ignored: the
/// marker is only a hint.
pub fn set_active(active: bool) {
    set_active_in(&common::xdg::runtime_dir(), active);
}

fn set_active_in(dir: &Path, active: bool) {
    let p = marker_in(dir);
    if active {
        let _ = std::fs::write(&p, b"1");
    } else {
        let _ = std::fs::remove_file(&p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_follows_the_flag() {
        let dir = std::env::temp_dir().join(format!("tabletd-mode-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!marker_in(&dir).exists());
        set_active_in(&dir, true);
        assert!(marker_in(&dir).exists());
        set_active_in(&dir, true);
        set_active_in(&dir, false);
        assert!(!marker_in(&dir).exists());
        set_active_in(&dir, false);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
