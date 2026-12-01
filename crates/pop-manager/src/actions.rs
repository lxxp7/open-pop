use crate::cli::{Command, Opts};
use crate::manifest::{Gen, Tool};
use crate::source::Availability;
use crate::state::{Active, ToolStatus};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RowAction {
    Install(Gen),
    Update,
    Reinstall(Gen),
    Switch(Gen),
    Remove(Gen),
    RemoveAll,
}

impl RowAction {
    pub fn command(self, tool: &str) -> (Opts, Command) {
        let key = tool.to_string();
        let with = |gen, force, all| Opts {
            gen,
            force,
            all,
            ..Opts::default()
        };
        match self {
            RowAction::Install(g) => (with(Some(g), false, false), Command::Install(key)),
            RowAction::Update => (with(None, false, false), Command::Update(Some(key))),
            RowAction::Reinstall(g) => (with(Some(g), true, false), Command::Update(Some(key))),
            RowAction::Switch(g) => (with(None, false, false), Command::Switch(key, g)),
            RowAction::Remove(g) => (with(Some(g), false, false), Command::Remove(key)),
            RowAction::RemoveAll => (with(None, false, true), Command::Remove(key)),
        }
    }

    pub fn destructive(self) -> bool {
        matches!(self, RowAction::Remove(_) | RowAction::RemoveAll)
    }

    pub fn needs_confirmation(self) -> bool {
        self.destructive() || matches!(self, RowAction::Switch(_))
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

fn installable(st: &ToolStatus, g: Gen, repo_found: bool) -> bool {
    repo_found
        && match g {
            Gen::V1 => st.v1.is_some(),
            Gen::V2 => st
                .v2
                .as_ref()
                .and_then(|s| s.availability.as_ref())
                .is_some_and(Availability::usable),
        }
}

fn is_active(st: &ToolStatus, g: Gen) -> bool {
    matches!(
        (st.active, g),
        (Active::V1, Gen::V1) | (Active::V2, Gen::V2)
    )
}

pub fn is_outdated(st: &ToolStatus) -> bool {
    Gen::ALL
        .into_iter()
        .any(|g| st.gen(g).is_some_and(|s| s.installed && s.outdated))
}

pub fn outdated_count(tools: &[ToolStatus]) -> usize {
    tools.iter().filter(|t| is_outdated(t)).count()
}

pub fn row_actions(tool: &Tool, st: &ToolStatus, repo_found: bool) -> RowActions {
    let installed: Vec<Gen> = Gen::ALL.into_iter().filter(|g| st.installed(*g)).collect();
    let has_daemon = Gen::ALL.into_iter().any(|g| !tool.services(g).is_empty());

    let primary = if installed.is_empty() {
        let first = st.recommended.unwrap_or(Gen::V2);
        [first, first.other()]
            .into_iter()
            .find(|g| installable(st, *g, repo_found))
            .map(RowAction::Install)
    } else if is_outdated(st) && repo_found {
        Some(RowAction::Update)
    } else {
        None
    };

    let mut menu = Vec::new();
    for g in Gen::ALL {
        if !tool.has(g) {
            continue;
        }
        let other_installed = st.installed(g.other());
        if st.installed(g) {
            if installable(st, g, repo_found) {
                menu.push(RowAction::Reinstall(g));
            }
            if other_installed && has_daemon && !is_active(st, g) {
                menu.push(RowAction::Switch(g));
            }
        } else if installable(st, g, repo_found) {
            if other_installed && has_daemon {
                menu.push(RowAction::Switch(g));
            } else if primary != Some(RowAction::Install(g)) {
                menu.push(RowAction::Install(g));
            }
        }
    }
    for g in installed.iter().copied() {
        menu.push(RowAction::Remove(g));
    }
    if installed.len() > 1 {
        menu.push(RowAction::RemoveAll);
    }
    RowActions { primary, menu }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::Manifest;
    use crate::state::GenState;
    use std::path::PathBuf;

    const M: &str = r#"{"tools":[
      {"key":"d","name":"D","dir":"d","install_dir":"d1","desktop_prefix":"p.d","services":["d.service"],
       "rust":{"key":"d-rs","crate":"crates/d","bin":"d","bin_env":"D_BIN","install_dir":"d2",
               "desktop_prefix":"p.d.rs","services":["d-rs.service"],"conflicts":{"services":["d.service"]}}},
      {"key":"s","name":"S","dir":"s","install_dir":"s1","desktop_prefix":"p.s","services":[],
       "rust":{"key":"s-rs","crate":"crates/s","bin":"s","bin_env":"S_BIN","install_dir":"s2",
               "desktop_prefix":"p.s.rs","services":[],"conflicts":{"services":[]}}},
      {"key":"old","name":"O","dir":"o","install_dir":"o1","desktop_prefix":"p.o","services":[]}
    ]}"#;

    fn gen_state(installed: bool, outdated: bool, usable: Option<bool>) -> GenState {
        GenState {
            installed,
            path: PathBuf::from("/x"),
            legacy_layout: false,
            version: None,
            available_version: None,
            outdated,
            units: vec![],
            running: false,
            availability: usable.map(|u| {
                if u {
                    Availability::Prebuilt {
                        path: PathBuf::from("/x"),
                    }
                } else {
                    Availability::Unavailable
                }
            }),
        }
    }

    fn status(
        tool: &Tool,
        v1: Option<GenState>,
        v2: Option<GenState>,
        active: Active,
    ) -> ToolStatus {
        let recommended = match v2.as_ref().and_then(|s| s.availability.as_ref()) {
            Some(a) if a.usable() => Some(Gen::V2),
            _ if v1.is_some() => Some(Gen::V1),
            _ => None,
        };
        ToolStatus {
            key: tool.key.clone(),
            name: tool.name.clone(),
            description: String::new(),
            category: "apps".into(),
            port_key: None,
            v1,
            v2,
            active,
            recommended,
        }
    }

    fn tools() -> Vec<Tool> {
        Manifest::parse(M).unwrap().tools
    }

    #[test]
    fn a_missing_tool_proposes_the_recommended_generation() {
        let t = tools();
        let st = status(
            &t[0],
            Some(gen_state(false, false, None)),
            Some(gen_state(false, false, Some(true))),
            Active::None,
        );
        let a = row_actions(&t[0], &st, true);
        assert_eq!(a.primary, Some(RowAction::Install(Gen::V2)));
        assert_eq!(a.menu, [RowAction::Install(Gen::V1)]);
    }

    #[test]
    fn without_a_usable_v2_the_v1_is_offered() {
        let t = tools();
        let st = status(
            &t[0],
            Some(gen_state(false, false, None)),
            Some(gen_state(false, false, Some(false))),
            Active::None,
        );
        let a = row_actions(&t[0], &st, true);
        assert_eq!(a.primary, Some(RowAction::Install(Gen::V1)));
        assert!(a.menu.is_empty(), "v2 is not installable here: {a:?}");
    }

    #[test]
    fn without_the_repository_only_removal_remains() {
        let t = tools();
        let missing = status(
            &t[0],
            Some(gen_state(false, false, None)),
            Some(gen_state(false, false, Some(true))),
            Active::None,
        );
        assert_eq!(row_actions(&t[0], &missing, false), RowActions::default());
        let installed = status(
            &t[0],
            Some(gen_state(true, true, None)),
            Some(gen_state(false, false, Some(true))),
            Active::V1,
        );
        let a = row_actions(&t[0], &installed, false);
        assert_eq!(a.primary, None);
        assert_eq!(a.menu, [RowAction::Remove(Gen::V1)]);
    }

    #[test]
    fn an_outdated_install_proposes_the_update_and_a_daemon_switch() {
        let t = tools();
        let st = status(
            &t[0],
            Some(gen_state(true, false, None)),
            Some(gen_state(true, true, Some(true))),
            Active::V2,
        );
        let a = row_actions(&t[0], &st, true);
        assert_eq!(a.primary, Some(RowAction::Update));
        assert_eq!(
            a.menu,
            [
                RowAction::Reinstall(Gen::V1),
                RowAction::Switch(Gen::V1),
                RowAction::Reinstall(Gen::V2),
                RowAction::Remove(Gen::V1),
                RowAction::Remove(Gen::V2),
                RowAction::RemoveAll,
            ],
            "v2 is already active: no switch to it"
        );
    }

    #[test]
    fn a_missing_generation_of_a_daemon_tool_is_a_switch_when_the_other_runs() {
        let t = tools();
        let st = status(
            &t[0],
            Some(gen_state(true, false, None)),
            Some(gen_state(false, false, Some(true))),
            Active::V1,
        );
        let a = row_actions(&t[0], &st, true);
        assert_eq!(a.primary, None, "up to date: no primary button");
        assert_eq!(
            a.menu,
            [
                RowAction::Reinstall(Gen::V1),
                RowAction::Switch(Gen::V2),
                RowAction::Remove(Gen::V1)
            ]
        );
    }

    #[test]
    fn a_tool_without_a_daemon_installs_the_other_generation_beside_it() {
        let t = tools();
        let st = status(
            &t[1],
            Some(gen_state(true, false, None)),
            Some(gen_state(false, false, Some(true))),
            Active::V1,
        );
        let a = row_actions(&t[1], &st, true);
        assert!(a.menu.contains(&RowAction::Install(Gen::V2)), "{a:?}");
        assert!(!a.menu.iter().any(|x| matches!(x, RowAction::Switch(_))));
    }

    #[test]
    fn a_v1_only_tool_never_offers_the_v2() {
        let t = tools();
        let st = status(&t[2], Some(gen_state(true, false, None)), None, Active::V1);
        let a = row_actions(&t[2], &st, true);
        assert_eq!(
            a.menu,
            [RowAction::Reinstall(Gen::V1), RowAction::Remove(Gen::V1)]
        );
    }

    #[test]
    fn actions_translate_to_cli_commands() {
        let (o, c) = RowAction::Install(Gen::V2).command("sync");
        assert_eq!((o.gen, c), (Some(Gen::V2), Command::Install("sync".into())));
        let (o, c) = RowAction::Reinstall(Gen::V1).command("sync");
        assert_eq!(
            (o.gen, o.force, c),
            (Some(Gen::V1), true, Command::Update(Some("sync".into())))
        );
        let (o, c) = RowAction::Switch(Gen::V1).command("sync");
        assert_eq!((o.gen, c), (None, Command::Switch("sync".into(), Gen::V1)));
        let (o, c) = RowAction::RemoveAll.command("sync");
        assert_eq!((o.all, c), (true, Command::Remove("sync".into())));
        let (o, _) = RowAction::Update.command("sync");
        assert!(!o.force && !o.all && o.gen.is_none());
    }

    #[test]
    fn only_removals_and_switches_ask_first() {
        for (a, ask, red, sources) in [
            (RowAction::Install(Gen::V2), false, false, true),
            (RowAction::Update, false, false, true),
            (RowAction::Reinstall(Gen::V1), false, false, true),
            (RowAction::Switch(Gen::V1), true, false, true),
            (RowAction::Remove(Gen::V1), true, true, false),
            (RowAction::RemoveAll, true, true, false),
        ] {
            assert_eq!(a.needs_confirmation(), ask, "{a:?}");
            assert_eq!(a.destructive(), red, "{a:?}");
            assert_eq!(a.needs_sources(), sources, "{a:?}");
        }
    }

    #[test]
    fn outdated_tools_are_counted_once() {
        let t = tools();
        let both = status(
            &t[0],
            Some(gen_state(true, true, None)),
            Some(gen_state(true, true, Some(true))),
            Active::Both,
        );
        let none = status(
            &t[1],
            Some(gen_state(false, true, None)),
            None,
            Active::None,
        );
        assert!(is_outdated(&both));
        assert!(!is_outdated(&none), "not installed: no update");
        assert_eq!(outdated_count(&[both, none]), 1);
    }
}
