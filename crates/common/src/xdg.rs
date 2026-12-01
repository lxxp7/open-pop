//! XDG base-directory helpers: env vars are honoured when absolute, else fall back to `$HOME`-relative defaults.

use std::path::{Path, PathBuf};

/// `$HOME`, or `/` as a last resort (should never happen in a
/// user session).
pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from("/"))
}

fn env_abs(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

pub fn config_home() -> PathBuf {
    env_abs("XDG_CONFIG_HOME").unwrap_or_else(|| home().join(".config"))
}

pub fn data_home() -> PathBuf {
    env_abs("XDG_DATA_HOME").unwrap_or_else(|| home().join(".local").join("share"))
}

pub fn cache_home() -> PathBuf {
    env_abs("XDG_CACHE_HOME").unwrap_or_else(|| home().join(".cache"))
}

/// `$XDG_RUNTIME_DIR`, or the system temporary directory by default.
///
/// Useful for single-instance locks (`flock`).
pub fn runtime_dir() -> PathBuf {
    env_abs("XDG_RUNTIME_DIR").unwrap_or_else(std::env::temp_dir)
}

pub fn config_dir(app: &str) -> PathBuf {
    config_home().join(app)
}

pub fn config_file(app: &str, name: &str) -> PathBuf {
    config_dir(app).join(name)
}

pub fn data_dir(app: &str) -> PathBuf {
    data_home().join(app)
}

pub fn applications_dir() -> PathBuf {
    data_home().join("applications")
}

pub fn systemd_user_dir() -> PathBuf {
    config_home().join("systemd").join("user")
}

/// "Displayable" version of a path: replaces the `$HOME` prefix with `~`.
pub fn tilde(path: &Path) -> String {
    let h = home();
    match path.strip_prefix(&h) {
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_file_layout() {
        // The file name and the subfolder are concatenated correctly.
        let p = config_file("cosmic-tablet-mode", "config.json");
        assert!(p.ends_with("cosmic-tablet-mode/config.json"));
    }

    #[test]
    fn tilde_shortens_home() {
        let p = home().join(".config").join("x");
        assert_eq!(tilde(&p), "~/.config/x");
    }
}
