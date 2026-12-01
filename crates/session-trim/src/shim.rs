//! Inert replacements in `~/.local/bin`.
//!
//! `cosmic-session` invokes its components by name, through the `PATH`, and
//! `~/.local/bin` comes before `/usr/bin` there. We drop a script of the same name
//! that **stays alive doing nothing** (`exec sleep infinity`): it cannot
//! just exit, `cosmic-session` supervises its children and would
//! restart it in a loop. Nothing is touched outside `~/.local/bin`: removing
//! the script hands control back to the real binary.

use std::path::PathBuf;
use std::time::Duration;

/// Marker at the head of the script: recognises our shims (and never deletes a binary the user placed there).
pub const SHIM_MARKER: &str = "# session-trim shim";

pub fn bin_dir() -> PathBuf {
    common::xdg::home().join(".local").join("bin")
}

/// `true` if `~/.local/bin/<name>` is one of our replacements (file whose first
/// 200 bytes contain [`SHIM_MARKER`]).
pub fn is_shimmed(name: &str) -> bool {
    let path = bin_dir().join(name);
    if !path.is_file() {
        return false;
    }
    match std::fs::read(&path) {
        Ok(bytes) => {
            let head = &bytes[..bytes.len().min(200)];
            String::from_utf8_lossy(head).contains(SHIM_MARKER)
        }
        Err(_) => false,
    }
}

fn shim_body(name: &str) -> String {
    format!(
        "#!/usr/bin/env bash\n\
         {SHIM_MARKER}\n\
         # Inert replacement for {name}, installed by the Resource Optimizer.\n\
         exec sleep infinity\n"
    )
}

/// Installs (`enabled == false` -> neutralized) or removes the replacement of `name`.
///
/// - neutralize: writes the script and makes it executable (0755);
/// - restore: deletes the script **only if it really is one of ours**.
pub fn set_shim(name: &str, neutralised: bool) -> std::io::Result<()> {
    let path = bin_dir().join(name);
    if !neutralised {
        if is_shimmed(name) {
            std::fs::remove_file(&path)?;
        }
        return Ok(());
    }
    std::fs::create_dir_all(bin_dir())?;
    std::fs::write(&path, shim_body(name))?;
    set_executable(&path)
}

#[cfg(unix)]
fn set_executable(path: &std::path::Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
}

/// Kills the already-neutralised components so `cosmic-session` picks the shim via `PATH`, without reopening
/// the session. Returns the number of processes signalled (SIGTERM).
pub fn apply_now(names: &[&str]) -> usize {
    let mut killed = 0;
    for name in names {
        let regex = format!("^(/usr/bin/)?{name}$");
        let Ok(out) = common::process::run("pgrep", &["-f", &regex], Duration::from_secs(5)) else {
            continue;
        };
        for pid in out.stdout.split_whitespace() {
            let sent = common::process::run("kill", &["-TERM", pid], Duration::from_secs(5))
                .map(|o| o.ok())
                .unwrap_or(false);
            if sent {
                killed += 1;
            }
        }
    }
    killed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shim_body_carries_marker_and_name() {
        let body = shim_body("cosmic-osd");
        assert!(body.starts_with("#!/usr/bin/env bash\n"));
        assert!(body.contains(SHIM_MARKER));
        assert!(body.contains("Inert replacement for cosmic-osd"));
        assert!(body.trim_end().ends_with("exec sleep infinity"));
    }
}
