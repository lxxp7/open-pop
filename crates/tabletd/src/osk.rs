//! Launching the virtual keyboard (`osk_command`), by the daemon (`osk_auto`) and by
//! the settings ("Launch" button).

use std::ffi::OsStr;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// Virtual keyboard binary of the suite (`crates/osk`). It is not called
/// `cosmic-osk`: COSMIC already ships a package of that name (`/usr/bin/cosmic-osk`).
pub const POP_OSK: &str = "pop-osk";

fn is_exec(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Installed `pop-osk`: in the tool's folder (`~/pop-tools/apps/osk`), otherwise
/// in a folder of `path` (the `PATH`). Pure: the locations are provided.
pub fn find_pop_osk(apps_dir: &Path, path: Option<&OsStr>) -> Option<PathBuf> {
    let own = apps_dir.join(POP_OSK);
    if is_exec(&own) {
        return Some(own);
    }
    std::env::split_paths(path?)
        .map(|d| d.join(POP_OSK))
        .find(|p| is_exec(p))
}

pub fn installed_pop_osk() -> Option<PathBuf> {
    find_pop_osk(
        &common::layout::apps_dir("osk"),
        std::env::var_os("PATH").as_deref(),
    )
}

/// Command to launch: the one typed by the user, otherwise `pop-osk` if it is
/// installed (a custom command is never replaced).
pub fn resolve_command(configured: &str, installed: Option<&Path>) -> Option<String> {
    let configured = configured.trim();
    if !configured.is_empty() {
        return Some(configured.to_string());
    }
    installed.map(|p| shell_words::quote(&p.to_string_lossy()).into_owned())
}

pub fn effective_command(configured: &str) -> Option<String> {
    resolve_command(configured, installed_pop_osk().as_deref())
}

/// Parses `cmd` shell-style (`shell-words`) and launches the on-screen keyboard, streams ignored.
///
/// `process_group(0)` puts the OSK in its own process group so a terminal signal aimed at the daemon's
/// group does not reach it. Its lifecycle stays driven by the daemon (closed on return to `normal`,
/// `kill` in [`Daemon::drop`]).
pub fn spawn(cmd: &str) -> std::io::Result<Child> {
    spawn_with(cmd, |_| {})
}

/// Like [`spawn`], letting the caller adjust the command before
/// launch (for example removing an environment variable that must not
/// reach the keyboard).
pub fn spawn_with(cmd: &str, configure: impl FnOnce(&mut Command)) -> std::io::Result<Child> {
    let argv = shell_words::split(cmd)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e.to_string()))?;
    let (program, rest) = argv
        .split_first()
        .ok_or_else(|| std::io::Error::other("empty command"))?;
    let mut command = Command::new(program);
    command
        .args(rest)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    configure(&mut command);
    command.spawn()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spawn_parses_shell_quoting() {
        // `true` ignores its arguments: we only check that shell parsing
        // (quotes) does not fail and that the process starts then is reaped.
        let mut child = spawn("/bin/sh -c 'exit 0'").unwrap();
        let _ = child.wait();
    }

    #[test]
    fn spawn_rejects_bad_quoting() {
        assert!(spawn("onboard 'unterminated").is_err());
    }

    #[test]
    fn default_command_is_pop_osk_only_when_nothing_is_configured() {
        let p = Path::new("/home/user/pop-tools/apps/osk/pop-osk");
        assert_eq!(
            resolve_command("", Some(p)).as_deref(),
            Some("/home/user/pop-tools/apps/osk/pop-osk")
        );
        assert_eq!(
            resolve_command("  ", Some(p)).as_deref(),
            Some("/home/user/pop-tools/apps/osk/pop-osk")
        );
        // A custom command is never replaced.
        assert_eq!(
            resolve_command(" onboard ", Some(p)).as_deref(),
            Some("onboard")
        );
        assert_eq!(resolve_command("", None), None);
        // Path with spaces: the command stays parseable.
        let sp = Path::new("/home/user/my tools/pop-osk");
        let cmd = resolve_command("", Some(sp)).unwrap();
        assert_eq!(
            shell_words::split(&cmd).unwrap(),
            ["/home/user/my tools/pop-osk"]
        );
    }

    #[test]
    fn finds_pop_osk_in_the_tool_dir_then_in_path() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("tabletd-osk-{}", std::process::id()));
        let apps = root.join("apps");
        let bin = root.join("bin");
        std::fs::create_dir_all(&apps).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        assert_eq!(find_pop_osk(&apps, None), None);
        let in_path = bin.join(POP_OSK);
        std::fs::write(&in_path, "#!/bin/sh\n").unwrap();
        // Not executable: ignored.
        assert_eq!(find_pop_osk(&apps, Some(bin.as_os_str())), None);
        std::fs::set_permissions(&in_path, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            find_pop_osk(&apps, Some(bin.as_os_str())),
            Some(in_path.clone())
        );
        let own = apps.join(POP_OSK);
        std::fs::write(&own, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&own, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(find_pop_osk(&apps, Some(bin.as_os_str())), Some(own));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn spawn_rejects_empty() {
        assert!(spawn("   ").is_err());
    }
}
