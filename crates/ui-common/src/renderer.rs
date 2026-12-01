//! Rendering engine for list and settings windows.
//!
//! The default GL/Vulkan engine of GTK4 costs, for a list window,
//! ~210 MB of RSS and ~1.2 s at first render; the software engine (Cairo) ~50 MB
//! and ~45 ms (measured on the suite's applications). Applications that
//! only show lists, cards and buttons therefore request it before GTK.

use std::ffi::OsString;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

/// `GSK_RENDERER=cairo` was set by [`prefer_software_renderer`] (not by
/// the user): child processes must not inherit it.
static FORCED: AtomicBool = AtomicBool::new(false);

/// Value of `GSK_RENDERER` to set given the current value: a value already
/// provided by the user (even empty) is always respected.
fn renderer_to_set(current: Option<OsString>) -> Option<&'static str> {
    current.is_none().then_some("cairo")
}

/// Requests the software renderer (Cairo) unless the user set
/// `GSK_RENDERER`. Call at the very start of `main`, before GTK and before any
/// thread (`set_var` is only safe then). A child process that must
/// choose its own engine removes the variable from its environment.
pub fn prefer_software_renderer() {
    if let Some(renderer) = renderer_to_set(std::env::var_os("GSK_RENDERER")) {
        std::env::set_var("GSK_RENDERER", renderer);
        FORCED.store(true, Ordering::Relaxed);
    }
}

/// Cairo was imposed by this application (not by the user): to remove
/// from the environment of the processes it launches.
pub fn software_renderer_forced() -> bool {
    FORCED.load(Ordering::Relaxed)
}

/// The renderer chosen by the application is not passed to children: an
/// on-screen keyboard or another graphical program chooses its own. No effect
/// if the user set `GSK_RENDERER` (they wanted it everywhere).
pub fn scrub_child_env(command: &mut Command) -> &mut Command {
    if software_renderer_forced() {
        command.env_remove("GSK_RENDERER");
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_users_choice_is_respected() {
        assert_eq!(renderer_to_set(None), Some("cairo"));
        assert_eq!(renderer_to_set(Some("gl".into())), None);
        assert_eq!(renderer_to_set(Some("".into())), None);
    }

    #[test]
    fn children_do_not_inherit_a_renderer_we_forced() {
        let removed = |c: &Command| {
            c.get_envs()
                .any(|(k, v)| k == "GSK_RENDERER" && v.is_none())
        };
        // Dedicated test thread: the state is private to this test process.
        let mut cmd = Command::new("true");
        scrub_child_env(&mut cmd);
        assert!(!removed(&cmd), "nothing was imposed: the environment stays");
        FORCED.store(true, Ordering::Relaxed);
        let mut cmd = Command::new("true");
        scrub_child_env(&mut cmd);
        assert!(removed(&cmd));
        FORCED.store(false, Ordering::Relaxed);
    }
}
