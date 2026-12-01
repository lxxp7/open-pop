//! Execution of menu actions: real environment, command building (pure,
//! tested functions) and launching of detached processes.
//!
//! Nothing here runs in the background: a launched process is detached from the
//! menu, which closes right away.

use std::ffi::{OsStr, OsString};
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

use gtk::gio;
use gtk::prelude::*;

use super::tree::{
    dark_mode_file, desktop_name, parse_user_dirs, top_usage, Action, Cmd, Env, FreqApp,
};

pub struct RealEnv;

pub fn which_in(name: &str, path_var: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    if name.is_empty() || name.contains('/') {
        return false;
    }
    path_var.split(':').filter(|d| !d.is_empty()).any(|dir| {
        std::fs::metadata(Path::new(dir).join(name))
            .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    })
}

pub fn applications_dirs(data_home: &Path, data_dirs: &str) -> Vec<PathBuf> {
    let mut dirs = vec![data_home.join("applications")];
    let system = if data_dirs.is_empty() {
        "/usr/local/share:/usr/share"
    } else {
        data_dirs
    };
    dirs.extend(
        system
            .split(':')
            .filter(|d| !d.is_empty())
            .map(|d| Path::new(d).join("applications")),
    );
    dirs
}

impl Env for RealEnv {
    fn has_bin(&self, name: &str) -> bool {
        let path = std::env::var("PATH").unwrap_or_else(|_| "/usr/local/bin:/usr/bin:/bin".into());
        which_in(name, &path)
    }

    fn has_desktop(&self, id: &str) -> bool {
        let data_dirs = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
        let file = format!("{id}.desktop");
        applications_dirs(&common::xdg::data_home(), &data_dirs)
            .iter()
            .any(|d| d.join(&file).is_file())
    }

    fn has_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn session_id(&self) -> Option<String> {
        std::env::var("XDG_SESSION_ID").ok()
    }

    fn has_wifi_hw(&self) -> bool {
        any_entry(&sysfs_root().join("class/net"), |p| {
            p.join("wireless").is_dir()
        })
    }

    fn has_bluetooth_hw(&self) -> bool {
        any_entry(&sysfs_root().join("class/bluetooth"), |_| true)
    }

    fn has_backlight(&self) -> bool {
        any_entry(&sysfs_root().join("class/backlight"), |_| true)
    }

    fn user_dirs(&self) -> Vec<(String, PathBuf)> {
        let home = common::xdg::home();
        let file = common::xdg::config_home().join("user-dirs.dirs");
        let Ok(text) = std::fs::read_to_string(file) else {
            return Vec::new();
        };
        parse_user_dirs(&text, &home)
            .into_iter()
            .filter(|(_, p)| p.is_dir())
            .collect()
    }

    fn home_dir(&self) -> Option<PathBuf> {
        Some(common::xdg::home()).filter(|h| h.is_dir())
    }

    fn frequent_apps(&self, n: usize) -> Vec<FreqApp> {
        // The grid's counters (`usage.json`): read as is, never written by the menu.
        let usage = crate::config::load_usage();
        let dirs = applications_dirs(
            &common::xdg::data_home(),
            &std::env::var("XDG_DATA_DIRS").unwrap_or_default(),
        );
        // Neither the menu nor the grid itself are "frequent applications".
        let own = [
            "com.github.cosmicapporganizer.rs.Menu",
            "com.github.cosmicapporganizer.rs",
            "com.github.cosmicapporganizer",
        ];
        let mut out = Vec::new();
        for id in top_usage(&usage, &own) {
            let file = format!("{id}.desktop");
            let name = dirs
                .iter()
                .find_map(|d| std::fs::read_to_string(d.join(&file)).ok())
                .and_then(|c| desktop_name(&c));
            if let Some(name) = name {
                out.push(FreqApp { id, name });
            }
            if out.len() >= n {
                break;
            }
        }
        out
    }
}

/// Root of sysfs. `ORGANIZER_MENU_SYSFS` moves it (tests on a fake tree:
/// never useful in normal use).
fn sysfs_root() -> PathBuf {
    std::env::var_os("ORGANIZER_MENU_SYSFS")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/sys"))
}

fn any_entry(dir: &Path, pred: impl Fn(&Path) -> bool) -> bool {
    std::fs::read_dir(dir)
        .map(|rd| rd.flatten().any(|e| pred(&e.path())))
        .unwrap_or(false)
}

/// Variable set by `dist/menu-launch.sh` when it modified `LD_LIBRARY_PATH`:
/// `unset` if it did not exist, `set:<value>` otherwise.
pub const LD_MARKER: &str = "ORGANIZER_MENU_LD_RESTORE";

/// A variable the menu set for itself and that launched applications must not
/// inherit: `value` is what they must see (`None` = variable absent).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvRestore {
    pub name: String,
    pub value: Option<OsString>,
}

/// Variables to restore for children, recorded by [`init_child_env`] and
/// [`set_menu_var`].
static CHILD_ENV: Mutex<Vec<EnvRestore>> = Mutex::new(Vec::new());

fn register(restore: EnvRestore) {
    let mut v = CHILD_ENV.lock().unwrap_or_else(|e| e.into_inner());
    if !v.iter().any(|r| r.name == restore.name) {
        v.push(restore);
    }
}

/// Interprets [`LD_MARKER`]: `Some(restore)` if the launcher modified
/// `LD_LIBRARY_PATH`, `None` if the marker is absent or unreadable (in the latter
/// case touch nothing rather than guess).
pub fn ld_restore_from_marker(marker: Option<&OsStr>) -> Option<EnvRestore> {
    let bytes = marker?.as_bytes();
    let value = if bytes == b"unset" {
        None
    } else {
        Some(OsString::from_vec(bytes.strip_prefix(b"set:")?.to_vec()))
    };
    Some(EnvRestore {
        name: "LD_LIBRARY_PATH".to_string(),
        value,
    })
}

/// Call once at startup, before any launch: records what the launcher
/// modified.
pub fn init_child_env() {
    if let Some(r) = ld_restore_from_marker(std::env::var_os(LD_MARKER).as_deref()) {
        register(r);
    }
}

/// Sets `name=value` for the process (menu or grid) **only if the user has
/// not already defined it**; launched applications will not see it. Call before
/// any thread.
pub fn set_menu_var(name: &str, value: &str) {
    if std::env::var_os(name).is_none() {
        std::env::set_var(name, value);
        register(EnvRestore {
            name: name.to_string(),
            value: None,
        });
    }
}

fn apply_restores(c: &mut Command, restores: &[EnvRestore]) {
    c.env_remove(LD_MARKER);
    for r in restores {
        match &r.value {
            Some(v) => c.env(&r.name, v),
            None => c.env_remove(&r.name),
        };
    }
}

/// Environment of an application launched from the menu: the one the menu
/// received, without the settings made for it alone (software rendering,
/// `gtk4-layer-shell` path).
pub(crate) fn apply_child_env(c: &mut Command) {
    let v = CHILD_ENV.lock().unwrap_or_else(|e| e.into_inner());
    apply_restores(c, &v);
}

/// Same for a launch through GIO (`GAppInfo::launch`): the grid launches
/// applications this way, not through a `Command`.
pub(crate) fn apply_launch_env(ctx: &impl IsA<gio::AppLaunchContext>) {
    let v = CHILD_ENV.lock().unwrap_or_else(|e| e.into_inner());
    restore_launch_env(ctx.as_ref(), &v);
}

fn restore_launch_env(ctx: &gio::AppLaunchContext, restores: &[EnvRestore]) {
    ctx.unsetenv(LD_MARKER);
    for r in restores {
        match &r.value {
            Some(v) => ctx.setenv(&r.name, v),
            None => ctx.unsetenv(&r.name),
        }
    }
}

/// Quotes `s` for `sh`: in single quotes, with `'` -> `'\''`.
pub fn shell_quote(s: &str) -> String {
    let safe = !s.is_empty()
        && s.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(c, '-' | '_' | '.' | '/' | '=' | ',' | '+' | ':' | '@' | '%')
        });
    if safe {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

pub fn shell_join(argv: &[String]) -> String {
    argv.iter()
        .map(|a| shell_quote(a))
        .collect::<Vec<_>>()
        .join(" ")
}

/// `sh` script that runs `steps` in sequence (stops at the first failure),
/// prints each command, then waits for Enter so the output can be read.
///
/// `done`, `failed` and `press_enter` are the messages (already translated).
pub fn terminal_script(steps: &[Cmd], done: &str, failed: &str, press_enter: &str) -> String {
    let chain = steps
        .iter()
        .map(|s| {
            format!(
                "printf '\\n$ %s\\n' {} && {}",
                shell_quote(&shell_join(s)),
                shell_join(s)
            )
        })
        .collect::<Vec<_>>()
        .join(" && ");
    format!(
        "{chain}; rc=$?; echo; \
         if [ \"$rc\" -eq 0 ]; then printf '%s\\n' {done}; \
         else printf '%s (%s)\\n' {failed} \"$rc\"; fi; \
         printf '%s ' {press_enter}; read -r _ || true; exit \"$rc\"",
        done = shell_quote(done),
        failed = shell_quote(failed),
        press_enter = shell_quote(press_enter),
    )
}

const TERMINALS: &[(&str, &[&str])] = &[
    ("cosmic-term", &["--"]),
    ("x-terminal-emulator", &["-e"]),
    ("gnome-terminal", &["--"]),
    ("kitty", &[]),
    ("alacritty", &["-e"]),
    ("foot", &[]),
    ("xterm", &["-e"]),
];

pub fn terminal_bin(env: &dyn Env) -> Option<&'static str> {
    TERMINALS.iter().map(|(b, _)| *b).find(|b| env.has_bin(b))
}

pub fn terminal_cmd(env: &dyn Env, script: &str) -> Option<Cmd> {
    let (bin, flags) = TERMINALS.iter().find(|(b, _)| env.has_bin(b))?;
    let mut argv: Cmd = vec![(*bin).to_string()];
    argv.extend(flags.iter().map(|f| (*f).to_string()));
    argv.extend(["sh".into(), "-c".into(), script.into(), "sh".into()]);
    Some(argv)
}

pub fn settings_cmd(page: &str) -> Cmd {
    let mut argv = vec!["cosmic-settings".to_string()];
    if !page.is_empty() {
        argv.push(page.to_string());
    }
    argv
}

/// `.desktop` id safe to pass to `gtk-launch`: never a leading `-` (taken for
/// an option) nor `.` (hidden file, `..`).
pub fn valid_desktop_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && !id.starts_with(['-', '.'])
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// Value of `is_dark` after `want` (`None` = toggle) from the file's current
/// content (`"true"` / `"false"`, anything else counts as dark = false).
pub fn next_dark(current: &str, want: Option<bool>) -> bool {
    want.unwrap_or_else(|| current.trim() != "true")
}

pub fn spawn_detached(argv: &[String]) -> io::Result<()> {
    spawn_detached_env(argv, &[])
}

fn spawn_detached_env(argv: &[String], env: &[(&str, &str)]) -> io::Result<()> {
    let (program, args) = argv
        .split_first()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "empty command"))?;
    let mut c = Command::new(program);
    apply_child_env(&mut c);
    c.args(args)
        .envs(env.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    // The menu quits right after: the child is re-adopted, no `wait` is needed.
    c.spawn().map(|_| ())
}

/// Opens the organizer grid: the installed launcher (which reactivates a
/// resident instance), otherwise this same binary in applet mode.
fn open_grid() -> io::Result<()> {
    let launcher = crate::shortcut::launcher();
    if launcher.is_file() {
        return spawn_detached(&[launcher.display().to_string()]);
    }
    let exe = std::env::current_exe()?;
    spawn_detached_env(&[exe.display().to_string()], &[("ORGANIZER_APPLET", "1")])
}

fn set_dark(want: Option<bool>) -> io::Result<()> {
    let path = dark_mode_file();
    let current = std::fs::read_to_string(&path).unwrap_or_default();
    common::config::save_atomic(&path, &next_dark(&current, want))
}

/// Runs a "simple" action (those that close the menu). Actions that open a
/// view (`Search`, `UninstallList`, `PickPackageFile`, `Confirm`) are handled by
/// the interface and must not reach here.
pub fn run_simple(action: &Action, env: &dyn Env) -> Result<(), String> {
    let result = match action {
        Action::OpenGrid => open_grid(),
        Action::Spawn(argv) => spawn_detached(argv),
        Action::LaunchDesktop(id) => {
            if !valid_desktop_id(id) {
                return Err(format!("identifiant .desktop invalide : {id}"));
            }
            spawn_detached(&["gtk-launch".to_string(), id.clone()])
        }
        Action::Settings(page) => spawn_detached(&settings_cmd(page)),
        Action::SetDark(want) => set_dark(*want),
        Action::Terminal(steps) => return run_in_terminal(steps, env),
        Action::Confirm { then, .. } => return run_simple(then, env),
        Action::Search(_) | Action::UninstallList | Action::PickPackageFile | Action::Quick(_) => {
            return Err("action interactive".to_string())
        }
    };
    result.map_err(|e| e.to_string())
}

pub fn run_in_terminal(steps: &[Cmd], env: &dyn Env) -> Result<(), String> {
    let script = terminal_script(
        steps,
        "Done ✓",
        "Failed — see the output above.",
        "Press Enter to close…",
    );
    let argv = terminal_cmd(env, &script).ok_or_else(|| "No terminal found.".to_string())?;
    spawn_detached(&argv).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::super::tree::testenv::{full, FakeEnv};
    use super::*;

    #[test]
    fn launch_context_hides_the_settings_posed_for_us() {
        let ctx = gio::AppLaunchContext::new();
        std::env::set_var("ORGANIZER_TEST_ONLY_FOR_US", "cairo");
        std::env::set_var("ORGANIZER_TEST_USER_SET", "mine");
        restore_launch_env(
            &ctx,
            &[
                EnvRestore {
                    name: "ORGANIZER_TEST_ONLY_FOR_US".into(),
                    value: None,
                },
                EnvRestore {
                    name: "ORGANIZER_TEST_USER_SET".into(),
                    value: Some("theirs".into()),
                },
            ],
        );
        let env: Vec<String> = ctx
            .environment()
            .iter()
            .map(|e| e.to_string_lossy().into_owned())
            .collect();
        assert!(!env
            .iter()
            .any(|e| e.starts_with("ORGANIZER_TEST_ONLY_FOR_US=")));
        assert!(env.contains(&"ORGANIZER_TEST_USER_SET=theirs".to_string()));
    }

    #[test]
    fn quoting_keeps_safe_words_and_protects_the_rest() {
        assert_eq!(shell_quote("apt-get"), "apt-get");
        assert_eq!(shell_quote("a b"), "'a b'");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
        assert_eq!(shell_quote(""), "''");
        assert_eq!(shell_quote("x;y"), "'x;y'");
        assert_eq!(shell_quote("$(id)"), "'$(id)'");
    }

    #[test]
    fn script_chains_steps_and_stops_on_first_failure() {
        let steps = vec![
            vec!["pkexec".to_string(), "apt-get".into(), "update".into()],
            vec!["flatpak".to_string(), "update".into(), "-y".into()],
        ];
        let s = terminal_script(&steps, "OK", "KO", "Enter");
        assert!(s.contains("pkexec apt-get update && printf"), "{s}");
        assert!(s.contains("&& printf '\\n$ %s\\n' 'flatpak update -y' && flatpak update -y"));
        assert!(s.contains("rc=$?"));
        assert!(s.ends_with("exit \"$rc\""));
    }

    #[test]
    fn script_quotes_hostile_arguments() {
        let steps = vec![vec!["echo".to_string(), "a'; reboot; '".into()]];
        let s = terminal_script(&steps, "it's done", "KO", "Enter");
        assert!(s.contains("'it'\\''s done'"));
        assert!(s.contains("echo 'a'\\''; reboot; '\\'''"));
    }

    #[test]
    fn script_is_valid_shell_and_runs() {
        let ok = terminal_script(&[vec!["true".to_string()]], "DONE", "FAIL", "ok?");
        let out = Command::new("sh")
            .arg("-c")
            .arg(&ok)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(out.status.success());
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains("$ true"), "{text}");
        assert!(text.contains("DONE"), "{text}");

        let ko = terminal_script(
            &[
                vec!["false".to_string()],
                vec!["echo".to_string(), "never".into()],
            ],
            "DONE",
            "FAIL",
            "ok?",
        );
        let out = Command::new("sh")
            .arg("-c")
            .arg(&ko)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains("FAIL (1)"), "{text}");
        assert!(!text.contains("never"), "{text}");
    }

    #[test]
    fn terminal_is_the_first_installed_one() {
        let mut env = full();
        env.bins.remove("cosmic-term");
        let mut with_term = FakeEnv::default();
        with_term.bins.insert("xterm");
        with_term.bins.insert("cosmic-term");
        let argv = terminal_cmd(&with_term, "echo hi").unwrap();
        assert_eq!(&argv[..2], ["cosmic-term", "--"]);
        assert_eq!(&argv[2..], ["sh", "-c", "echo hi", "sh"]);
        let mut xterm_only = FakeEnv::default();
        xterm_only.bins.insert("xterm");
        assert_eq!(terminal_cmd(&xterm_only, "x").unwrap()[1], "-e");
        assert!(terminal_cmd(&env, "x").is_none(), "no terminal installed");
    }

    #[test]
    fn ld_marker_is_decoded() {
        use std::os::unix::ffi::OsStrExt;
        let unset = ld_restore_from_marker(Some(OsStr::new("unset"))).unwrap();
        assert_eq!(unset.name, "LD_LIBRARY_PATH");
        assert_eq!(unset.value, None);
        let set = ld_restore_from_marker(Some(OsStr::new("set:/a:/b"))).unwrap();
        assert_eq!(set.value, Some(OsString::from("/a:/b")));
        let empty = ld_restore_from_marker(Some(OsStr::new("set:"))).unwrap();
        assert_eq!(empty.value, Some(OsString::new()));
        assert!(ld_restore_from_marker(None).is_none());
        assert!(ld_restore_from_marker(Some(OsStr::new("garbage"))).is_none());
        let raw = ld_restore_from_marker(Some(OsStr::from_bytes(b"set:/\xff"))).unwrap();
        assert_eq!(raw.value.unwrap().as_bytes(), b"/\xff");
    }

    #[test]
    fn children_get_the_original_environment_back() {
        let restores = vec![
            EnvRestore {
                name: "GSK_RENDERER".into(),
                value: None,
            },
            EnvRestore {
                name: "LD_LIBRARY_PATH".into(),
                value: Some("/orig".into()),
            },
        ];
        let mut c = Command::new("true");
        apply_restores(&mut c, &restores);
        let envs: Vec<_> = c.get_envs().collect();
        let find = |n: &str| {
            envs.iter()
                .find(|(k, _)| *k == OsStr::new(n))
                .map(|(_, v)| *v)
        };
        // `Some(None)` = variable explicitly removed from the inherited environment.
        assert_eq!(find("GSK_RENDERER"), Some(None));
        assert_eq!(find("LD_LIBRARY_PATH"), Some(Some(OsStr::new("/orig"))));
        assert_eq!(find(LD_MARKER), Some(None), "the marker does not leak");
    }

    #[test]
    fn restored_environment_is_what_the_child_really_sees() {
        let restores = vec![
            EnvRestore {
                name: "MENU_TEST_ABSENT".into(),
                value: None,
            },
            EnvRestore {
                name: "MENU_TEST_KEPT".into(),
                value: Some("before".into()),
            },
        ];
        let mut c = Command::new("sh");
        c.args([
            "-c",
            "printf '%s|%s' \"${MENU_TEST_ABSENT-absent}\" \"$MENU_TEST_KEPT\"",
        ])
        .env("MENU_TEST_ABSENT", "cairo")
        .env("MENU_TEST_KEPT", "menu");
        apply_restores(&mut c, &restores);
        let out = c.output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "absent|before");
    }

    #[test]
    fn settings_commands() {
        assert_eq!(settings_cmd(""), vec!["cosmic-settings"]);
        assert_eq!(settings_cmd("sound"), vec!["cosmic-settings", "sound"]);
    }

    #[test]
    fn desktop_ids_are_validated() {
        assert!(valid_desktop_id("com.github.cosmicmaintenance.rs"));
        assert!(!valid_desktop_id("a b"));
        assert!(!valid_desktop_id("../x"));
        assert!(!valid_desktop_id(""));
        assert!(!valid_desktop_id("-h"), "taken for a gtk-launch option");
        assert!(!valid_desktop_id("--version"));
        assert!(!valid_desktop_id(".hidden"));
        assert!(!valid_desktop_id(".."));
        assert!(valid_desktop_id("a-b.c_d"), "dash and dot inside");
    }

    #[test]
    fn dark_mode_toggle() {
        assert!(!next_dark("true", None));
        assert!(next_dark("false", None));
        assert!(next_dark("", None), "unreadable file => switch to dark");
        assert!(next_dark("false", Some(true)));
        assert!(!next_dark("true", Some(false)));
    }

    #[test]
    fn which_ignores_non_executables_and_paths() {
        assert!(which_in("sh", "/nonexistent:/usr/bin:/bin"));
        assert!(!which_in("sh", "/nonexistent"));
        assert!(!which_in("../bin/sh", "/usr/bin"));
        assert!(!which_in("", "/usr/bin"));
        assert!(!which_in("passwd", "/etc"));
    }

    #[test]
    fn applications_dirs_follow_xdg_order() {
        let dirs = applications_dirs(Path::new("/h/.local/share"), "/a:/b");
        assert_eq!(
            dirs,
            vec![
                PathBuf::from("/h/.local/share/applications"),
                PathBuf::from("/a/applications"),
                PathBuf::from("/b/applications"),
            ]
        );
        let default = applications_dirs(Path::new("/h"), "");
        assert!(default.contains(&PathBuf::from("/usr/share/applications")));
    }

    #[test]
    fn set_dark_writes_cosmic_config_format() {
        let dir = std::env::temp_dir().join(format!("menu-dark-{}", std::process::id()));
        let file = dir.join("is_dark");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&file, "true").unwrap();
        common::config::save_atomic(&file, &next_dark("true", None)).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "false");
        common::config::save_atomic(&file, &next_dark("false", None)).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "true");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
