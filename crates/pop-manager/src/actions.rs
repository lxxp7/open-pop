use crate::cli::{Command, Opts};
use crate::source::Availability;
use crate::state::ToolStatus;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RowAction {
    Install,
    Update,
    Reinstall,
    Remove,
}

impl RowAction {
    pub fn command(self, tool: &str) -> (Opts, Command) {
        let key = tool.to_string();
        let with = |force| Opts {
            force,
            ..Opts::default()
        };
        match self {
            RowAction::Install => (with(false), Command::Install(key)),
            RowAction::Update => (with(false), Command::Update(Some(key))),
            RowAction::Reinstall => (with(true), Command::Update(Some(key))),
            RowAction::Remove => (with(false), Command::Remove(key)),
        }
    }

    pub fn destructive(self) -> bool {
        matches!(self, RowAction::Remove)
    }

    pub fn needs_confirmation(self) -> bool {
        self.destructive()
    }

    pub fn needs_sources(self) -> bool {
        !self.destructive()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowActions {
    pub primary: Option<RowAction>,
    pub menu: Vec<RowAction>,
}

fn installable(st: &ToolStatus, repo_found: bool) -> bool {
    repo_found
        && st
            .state
            .availability
            .as_ref()
            .is_some_and(Availability::usable)
}

pub fn is_outdated(st: &ToolStatus) -> bool {
    st.state.installed && st.state.outdated
}

pub fn outdated_count(tools: &[ToolStatus]) -> usize {
    tools.iter().filter(|t| is_outdated(t)).count()
}

pub fn row_actions(st: &ToolStatus, repo_found: bool) -> RowActions {
    let can_install = installable(st, repo_found);
    let mut menu = Vec::new();
    let primary = if !st.installed() {
        can_install.then_some(RowAction::Install)
    } else {
        if can_install {
            menu.push(RowAction::Reinstall);
        }
        menu.push(RowAction::Remove);
        (is_outdated(st) && repo_found).then_some(RowAction::Update)
    };
    RowActions { primary, menu }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::InstallState;
    use std::path::PathBuf;

    fn state(installed: bool, outdated: bool, usable: bool) -> ToolStatus {
        ToolStatus {
            key: "d".into(),
            name: "D".into(),
            description: String::new(),
            category: "apps".into(),
            port_key: "d-rs".into(),
            state: InstallState {
                installed,
                path: PathBuf::from("/x"),
                legacy_layout: false,
                version: None,
                available_version: None,
                outdated,
                units: vec![],
                running: false,
                availability: Some(if usable {
                    Availability::Prebuilt {
                        path: PathBuf::from("/x"),
                    }
                } else {
                    Availability::Unavailable
                }),
            },
        }
    }

    #[test]
    fn a_missing_tool_proposes_the_installation() {
        let a = row_actions(&state(false, false, true), true);
        assert_eq!(a.primary, Some(RowAction::Install));
        assert!(a.menu.is_empty());
    }

    #[test]
    fn a_missing_tool_that_cannot_be_installed_here_offers_nothing() {
        assert_eq!(
            row_actions(&state(false, false, false), true),
            RowActions::default()
        );
    }

    #[test]
    fn without_the_repository_only_removal_remains() {
        let missing = state(false, false, true);
        assert_eq!(row_actions(&missing, false), RowActions::default());
        let a = row_actions(&state(true, true, true), false);
        assert_eq!(a.primary, None);
        assert_eq!(a.menu, [RowAction::Remove]);
    }

    #[test]
    fn an_outdated_install_proposes_the_update() {
        let a = row_actions(&state(true, true, true), true);
        assert_eq!(a.primary, Some(RowAction::Update));
        assert_eq!(a.menu, [RowAction::Reinstall, RowAction::Remove]);
    }

    #[test]
    fn an_up_to_date_install_has_no_primary_button() {
        let a = row_actions(&state(true, false, true), true);
        assert_eq!(a.primary, None);
        assert_eq!(a.menu, [RowAction::Reinstall, RowAction::Remove]);
    }

    #[test]
    fn actions_translate_to_cli_commands() {
        let (_, c) = RowAction::Install.command("sync");
        assert_eq!(c, Command::Install("sync".into()));
        let (o, c) = RowAction::Reinstall.command("sync");
        assert_eq!((o.force, c), (true, Command::Update(Some("sync".into()))));
        let (_, c) = RowAction::Remove.command("sync");
        assert_eq!(c, Command::Remove("sync".into()));
        let (o, _) = RowAction::Update.command("sync");
        assert!(!o.force);
    }

    #[test]
    fn only_removals_ask_first() {
        for (a, ask, red, sources) in [
            (RowAction::Install, false, false, true),
            (RowAction::Update, false, false, true),
            (RowAction::Reinstall, false, false, true),
            (RowAction::Remove, true, true, false),
        ] {
            assert_eq!(a.needs_confirmation(), ask, "{a:?}");
            assert_eq!(a.destructive(), red, "{a:?}");
            assert_eq!(a.needs_sources(), sources, "{a:?}");
        }
    }

    #[test]
    fn outdated_tools_are_counted_once() {
        let outdated = state(true, true, true);
        let none = state(false, true, true);
        assert!(is_outdated(&outdated));
        assert!(!is_outdated(&none), "not installed: no update");
        assert_eq!(outdated_count(&[outdated, none]), 1);
    }
}
