use pop_manager::actions::{outdated_count, RowAction};
use pop_manager::job::Snapshot;
use pop_manager::manifest::{Gen, Tool};
use pop_manager::source::Availability;
use pop_manager::state::{Active, GenState, ToolStatus};
use pop_tools_ui::i18n::tf;
use pop_tools_ui::widgets::ChipKind;

pub fn gen_name(g: Gen) -> &'static str {
    match g {
        Gen::V1 => "v1 (Python)",
        Gen::V2 => "v2 (Rust)",
    }
}

pub fn gen_line(g: Gen, s: &GenState) -> String {
    let name = gen_name(g);
    if !s.installed {
        let why = if matches!(s.availability, Some(Availability::Unavailable)) {
            "unavailable here".to_string()
        } else {
            "not installed".to_string()
        };
        return format!("{name}: {why}");
    }
    let mut out = format!("{name}: installed");
    if let Some(v) = &s.version {
        out.push(' ');
        out.push_str(v);
    }
    if s.outdated {
        match &s.available_version {
            Some(a) => out.push_str(&format!(" → {a}")),
            None => {
                out.push(' ');
                out.push_str("(update)");
            }
        }
    }
    out
}

pub fn install_line(st: &ToolStatus) -> Option<String> {
    let s = st.v2.as_ref().filter(|s| s.installed)?;
    let dir = common::xdg::tilde(&s.path);
    Some(if s.legacy_layout {
        tf(
            "Folder: {dir} (old location: to be tidied up)",
            &[("dir", &dir)],
        )
    } else {
        tf("Folder: {dir}", &[("dir", &dir)])
    })
}

pub fn state_line(st: &ToolStatus) -> String {
    Gen::ALL
        .into_iter()
        .filter_map(|g| st.gen(g).map(|s| gen_line(g, s)))
        .collect::<Vec<_>>()
        .join("  ·  ")
}

pub fn chips(st: &ToolStatus) -> Vec<(String, ChipKind)> {
    let mut out = Vec::new();
    let installed = Gen::ALL.into_iter().filter(|g| st.installed(*g)).count();
    out.push(if installed == 0 {
        ("Not installed".to_string(), ChipKind::Neutral)
    } else {
        ("Installed".to_string(), ChipKind::Neutral)
    });
    if installed == 2 {
        let active = match st.active {
            Active::V1 => Some("v1"),
            Active::V2 => Some("v2"),
            Active::Both | Active::None => None,
        };
        if let Some(g) = active {
            out.push((tf("{gen} active", &[("gen", g)]), ChipKind::Neutral));
        }
    }
    if pop_manager::actions::is_outdated(st) {
        out.push(("Update available".to_string(), ChipKind::Accent));
    }
    out
}

pub fn status_title(snap: &Snapshot) -> String {
    if snap.error.is_some() {
        return "Catalogue unreadable".to_string();
    }
    if snap.repo.is_none() {
        return "Repository not found".to_string();
    }
    match outdated_count(&snap.tools) {
        0 => "Everything is up to date ✓".to_string(),
        n => tf("{n} update(s) available", &[("n", &n.to_string())]),
    }
}

pub fn hint(snap: &Snapshot) -> Option<String> {
    if snap.error.is_some() {
        return None;
    }
    if snap.warning.is_some() {
        return Some("Offline? The repository could not be fetched: the state shown is that of the local copy.".to_string());
    }
    match &snap.repo {
        Some(root) if !snap.tools_home.as_os_str().is_empty() => Some(format!(
            "{}  ·  {}",
            common::xdg::tilde(&snap.tools_home),
            common::xdg::tilde(root)
        )),
        Some(root) => Some(common::xdg::tilde(root)),
        None => {
            Some("Built-in catalogue: nothing can be installed without the repository.".to_string())
        }
    }
}

pub fn category_title(category: &str) -> String {
    match category {
        "apps" => "Applications".to_string(),
        "rust" => "Rust versions".to_string(),
        other => other.to_string(),
    }
}

fn multi(tool: &Tool) -> bool {
    tool.v1.is_some() && tool.v2.is_some()
}

pub fn primary_label(action: RowAction) -> String {
    match action {
        RowAction::Update => "Update".to_string(),
        _ => "Install".to_string(),
    }
}

pub fn menu_label(tool: &Tool, action: RowAction) -> String {
    let with = |template: &str, g: Gen| tf(template, &[("gen", gen_name(g))]);
    match action {
        RowAction::Install(g) => with("Install {gen}", g),
        RowAction::Reinstall(g) => with("Reinstall {gen}", g),
        RowAction::Switch(g) => with("Switch to {gen}", g),
        RowAction::Remove(g) if multi(tool) => with("Remove {gen}", g),
        RowAction::Remove(_) => "Remove".to_string(),
        RowAction::RemoveAll => "Remove both versions".to_string(),
        RowAction::Update => "Update".to_string(),
    }
}

/// Full sentence appended to every remove prompt (self-contained, no fragment).
const SETTINGS_KEPT: &str = "Your settings in ~/.config are kept.";

pub fn confirm_text(tool: &Tool, action: RowAction) -> String {
    let name = tool.name.as_str();
    match action {
        RowAction::RemoveAll => format!(
            "Remove both versions of {name}?\n\nThe applications are deleted. {SETTINGS_KEPT}"
        ),
        RowAction::Remove(g) if multi(tool) => {
            let gen = gen_name(g);
            format!("Remove {gen} from {name}?\n\nThe application is deleted. {SETTINGS_KEPT}")
        }
        RowAction::Remove(_) => {
            format!("Remove {name}?\n\nThe application is deleted. {SETTINGS_KEPT}")
        }
        RowAction::Switch(g) => tf(
            "Switch {name} to {gen}?\n\nThe active version is turned off (its files are kept) and {gen} takes over; it is installed if missing.",
            &[("name", name), ("gen", gen_name(g))],
        ),
        _ => String::new(),
    }
}

pub fn job_title(tool: &Tool, action: RowAction) -> String {
    let template = match action {
        RowAction::Install(_) => "Installing — {name}",
        RowAction::Update | RowAction::Reinstall(_) => "Updating — {name}",
        RowAction::Switch(_) => "Switching — {name}",
        RowAction::Remove(_) | RowAction::RemoveAll => "Removing — {name}",
    };
    tf(template, &[("name", &tool.name)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use pop_manager::manifest::Manifest;
    use std::path::PathBuf;

    fn tool(both: bool) -> Tool {
        let rust = r#","rust":{"key":"t-rs","crate":"crates/t","bin":"t","bin_env":"T_BIN","install_dir":"t2",
            "desktop_prefix":"p.t.rs","services":[],"conflicts":{"services":[]}}"#;
        let json = format!(
            r#"{{"tools":[{{"key":"t","name":"Tool","dir":"t","install_dir":"t1","desktop_prefix":"p.t","services":[]{}}}]}}"#,
            if both { rust } else { "" }
        );
        Manifest::parse(&json).unwrap().tools.remove(0)
    }

    fn gen(
        installed: bool,
        version: Option<&str>,
        outdated: bool,
        avail: Option<&str>,
    ) -> GenState {
        GenState {
            installed,
            path: PathBuf::from("/x"),
            legacy_layout: false,
            version: version.map(String::from),
            available_version: avail.map(String::from),
            outdated,
            units: vec![],
            running: false,
            availability: None,
        }
    }

    fn status(v1: Option<GenState>, v2: Option<GenState>, active: Active) -> ToolStatus {
        ToolStatus {
            key: "t".into(),
            name: "Tool".into(),
            description: String::new(),
            category: "apps".into(),
            port_key: None,
            v1,
            v2,
            active,
            recommended: None,
        }
    }

    #[test]
    fn generation_lines_name_version_and_availability() {
        assert_eq!(
            gen_line(Gen::V2, &gen(true, Some("0.1.0"), true, Some("0.2.0"))),
            "v2 (Rust): installed 0.1.0 → 0.2.0"
        );
        assert_eq!(
            gen_line(Gen::V1, &gen(true, None, true, None)),
            "v1 (Python): installed (update)"
        );
        assert_eq!(
            gen_line(Gen::V1, &gen(false, None, false, None)),
            "v1 (Python): not installed"
        );
        let mut nope = gen(false, None, false, None);
        nope.availability = Some(Availability::Unavailable);
        assert_eq!(gen_line(Gen::V2, &nope), "v2 (Rust): unavailable here");
    }

    #[test]
    fn the_install_line_names_the_folder_and_flags_the_old_place() {
        let mut v2 = gen(true, Some("1.0.0"), false, None);
        v2.path = "/opt/tools/apps/sync".into();
        let st = status(None, Some(v2.clone()), Active::V2);
        assert_eq!(
            install_line(&st).as_deref(),
            Some("Folder: /opt/tools/apps/sync")
        );
        v2.legacy_layout = true;
        let st = status(None, Some(v2), Active::V2);
        assert!(install_line(&st).unwrap().contains("tidied up"));
        let none = status(None, Some(gen(false, None, false, None)), Active::None);
        assert_eq!(install_line(&none), None);
    }

    #[test]
    fn the_state_line_lists_only_the_generations_the_tool_has() {
        let only_v1 = status(Some(gen(true, None, false, None)), None, Active::V1);
        assert_eq!(state_line(&only_v1), "v1 (Python): installed");
        let both = status(
            Some(gen(true, None, false, None)),
            Some(gen(false, None, false, None)),
            Active::V1,
        );
        assert_eq!(
            state_line(&both),
            "v1 (Python): installed  ·  v2 (Rust): not installed"
        );
    }

    #[test]
    fn chips_show_the_active_generation_only_when_both_are_installed() {
        let texts = |st: &ToolStatus| chips(st).into_iter().map(|c| c.0).collect::<Vec<_>>();
        let none = status(Some(gen(false, None, false, None)), None, Active::None);
        assert_eq!(texts(&none), ["Not installed"]);
        let one = status(Some(gen(true, None, false, None)), None, Active::V1);
        assert_eq!(texts(&one), ["Installed"]);
        let both = status(
            Some(gen(true, None, false, None)),
            Some(gen(true, Some("1"), true, Some("2"))),
            Active::V2,
        );
        assert_eq!(texts(&both), ["Installed", "v2 active", "Update available"]);
        assert_eq!(chips(&both)[2].1, ChipKind::Accent);
    }

    #[test]
    fn the_title_follows_error_then_repository_then_updates() {
        let mut snap = Snapshot {
            repo: Some(PathBuf::from("/r")),
            ..Snapshot::default()
        };
        assert_eq!(status_title(&snap), "Everything is up to date ✓");
        snap.tools = vec![status(Some(gen(true, None, true, None)), None, Active::V1)];
        assert_eq!(status_title(&snap), "1 update(s) available");
        snap.repo = None;
        assert_eq!(status_title(&snap), "Repository not found");
        snap.error = Some("x".into());
        assert_eq!(status_title(&snap), "Catalogue unreadable");
    }

    #[test]
    fn the_hint_says_where_the_state_comes_from() {
        let mut snap = Snapshot {
            repo: Some(PathBuf::from("/opt/repo")),
            ..Snapshot::default()
        };
        assert_eq!(hint(&snap).as_deref(), Some("/opt/repo"));
        snap.tools_home = "/opt/tools".into();
        assert_eq!(hint(&snap).as_deref(), Some("/opt/tools  ·  /opt/repo"));
        snap.tools_home = Default::default();
        snap.warning = Some("fatal".into());
        assert!(hint(&snap).unwrap().starts_with("Offline"));
        snap.repo = None;
        snap.warning = None;
        assert!(hint(&snap).unwrap().starts_with("Built-in catalogue"));
        snap.error = Some("e".into());
        assert_eq!(hint(&snap), None);
    }

    #[test]
    fn confirmations_name_the_tool_and_the_generation() {
        let both = tool(true);
        let c = confirm_text(&both, RowAction::Remove(Gen::V2));
        assert!(c.starts_with("Remove v2 (Rust) from Tool?"), "{c}");
        assert!(c.contains("~/.config"));
        let c = confirm_text(&both, RowAction::Switch(Gen::V1));
        assert!(c.starts_with("Switch Tool to v1 (Python)?"), "{c}");
        assert!(c.contains("v1 (Python) takes over"), "{c}");
        let solo = tool(false);
        assert!(confirm_text(&solo, RowAction::Remove(Gen::V1)).starts_with("Remove Tool?"));
        assert!(
            confirm_text(&both, RowAction::RemoveAll).starts_with("Remove both versions of Tool")
        );
        for a in [
            RowAction::Install(Gen::V1),
            RowAction::Update,
            RowAction::Reinstall(Gen::V1),
        ] {
            assert_eq!(confirm_text(&both, a), "", "no confirmation for {a:?}");
        }
    }

    #[test]
    fn menu_labels_drop_the_generation_for_a_single_generation_tool() {
        let both = tool(true);
        assert_eq!(
            menu_label(&both, RowAction::Remove(Gen::V1)),
            "Remove v1 (Python)"
        );
        assert_eq!(
            menu_label(&both, RowAction::Switch(Gen::V2)),
            "Switch to v2 (Rust)"
        );
        assert_eq!(
            menu_label(&tool(false), RowAction::Remove(Gen::V1)),
            "Remove"
        );
        assert_eq!(primary_label(RowAction::Update), "Update");
        assert_eq!(primary_label(RowAction::Install(Gen::V2)), "Install");
    }

    #[test]
    fn titles_name_the_tool_and_categories_are_grouped_by_name() {
        assert_eq!(
            job_title(&tool(true), RowAction::Install(Gen::V2)),
            "Installing — Tool"
        );
        assert_eq!(
            job_title(&tool(true), RowAction::RemoveAll),
            "Removing — Tool"
        );
        assert_eq!(category_title("apps"), "Applications");
        assert_eq!(category_title("other"), "other");
    }
}
