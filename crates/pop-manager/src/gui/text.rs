use pop_manager::actions::{outdated_count, RowAction};
use pop_manager::job::Snapshot;
use pop_manager::manifest::Tool;
use pop_manager::source::Availability;
use pop_manager::state::{InstallState, ToolStatus};
use pop_tools_ui::i18n::tf;
use pop_tools_ui::widgets::ChipKind;

pub fn state_line_of(s: &InstallState) -> String {
    if !s.installed {
        return if matches!(s.availability, Some(Availability::Unavailable)) {
            "Unavailable here".to_string()
        } else {
            "Not installed".to_string()
        };
    }
    let mut out = String::from("Installed");
    if let Some(v) = &s.version {
        out.push(' ');
        out.push_str(v);
    }
    if s.outdated {
        match &s.available_version {
            Some(a) => out.push_str(&format!(" → {a}")),
            None => out.push_str(" (update)"),
        }
    }
    out
}

pub fn install_line(st: &ToolStatus) -> Option<String> {
    let s = Some(&st.state).filter(|s| s.installed)?;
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
    state_line_of(&st.state)
}

pub fn chips(st: &ToolStatus) -> Vec<(String, ChipKind)> {
    let mut out = vec![if st.installed() {
        ("Installed".to_string(), ChipKind::Neutral)
    } else {
        ("Not installed".to_string(), ChipKind::Neutral)
    }];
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

pub fn primary_label(action: RowAction) -> String {
    match action {
        RowAction::Update => "Update".to_string(),
        _ => "Install".to_string(),
    }
}

pub fn menu_label(action: RowAction) -> String {
    match action {
        RowAction::Install => "Install",
        RowAction::Reinstall => "Reinstall",
        RowAction::Remove => "Remove",
        RowAction::Update => "Update",
    }
    .to_string()
}

/// Full sentence appended to every remove prompt (self-contained, no fragment).
const SETTINGS_KEPT: &str = "Your settings in ~/.config are kept.";

pub fn confirm_text(tool: &Tool, action: RowAction) -> String {
    match action {
        RowAction::Remove => format!(
            "Remove {}?\n\nThe application is deleted. {SETTINGS_KEPT}",
            tool.name
        ),
        _ => String::new(),
    }
}

pub fn job_title(tool: &Tool, action: RowAction) -> String {
    let template = match action {
        RowAction::Install => "Installing — {name}",
        RowAction::Update | RowAction::Reinstall => "Updating — {name}",
        RowAction::Remove => "Removing — {name}",
    };
    tf(template, &[("name", &tool.name)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use pop_manager::manifest::Manifest;
    use std::path::PathBuf;

    fn tool() -> Tool {
        let json = r#"{"tools":[{"key":"t","name":"Tool","rust":{"key":"t-rs","crate":"crates/t","bin":"t","bin_env":"T_BIN","install_dir":"t2",
            "desktop_prefix":"p.t.rs","services":[]}}]}"#;
        Manifest::parse(json).unwrap().tools.remove(0)
    }

    fn state(
        installed: bool,
        version: Option<&str>,
        outdated: bool,
        avail: Option<&str>,
    ) -> InstallState {
        InstallState {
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

    fn status(state: InstallState) -> ToolStatus {
        ToolStatus {
            key: "t".into(),
            name: "Tool".into(),
            description: String::new(),
            category: "apps".into(),
            port_key: "t-rs".into(),
            state,
        }
    }

    #[test]
    fn state_lines_name_version_and_availability() {
        assert_eq!(
            state_line_of(&state(true, Some("0.1.0"), true, Some("0.2.0"))),
            "Installed 0.1.0 → 0.2.0"
        );
        assert_eq!(
            state_line_of(&state(true, None, true, None)),
            "Installed (update)"
        );
        assert_eq!(
            state_line_of(&state(false, None, false, None)),
            "Not installed"
        );
        let mut nope = state(false, None, false, None);
        nope.availability = Some(Availability::Unavailable);
        assert_eq!(state_line_of(&nope), "Unavailable here");
    }

    #[test]
    fn the_install_line_names_the_folder_and_flags_the_old_place() {
        let mut s = state(true, Some("1.0.0"), false, None);
        s.path = "/opt/tools/apps/sync".into();
        let st = status(s.clone());
        assert_eq!(
            install_line(&st).as_deref(),
            Some("Folder: /opt/tools/apps/sync")
        );
        s.legacy_layout = true;
        assert!(install_line(&status(s)).unwrap().contains("tidied up"));
        let none = status(state(false, None, false, None));
        assert_eq!(install_line(&none), None);
    }

    #[test]
    fn chips_show_installation_and_update() {
        let texts = |st: &ToolStatus| chips(st).into_iter().map(|c| c.0).collect::<Vec<_>>();
        assert_eq!(
            texts(&status(state(false, None, false, None))),
            ["Not installed"]
        );
        assert_eq!(
            texts(&status(state(true, None, false, None))),
            ["Installed"]
        );
        let outdated = status(state(true, Some("1"), true, Some("2")));
        assert_eq!(texts(&outdated), ["Installed", "Update available"]);
        assert_eq!(chips(&outdated)[1].1, ChipKind::Accent);
    }

    #[test]
    fn the_title_follows_error_then_repository_then_updates() {
        let mut snap = Snapshot {
            repo: Some(PathBuf::from("/r")),
            ..Snapshot::default()
        };
        assert_eq!(status_title(&snap), "Everything is up to date ✓");
        snap.tools = vec![status(state(true, None, true, None))];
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
    fn confirmations_name_the_tool() {
        let t = tool();
        let c = confirm_text(&t, RowAction::Remove);
        assert!(c.starts_with("Remove Tool?"), "{c}");
        assert!(c.contains("~/.config"));
        for a in [RowAction::Install, RowAction::Update, RowAction::Reinstall] {
            assert_eq!(confirm_text(&t, a), "", "no confirmation for {a:?}");
        }
    }

    #[test]
    fn labels_and_titles_name_the_action_and_the_tool() {
        assert_eq!(menu_label(RowAction::Remove), "Remove");
        assert_eq!(primary_label(RowAction::Update), "Update");
        assert_eq!(primary_label(RowAction::Install), "Install");
        assert_eq!(job_title(&tool(), RowAction::Install), "Installing — Tool");
        assert_eq!(job_title(&tool(), RowAction::Remove), "Removing — Tool");
        assert_eq!(category_title("apps"), "Applications");
        assert_eq!(category_title("other"), "other");
    }
}
