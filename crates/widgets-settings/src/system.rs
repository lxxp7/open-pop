//! The widgets daemon as seen from the settings: state (running?), startup at login, restart and uninstall.
//!
//! **Applying a setting needs none of this**: the daemon watches `~/.config/cosmic-widgets/` (inotify) and reloads widget by widget as soon as the file changes (atomic write, see [`crate::store`]). This module is only for the "Restart widgets" menu, the startup switch and the uninstall.
//!
//! Everything touching the session goes through the [`System`] trait (systemd, processes): tests inject a fake and never touch the real session. No `pkill`: a process is only stopped if it is identified by its exact name (`/proc/<pid>/comm` or the launched Python script) **and** belongs to the user.

use std::path::{Path, PathBuf};
use std::time::Duration;

pub const RS_UNIT: &str = "cosmic-widgets-rs.service";
pub const PY_UNIT: &str = "cosmic-widgets.service";

const RS_BIN: &str = "cosmic-widgets";
const TOOL_KEY: &str = "widgets";
const LEGACY_RS_DIR: &str = "cosmic-widgets-rs";
const PY_DIR: &str = "cosmic-widgets";

pub trait System {
    fn unit_enabled(&self, unit: &str) -> bool;
    fn unit_enable(&self, unit: &str) -> Result<(), String>;
    fn unit_disable(&self, unit: &str) -> Result<(), String>;
    fn unit_disable_now(&self, unit: &str) -> Result<(), String>;
    fn unit_restart(&self, unit: &str) -> Result<(), String>;
    fn daemon_reload(&self) -> Result<(), String>;
    fn daemon_pids(&self) -> Vec<u32>;
    fn terminate(&self, pid: u32) -> Result<(), String>;
    fn spawn_detached(&self, program: &Path) -> Result<(), String>;
    fn pause(&self, d: Duration);
}

#[derive(Clone, Debug)]
pub struct Paths {
    pub unit_dir: PathBuf,
    pub autostart: PathBuf,
    pub applications: PathBuf,
    pub data: PathBuf,
    pub tools: PathBuf,
}

impl Paths {
    pub fn from_env() -> Paths {
        Paths {
            unit_dir: common::xdg::systemd_user_dir(),
            autostart: common::xdg::config_home()
                .join("autostart")
                .join("cosmic-widgets.desktop"),
            applications: common::xdg::applications_dir(),
            data: common::xdg::data_home(),
            tools: common::layout::pop_tools_home(),
        }
    }

    fn rs_dir(&self) -> PathBuf {
        common::layout::apps_dir_in(&self.tools, TOOL_KEY)
    }

    fn legacy_rs_dir(&self) -> PathBuf {
        self.data.join(LEGACY_RS_DIR)
    }

    fn installed_rs_dir(&self) -> PathBuf {
        let new = self.rs_dir();
        if new.join(RS_BIN).exists() {
            new
        } else if self.legacy_rs_dir().join(RS_BIN).exists() {
            self.legacy_rs_dir()
        } else {
            new
        }
    }

    fn py_dir(&self) -> PathBuf {
        self.data.join(PY_DIR)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Startup {
    Unit(&'static str),
    Desktop,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Restarted {
    Unit(&'static str),
    Process,
}

pub struct Daemon<'a> {
    pub sys: &'a dyn System,
    pub paths: Paths,
}

impl Daemon<'_> {
    pub fn startup(&self) -> Startup {
        if self.paths.unit_dir.join(RS_UNIT).exists() {
            Startup::Unit(RS_UNIT)
        } else if self.paths.unit_dir.join(PY_UNIT).exists() {
            Startup::Unit(PY_UNIT)
        } else {
            Startup::Desktop
        }
    }

    pub fn running(&self) -> bool {
        !self.sys.daemon_pids().is_empty()
    }

    /// The systemd unit is authoritative when installed.
    pub fn autostart_enabled(&self) -> bool {
        match self.startup() {
            Startup::Unit(unit) => self.sys.unit_enabled(unit),
            Startup::Desktop => self.paths.autostart.exists(),
        }
    }

    fn launcher(&self) -> Option<PathBuf> {
        let rs = self.paths.installed_rs_dir().join(RS_BIN);
        if rs.exists() {
            return Some(rs);
        }
        let py = self.paths.py_dir().join("run.sh");
        py.exists().then_some(py)
    }

    pub fn set_autostart(&self, on: bool) -> Result<(), String> {
        match self.startup() {
            Startup::Unit(unit) => {
                if on {
                    self.sys.unit_enable(unit)
                } else {
                    self.sys.unit_disable(unit)
                }
            }
            Startup::Desktop if on => {
                let exec = self
                    .launcher()
                    .ok_or_else(|| "No widgets daemon is installed.".to_string())?;
                let text = autostart_entry(&exec);
                if let Some(dir) = self.paths.autostart.parent() {
                    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
                }
                std::fs::write(&self.paths.autostart, text).map_err(|e| e.to_string())
            }
            Startup::Desktop => match std::fs::remove_file(&self.paths.autostart) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e.to_string()),
            },
        }
    }

    /// Restarts the daemon: the systemd unit when there is one, else stop the identified process then relaunch the same program. Call off the UI thread (waits for the daemon to end, up to 3 s).
    pub fn restart(&self) -> Result<Restarted, String> {
        if let Startup::Unit(unit) = self.startup() {
            self.sys.unit_restart(unit)?;
            return Ok(Restarted::Unit(unit));
        }
        let launcher = self
            .launcher()
            .ok_or_else(|| "No widgets daemon is installed.".to_string())?;
        for pid in self.sys.daemon_pids() {
            self.sys.terminate(pid)?;
        }
        // The new daemon takes the old one's lock: wait for it to leave.
        for _ in 0..30 {
            if self.sys.daemon_pids().is_empty() {
                break;
            }
            self.sys.pause(Duration::from_millis(100));
        }
        if !self.sys.daemon_pids().is_empty() {
            return Err("The widgets daemon did not stop.".to_string());
        }
        self.sys.spawn_detached(&launcher)?;
        Ok(Restarted::Process)
    }

    /// Removes what the Rust install put in place (service, binaries, launchers, startup at login). The configuration is kept.
    /// `log` receives one line per step; returns `true` if everything went well.
    pub fn uninstall(&self, log: &mut dyn FnMut(&str)) -> bool {
        let mut ok = true;
        let mut step = |what: &str, result: Result<(), String>| match result {
            Ok(()) => log(&format!("✓ {what}\n")),
            Err(e) => {
                ok = false;
                log(&format!("✗ {what} : {e}\n"));
            }
        };
        let unit_file = self.paths.unit_dir.join(RS_UNIT);
        if unit_file.exists() {
            // A systemctl failure (session without bus) does not prevent removing the files.
            let _ = self.sys.unit_disable_now(RS_UNIT);
            step("Service disabled", Ok(()));
            step("Service removed", remove_file(&unit_file));
            let _ = self.sys.daemon_reload();
        }
        for pid in self.sys.daemon_pids() {
            if self.paths.installed_rs_dir().join(RS_BIN).exists() {
                let _ = self.sys.terminate(pid);
            }
        }
        step(
            "Launch at login removed",
            remove_file(&self.paths.autostart),
        );
        for name in [
            "com.github.cosmicwidgets.rs.desktop",
            "com.github.cosmicwidgets.rs.Settings.desktop",
        ] {
            step(
                &format!("Launcher {name} removed"),
                remove_file(&self.paths.applications.join(name)),
            );
        }
        step(
            "Application folder removed",
            remove_dir(&self.paths.rs_dir()).and(remove_dir(&self.paths.legacy_rs_dir())),
        );
        ok
    }
}

fn remove_file(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

fn remove_dir(path: &Path) -> Result<(), String> {
    // A compatibility link (old location) is removed, not followed.
    if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        return remove_file(path);
    }
    match std::fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

pub fn autostart_entry(exec: &Path) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Desktop Widgets\n\
         Exec={}\n\
         Icon=preferences-desktop-wallpaper\n\
         X-GNOME-Autostart-enabled=true\n\
         NoDisplay=true\n",
        exec.display()
    )
}

/// `comm` and `cmdline` (NUL-separated arguments) of a process: is it the widgets daemon? The Rust daemon is called `cosmic-widgets`; the Python daemon is an interpreter running `cosmic_widgets.daemon`.
pub fn is_daemon(comm: &str, cmdline: &[u8]) -> bool {
    if comm.trim() == RS_BIN {
        return true;
    }
    let mut args = cmdline.split(|b| *b == 0).filter(|a| !a.is_empty());
    let Some(program) = args.next() else {
        return false;
    };
    let base = program.rsplit(|b| *b == b'/').next().unwrap_or(program);
    base.starts_with(b"python") && args.any(|a| a == b"cosmic_widgets.daemon")
}

pub fn scan_daemons(proc_root: &Path, uid: u32) -> Vec<u32> {
    use std::os::unix::fs::MetadataExt;
    let Ok(entries) = std::fs::read_dir(proc_root) else {
        return Vec::new();
    };
    let mut pids = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Ok(pid) = name.to_string_lossy().parse::<u32>() else {
            continue;
        };
        let dir = entry.path();
        if std::fs::metadata(&dir).map(|m| m.uid()).ok() != Some(uid) {
            continue;
        }
        let comm = std::fs::read_to_string(dir.join("comm")).unwrap_or_default();
        let cmdline = std::fs::read(dir.join("cmdline")).unwrap_or_default();
        if is_daemon(&comm, &cmdline) {
            pids.push(pid);
        }
    }
    pids.sort_unstable();
    pids
}

pub struct Real;

const TIMEOUT: Duration = Duration::from_secs(30);

fn systemctl(args: &[&str]) -> Result<(), String> {
    let mut full = vec!["--user"];
    full.extend_from_slice(args);
    match common::process::run("systemctl", &full, TIMEOUT) {
        Ok(o) if o.ok() => Ok(()),
        Ok(o) => Err(o.error_message()),
        Err(e) => Err(format!("systemctl : {e}")),
    }
}

impl System for Real {
    fn unit_enabled(&self, unit: &str) -> bool {
        systemctl(&["is-enabled", "--quiet", unit]).is_ok()
    }
    fn unit_enable(&self, unit: &str) -> Result<(), String> {
        systemctl(&["enable", unit])
    }
    fn unit_disable(&self, unit: &str) -> Result<(), String> {
        systemctl(&["disable", unit])
    }
    fn unit_disable_now(&self, unit: &str) -> Result<(), String> {
        systemctl(&["disable", "--now", unit])
    }
    fn unit_restart(&self, unit: &str) -> Result<(), String> {
        systemctl(&["restart", unit])
    }
    fn daemon_reload(&self) -> Result<(), String> {
        systemctl(&["daemon-reload"])
    }
    fn daemon_pids(&self) -> Vec<u32> {
        // SAFETY: `geteuid` has no preconditions.
        scan_daemons(Path::new("/proc"), unsafe { libc::geteuid() })
    }
    fn terminate(&self, pid: u32) -> Result<(), String> {
        let pid = i32::try_from(pid).map_err(|e| e.to_string())?;
        // SAFETY: `kill` with a valid pid and signal; the process identity was verified by `scan_daemons`.
        if unsafe { libc::kill(pid, libc::SIGTERM) } == 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error().to_string())
        }
    }
    fn spawn_detached(&self, program: &Path) -> Result<(), String> {
        use std::os::unix::process::CommandExt;
        let mut command = std::process::Command::new(program);
        pop_tools_ui::scrub_child_env(&mut command);
        command
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .process_group(0);
        let mut child = command.spawn().map_err(|e| e.to_string())?;
        // Reaped when it ends (no zombie), without polling.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
    fn pause(&self, d: Duration) {
        std::thread::sleep(d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Fake {
        enabled: RefCell<Vec<String>>,
        pids: RefCell<Vec<u32>>,
        dies_on_term: bool,
        calls: RefCell<Vec<String>>,
        fail_restart: bool,
    }

    impl Fake {
        fn calls(&self) -> Vec<String> {
            self.calls.borrow().clone()
        }
    }

    impl System for Fake {
        fn unit_enabled(&self, unit: &str) -> bool {
            self.enabled.borrow().iter().any(|u| u == unit)
        }
        fn unit_enable(&self, unit: &str) -> Result<(), String> {
            self.calls.borrow_mut().push(format!("enable {unit}"));
            self.enabled.borrow_mut().push(unit.to_string());
            Ok(())
        }
        fn unit_disable(&self, unit: &str) -> Result<(), String> {
            self.calls.borrow_mut().push(format!("disable {unit}"));
            self.enabled.borrow_mut().retain(|u| u != unit);
            Ok(())
        }
        fn unit_disable_now(&self, unit: &str) -> Result<(), String> {
            self.calls.borrow_mut().push(format!("disable-now {unit}"));
            Ok(())
        }
        fn unit_restart(&self, unit: &str) -> Result<(), String> {
            self.calls.borrow_mut().push(format!("restart {unit}"));
            if self.fail_restart {
                Err("Unit not found.".into())
            } else {
                Ok(())
            }
        }
        fn daemon_reload(&self) -> Result<(), String> {
            self.calls.borrow_mut().push("daemon-reload".into());
            Ok(())
        }
        fn daemon_pids(&self) -> Vec<u32> {
            self.pids.borrow().clone()
        }
        fn terminate(&self, pid: u32) -> Result<(), String> {
            self.calls.borrow_mut().push(format!("term {pid}"));
            if self.dies_on_term {
                self.pids.borrow_mut().retain(|p| *p != pid);
            }
            Ok(())
        }
        fn spawn_detached(&self, program: &Path) -> Result<(), String> {
            self.calls
                .borrow_mut()
                .push(format!("spawn {}", program.display()));
            Ok(())
        }
        fn pause(&self, _d: Duration) {}
    }

    struct Env {
        _dir: tempfile::TempDir,
        paths: Paths,
    }

    fn env() -> Env {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let paths = Paths {
            unit_dir: root.join("config/systemd/user"),
            autostart: root.join("config/autostart/cosmic-widgets.desktop"),
            applications: root.join("share/applications"),
            data: root.join("share"),
            tools: root.join("pop-tools"),
        };
        std::fs::create_dir_all(&paths.unit_dir).unwrap();
        std::fs::create_dir_all(&paths.applications).unwrap();
        Env { _dir: dir, paths }
    }

    fn touch(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "x").unwrap();
    }

    #[test]
    fn the_rust_unit_wins_over_the_python_one() {
        let e = env();
        let sys = Fake::default();
        let d = Daemon {
            sys: &sys,
            paths: e.paths.clone(),
        };
        assert_eq!(d.startup(), Startup::Desktop);
        touch(&e.paths.unit_dir.join(PY_UNIT));
        assert_eq!(d.startup(), Startup::Unit(PY_UNIT));
        touch(&e.paths.unit_dir.join(RS_UNIT));
        assert_eq!(d.startup(), Startup::Unit(RS_UNIT));
    }

    #[test]
    fn autostart_goes_through_the_unit_when_there_is_one() {
        let e = env();
        touch(&e.paths.unit_dir.join(RS_UNIT));
        let sys = Fake::default();
        let d = Daemon {
            sys: &sys,
            paths: e.paths.clone(),
        };
        assert!(!d.autostart_enabled());
        d.set_autostart(true).unwrap();
        assert!(d.autostart_enabled());
        d.set_autostart(false).unwrap();
        assert!(!d.autostart_enabled());
        assert_eq!(
            sys.calls(),
            [format!("enable {RS_UNIT}"), format!("disable {RS_UNIT}")]
        );
        assert!(!e.paths.autostart.exists(), "no extra autostart entry");
    }

    #[test]
    fn autostart_without_a_unit_writes_a_desktop_entry() {
        let e = env();
        touch(&e.paths.rs_dir().join(RS_BIN));
        let sys = Fake::default();
        let d = Daemon {
            sys: &sys,
            paths: e.paths.clone(),
        };
        assert!(!d.autostart_enabled());
        d.set_autostart(true).unwrap();
        assert!(d.autostart_enabled());
        let text = std::fs::read_to_string(&e.paths.autostart).unwrap();
        assert!(text.contains(&format!("Exec={}", e.paths.rs_dir().join(RS_BIN).display())));
        assert!(text.contains("NoDisplay=true"));
        d.set_autostart(false).unwrap();
        assert!(!e.paths.autostart.exists());
        d.set_autostart(false).unwrap();
        assert!(sys.calls().is_empty(), "no systemd call");
    }

    #[test]
    fn autostart_needs_an_installed_daemon() {
        let e = env();
        let sys = Fake::default();
        let d = Daemon {
            sys: &sys,
            paths: e.paths.clone(),
        };
        assert!(d.set_autostart(true).is_err());
        assert!(!e.paths.autostart.exists());
    }

    #[test]
    fn python_launcher_is_used_when_rust_is_absent() {
        let e = env();
        touch(&e.paths.py_dir().join("run.sh"));
        let sys = Fake::default();
        let d = Daemon {
            sys: &sys,
            paths: e.paths.clone(),
        };
        d.set_autostart(true).unwrap();
        let text = std::fs::read_to_string(&e.paths.autostart).unwrap();
        assert!(text.contains("cosmic-widgets/run.sh"));
    }

    #[test]
    fn restart_with_a_unit_is_one_systemctl_call() {
        let e = env();
        touch(&e.paths.unit_dir.join(RS_UNIT));
        let sys = Fake {
            pids: RefCell::new(vec![42]),
            ..Fake::default()
        };
        let d = Daemon {
            sys: &sys,
            paths: e.paths.clone(),
        };
        assert_eq!(d.restart(), Ok(Restarted::Unit(RS_UNIT)));
        assert_eq!(sys.calls(), [format!("restart {RS_UNIT}")]);
    }

    #[test]
    fn a_failed_restart_reports_the_reason() {
        let e = env();
        touch(&e.paths.unit_dir.join(RS_UNIT));
        let sys = Fake {
            fail_restart: true,
            ..Fake::default()
        };
        let d = Daemon {
            sys: &sys,
            paths: e.paths.clone(),
        };
        assert_eq!(d.restart(), Err("Unit not found.".to_string()));
    }

    #[test]
    fn restart_without_a_unit_stops_the_daemon_then_relaunches_it() {
        let e = env();
        touch(&e.paths.rs_dir().join(RS_BIN));
        let sys = Fake {
            pids: RefCell::new(vec![101]),
            dies_on_term: true,
            ..Fake::default()
        };
        let d = Daemon {
            sys: &sys,
            paths: e.paths.clone(),
        };
        assert_eq!(d.restart(), Ok(Restarted::Process));
        assert_eq!(
            sys.calls(),
            [
                "term 101".to_string(),
                format!("spawn {}", e.paths.rs_dir().join(RS_BIN).display())
            ]
        );
    }

    #[test]
    fn restart_does_not_relaunch_over_a_daemon_that_will_not_stop() {
        let e = env();
        touch(&e.paths.rs_dir().join(RS_BIN));
        let sys = Fake {
            pids: RefCell::new(vec![7]),
            dies_on_term: false,
            ..Fake::default()
        };
        let d = Daemon {
            sys: &sys,
            paths: e.paths.clone(),
        };
        assert!(d.restart().is_err());
        assert!(!sys.calls().iter().any(|c| c.starts_with("spawn")));
    }

    #[test]
    fn restart_without_any_install_is_an_error_and_kills_nothing() {
        let e = env();
        let sys = Fake {
            pids: RefCell::new(vec![9]),
            dies_on_term: true,
            ..Fake::default()
        };
        let d = Daemon {
            sys: &sys,
            paths: e.paths.clone(),
        };
        assert!(d.restart().is_err());
        assert!(sys.calls().is_empty());
    }

    #[test]
    fn uninstall_removes_what_the_rust_install_placed_and_keeps_the_config() {
        let e = env();
        touch(&e.paths.unit_dir.join(RS_UNIT));
        touch(&e.paths.rs_dir().join(RS_BIN));
        touch(&e.paths.rs_dir().join("VERSION"));
        touch(&e.paths.legacy_rs_dir().join(RS_BIN));
        touch(&e.paths.autostart);
        touch(
            &e.paths
                .applications
                .join("com.github.cosmicwidgets.rs.desktop"),
        );
        touch(
            &e.paths
                .applications
                .join("com.github.cosmicwidgets.rs.Settings.desktop"),
        );
        let config = e.paths.data.join("../config/cosmic-widgets/config.json");
        touch(&config);
        let python = e.paths.py_dir().join("run.sh");
        touch(&python);
        let sys = Fake::default();
        let d = Daemon {
            sys: &sys,
            paths: e.paths.clone(),
        };
        let mut log = String::new();
        assert!(d.uninstall(&mut |l| log.push_str(l)));
        assert!(!e.paths.unit_dir.join(RS_UNIT).exists());
        assert!(!e.paths.rs_dir().exists());
        assert!(!e.paths.legacy_rs_dir().exists());
        assert!(!e.paths.autostart.exists());
        assert!(!e
            .paths
            .applications
            .join("com.github.cosmicwidgets.rs.desktop")
            .exists());
        assert!(config.exists(), "the configuration is kept");
        assert!(python.exists(), "the v1 is not touched");
        assert_eq!(
            sys.calls(),
            [
                format!("disable-now {RS_UNIT}"),
                "daemon-reload".to_string()
            ]
        );
        assert!(log.contains("✓"));
        assert!(d.uninstall(&mut |_| {}));
    }

    #[test]
    fn daemon_recognition() {
        assert!(is_daemon("cosmic-widgets\n", b"/x/cosmic-widgets\0"));
        // The settings binary has a similar name: never mistaken for the daemon.
        assert!(!is_daemon(
            "cosmic-widgets-",
            b"/x/cosmic-widgets-settings\0"
        ));
        assert!(is_daemon(
            "python3\n",
            b"python3\0-m\0cosmic_widgets.daemon\0"
        ));
        assert!(is_daemon(
            "python3.12\n",
            b"/usr/bin/python3.12\0-m\0cosmic_widgets.daemon\0"
        ));
        assert!(!is_daemon(
            "python3\n",
            b"python3\0-m\0cosmic_widgets.settings\0"
        ));
        assert!(!is_daemon("vim\n", b"vim\0cosmic_widgets.daemon\0"));
        assert!(!is_daemon("", b""));
    }

    #[test]
    fn scanning_a_proc_tree_finds_only_our_daemons() {
        let dir = tempfile::tempdir().unwrap();
        let proc = dir.path();
        let mk = |pid: &str, comm: &str, cmdline: &[u8]| {
            let d = proc.join(pid);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("comm"), format!("{comm}\n")).unwrap();
            std::fs::write(d.join("cmdline"), cmdline).unwrap();
        };
        mk("10", "bash", b"bash\0");
        mk("11", "cosmic-widgets", b"/x/cosmic-widgets\0");
        mk("12", "python3", b"python3\0-m\0cosmic_widgets.daemon\0");
        std::fs::create_dir_all(proc.join("self")).unwrap();
        // SAFETY: no preconditions.
        let me = unsafe { libc::geteuid() };
        assert_eq!(scan_daemons(proc, me), [11, 12]);
        assert!(
            scan_daemons(proc, me.wrapping_add(1)).is_empty(),
            "autre utilisateur"
        );
        assert!(scan_daemons(&proc.join("absent"), me).is_empty());
    }
}
