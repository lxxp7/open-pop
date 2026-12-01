//! Catalogue of cleanup tasks and construction of the steps.

use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sizer {
    DuAbs(&'static str),
    DuHome(&'static str),
    Trash,
    Journal,
    /// No a priori computation ("computed during the cleanup").
    Deferred,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Shell command run **as root**, merged with the others into a
    /// single `pkexec sh -c "a ; b"`.
    Root(&'static str),
    /// Command run as is (unprivileged), output shown live.
    Cmd(&'static [&'static str]),
    UserCache,
    Trash,
}

#[derive(Debug, Clone, Copy)]
pub struct Task {
    pub key: &'static str,
    pub title: &'static str,
    pub desc: &'static str,
    pub sizer: Sizer,
    pub action: Action,
}

impl Task {
    /// `true` if ticked by default. Never for the trash, which holds personal data.
    pub fn checked_by_default(&self) -> bool {
        self.key != "trash"
    }
}

pub const TASKS: &[Task] = &[
    Task {
        key: "apt_cache",
        title: "APT package cache",
        desc: "Downloaded packages, already installed. Re-downloaded if needed.",
        sizer: Sizer::DuAbs("/var/cache/apt/archives"),
        action: Action::Root("apt-get clean"),
    },
    Task {
        key: "journals",
        title: "System logs",
        desc: "Keeps the last 50 MB of logs.",
        sizer: Sizer::Journal,
        action: Action::Root("journalctl --vacuum-size=50M"),
    },
    Task {
        key: "orphans",
        title: "Orphaned packages",
        desc: "Dependencies no program needs anymore.",
        sizer: Sizer::Deferred,
        action: Action::Root("apt-get autoremove --purge -y"),
    },
    Task {
        key: "flatpak",
        title: "Unused Flatpak runtimes",
        desc: "Runtimes no installed application depends on.",
        sizer: Sizer::Deferred,
        action: Action::Cmd(&["flatpak", "uninstall", "--unused", "-y"]),
    },
    Task {
        key: "user_cache",
        title: "User cache",
        desc: "~/.cache — regenerates by itself (browsers, thumbnails…).",
        sizer: Sizer::DuHome(".cache"),
        action: Action::UserCache,
    },
    Task {
        key: "trash",
        title: "Trash",
        desc: "⚠ These are YOUR files. Permanent deletion.",
        sizer: Sizer::Trash,
        action: Action::Trash,
    },
];

pub fn sizer_path(sizer: Sizer) -> Option<PathBuf> {
    match sizer {
        Sizer::DuAbs(p) => Some(PathBuf::from(p)),
        Sizer::DuHome(p) => Some(common::xdg::home().join(p)),
        Sizer::Trash => Some(crate::clean::trash_dir()),
        _ => None,
    }
}

/// The checked tasks (`checked[i]` matches `TASKS[i]`). A missing
/// value means "unchecked": no task is ever added by default.
pub fn select(checked: &[bool]) -> Vec<&'static Task> {
    TASKS
        .iter()
        .enumerate()
        .filter(|(i, _)| checked.get(*i).copied().unwrap_or(false))
        .map(|(_, t)| t)
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Command { argv: Vec<String>, label: String },
    UserCache,
    Trash,
}

/// Groups root commands in a single `pkexec sh -c "a ; b"`, then adds the unprivileged tasks.
pub fn build_steps(chosen: &[&Task]) -> Vec<Step> {
    let mut steps = Vec::new();

    let root_cmds: Vec<&str> = chosen
        .iter()
        .filter_map(|t| match t.action {
            Action::Root(c) => Some(c),
            _ => None,
        })
        .collect();
    if !root_cmds.is_empty() {
        let joined = root_cmds.join(" ; ");
        steps.push(Step::Command {
            argv: vec!["pkexec".into(), "sh".into(), "-c".into(), joined.clone()],
            label: joined,
        });
    }

    for t in chosen {
        match t.action {
            Action::Root(_) => {}
            Action::Cmd(argv) => steps.push(Step::Command {
                argv: argv.iter().map(|s| s.to_string()).collect(),
                label: argv.join(" "),
            }),
            Action::UserCache => steps.push(Step::UserCache),
            Action::Trash => steps.push(Step::Trash),
        }
    }
    steps
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(key: &str) -> &'static Task {
        TASKS.iter().find(|t| t.key == key).unwrap()
    }

    #[test]
    fn catalog_has_six_tasks_in_v1_order() {
        assert_eq!(TASKS.len(), 6);
        let keys: Vec<&str> = TASKS.iter().map(|t| t.key).collect();
        assert_eq!(
            keys,
            [
                "apt_cache",
                "journals",
                "orphans",
                "flatpak",
                "user_cache",
                "trash"
            ]
        );
    }

    #[test]
    fn trash_is_not_checked_by_default() {
        assert!(!task("trash").checked_by_default());
        assert!(task("apt_cache").checked_by_default());
    }

    #[test]
    fn root_commands_are_merged_into_one_pkexec() {
        let chosen = [
            task("apt_cache"),
            task("journals"),
            task("flatpak"),
            task("trash"),
        ];
        let steps = build_steps(&chosen);
        // 1 merged pkexec + flatpak + trash
        assert_eq!(steps.len(), 3);
        match &steps[0] {
            Step::Command { argv, label } => {
                assert_eq!(argv[0], "pkexec");
                assert_eq!(argv[1], "sh");
                assert_eq!(argv[2], "-c");
                assert_eq!(argv[3], "apt-get clean ; journalctl --vacuum-size=50M");
                assert_eq!(label, "apt-get clean ; journalctl --vacuum-size=50M");
            }
            _ => panic!("expected a pkexec command"),
        }
        assert!(matches!(&steps[1], Step::Command { argv, .. } if argv[0] == "flatpak"));
        assert_eq!(steps[2], Step::Trash);
    }

    #[test]
    fn select_follows_the_checked_flags_in_catalog_order() {
        let keys = |c: &[bool]| select(c).iter().map(|t| t.key).collect::<Vec<_>>();
        assert_eq!(
            keys(&[true, false, false, false, true, false]),
            ["apt_cache", "user_cache"]
        );
        assert!(keys(&[false; 6]).is_empty());
        // List too short: the rest is unchecked, never checked by default.
        assert_eq!(keys(&[true]), ["apt_cache"]);
    }

    #[test]
    fn confirmed_selection_is_frozen_against_later_changes() {
        // What the confirmation box shows, then runs.
        let mut flags = [true, false, false, false, false, false];
        let chosen = select(&flags);
        // The user checks "Trash" and "Cache" with the box open.
        flags[4] = true;
        flags[5] = true;
        let steps = build_steps(&chosen);
        assert_eq!(steps.len(), 1);
        assert!(!steps.contains(&Step::Trash));
        assert!(!steps.contains(&Step::UserCache));
        // A new selection, on the other hand, sees them.
        assert!(build_steps(&select(&flags)).contains(&Step::Trash));
    }

    #[test]
    fn no_root_selection_has_no_pkexec() {
        let chosen = [task("flatpak"), task("user_cache")];
        let steps = build_steps(&chosen);
        assert_eq!(steps.len(), 2);
        assert!(matches!(&steps[0], Step::Command { argv, .. } if argv[0] == "flatpak"));
        assert_eq!(steps[1], Step::UserCache);
    }
}
