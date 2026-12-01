//! Layout of the installed applications: **a single folder**, `~/pop-tools`.
//!
//! ```text
//! ~/pop-tools/
//!   apps/<tool key>/         binaries + launchers + VERSION marker
//!   repo/                    clone of the sources used by pop-manager
//!   backups/                 timestamped backups
//!   dev/                     the user's working copies (never touched)
//! ```
//!
//! The base can be moved with `POP_TOOLS_HOME` (absolute path). The
//! `.desktop` files, systemd `--user` units and `~/.local/bin` links stay
//! where COSMIC and systemd expect them, but point into this folder.
//!
//! This module only uses `std`: no GTK and no disk access.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Environment variable that overrides the base.
pub const ENV: &str = "POP_TOOLS_HOME";
/// Name of the default folder, under `$HOME`.
pub const DEFAULT_DIR: &str = "pop-tools";

/// `~/pop-tools` base for a given `home`; `env` is the value of
/// `POP_TOOLS_HOME` (ignored if it is not an absolute path other than `/`).
pub fn resolve(home: &Path, env: Option<&OsStr>) -> PathBuf {
    env.map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.parent().is_some())
        .unwrap_or_else(|| home.join(DEFAULT_DIR))
}

/// Tools base for the current user (`$POP_TOOLS_HOME` or `~/pop-tools`).
pub fn pop_tools_home() -> PathBuf {
    resolve(&crate::xdg::home(), std::env::var_os(ENV).as_deref())
}

pub fn apps_dir_in(base: &Path, key: &str) -> PathBuf {
    base.join("apps").join(key)
}

pub fn apps_dir(key: &str) -> PathBuf {
    apps_dir_in(&pop_tools_home(), key)
}

pub fn legacy_install_dir(name: &str) -> PathBuf {
    crate::xdg::data_dir(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_under_home() {
        assert_eq!(resolve(Path::new("/h"), None), Path::new("/h/pop-tools"));
        assert_eq!(
            apps_dir_in(Path::new("/h/pop-tools"), "organizer"),
            Path::new("/h/pop-tools/apps/organizer")
        );
    }

    #[test]
    fn env_overrides_only_when_absolute() {
        assert_eq!(
            resolve(Path::new("/h"), Some(OsStr::new("/opt/x y"))),
            Path::new("/opt/x y")
        );
        for bad in ["relatif", "/", ""] {
            assert_eq!(
                resolve(Path::new("/h"), Some(OsStr::new(bad))),
                Path::new("/h/pop-tools"),
                "{bad}"
            );
        }
    }
}
