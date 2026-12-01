//! Installed-app discovery and install / uninstall plans.
//!
//! Scan goes through `gio::AppInfo::all()`; `gio-rs` does not expose
//! `DesktopAppInfo`, so an index of the `.desktop` files (Categories, X-Flatpak,
//! X-SnapInstanceName, path) is rebuilt from the same directories as GIO and
//! joined by id (relative path under `applications/`, `/` replaced by `-`).

use gtk::gio;
use gtk::glib;
use gtk::prelude::*;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const CATEGORY_ORDER: &[(&str, &str)] = &[
    ("Network", "Internet"),
    ("Office", "Office"),
    ("Development", "Development"),
    ("Graphics", "Graphics"),
    ("AudioVideo", "Multimedia"),
    ("Game", "Games"),
    ("Education", "Education"),
    ("Science", "Science"),
    ("System", "System"),
    ("Settings", "Settings"),
    ("Utility", "Accessories"),
];

pub const OTHER_LABEL: &str = "Others";

pub fn primary_category(cats: &[&str]) -> String {
    for (key, label) in CATEGORY_ORDER {
        if cats.contains(key) {
            return label.to_string();
        }
        if *key == "AudioVideo" && (cats.contains(&"Audio") || cats.contains(&"Video")) {
            return label.to_string();
        }
    }
    OTHER_LABEL.to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Flatpak,
    Snap,
    Apt,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::Flatpak => "flatpak",
            Source::Snap => "snap",
            Source::Apt => "apt",
        }
    }
}

#[derive(Debug, Clone)]
pub enum UninstallPlan {
    Command { argv: Vec<String>, desc: String },
    LocalFile(String),
}

#[derive(Clone)]
pub struct AppEntry {
    pub id: String,
    pub name: String,
    pub name_lower: String,
    pub filename: String,
    pub category: String,
    pub source: Source,
    pub source_ref: Option<String>,
    pub info: gio::AppInfo,
}

impl AppEntry {
    fn from_info(info: gio::AppInfo, meta: Option<&DesktopMeta>) -> Option<AppEntry> {
        let id = info.id()?.to_string();
        let name = {
            let display = info.display_name().to_string();
            if display.is_empty() {
                id.clone()
            } else {
                display
            }
        };
        let filename = meta.map(|m| m.filename.clone()).unwrap_or_default();
        let cats: Vec<&str> = meta
            .map(|m| m.categories.iter().map(String::as_str).collect())
            .unwrap_or_default();
        let category = primary_category(&cats);
        let (source, source_ref) = detect_source(meta, &filename);
        Some(AppEntry {
            name_lower: name.to_lowercase(),
            id,
            name,
            filename,
            category,
            source,
            source_ref,
            info,
        })
    }

    pub fn uninstall_plan(&self) -> UninstallPlan {
        uninstall_plan_for(self.source, self.source_ref.as_deref(), &self.filename)
    }
}

/// Unique valid owner of a file, from the output of `dpkg -S`.
///
/// Format: `package[:arch][, other-package]: /path`. Returns `None` for any
/// ambiguous output (several lines, several packages) or a name that does not
/// follow Debian naming rules: that name ends up in `pkexec apt-get remove -y`.
pub fn parse_dpkg_owner(stdout: &str) -> Option<String> {
    let mut lines = stdout.lines().map(str::trim).filter(|l| {
        !l.is_empty() && !l.starts_with("diversion by") && !l.starts_with("local diversion")
    });
    let line = lines.next()?;
    if lines.next().is_some() {
        return None;
    }
    let (owners, _path) = line.split_once(": ")?;
    let mut names = owners.split(", ");
    let owner = names.next()?;
    if names.next().is_some() {
        return None;
    }
    // Architecture qualifier (`libfoo:amd64`): the bare name is enough.
    let name = owner.split(':').next()?.trim();
    crate::menu::search::valid_apt_name(name).then(|| name.to_string())
}

pub fn resolve_apt_package_for(filename: &str) -> Option<String> {
    if filename.is_empty() {
        return None;
    }
    let out = common::process::run("dpkg", &["-S", filename], Duration::from_secs(10)).ok()?;
    if !out.ok() {
        return None;
    }
    parse_dpkg_owner(&out.stdout)
}

/// Uninstall plan from plain data only (no `AppInfo`), so it can be
/// used from a worker thread: `AppEntry` is not `Send`.
pub fn uninstall_plan_for(
    source: Source,
    source_ref: Option<&str>,
    filename: &str,
) -> UninstallPlan {
    let r = source_ref.unwrap_or_default().to_string();
    match source {
        Source::Flatpak => UninstallPlan::Command {
            argv: vec!["flatpak".into(), "uninstall".into(), "-y".into(), r.clone()],
            desc: format!("flatpak uninstall {r}"),
        },
        Source::Snap => UninstallPlan::Command {
            argv: vec!["pkexec".into(), "snap".into(), "remove".into(), r.clone()],
            desc: format!("snap remove {r}"),
        },
        Source::Apt => match resolve_apt_package_for(filename) {
            Some(pkg) => UninstallPlan::Command {
                argv: vec![
                    "pkexec".into(),
                    "apt-get".into(),
                    "remove".into(),
                    "-y".into(),
                    pkg.clone(),
                ],
                desc: format!("apt-get remove {pkg}"),
            },
            None => UninstallPlan::LocalFile(filename.to_string()),
        },
    }
}

fn detect_source(meta: Option<&DesktopMeta>, filename: &str) -> (Source, Option<String>) {
    let flatpak_id = meta.and_then(|m| m.flatpak.clone());
    if flatpak_id.is_some() || filename.contains("/flatpak/") {
        let appid = flatpak_id.unwrap_or_else(|| {
            Path::new(filename)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
                .trim_end_matches(".desktop")
                .to_string()
        });
        return (Source::Flatpak, Some(appid));
    }
    let snap_name = meta.and_then(|m| m.snap.clone());
    if snap_name.is_some() || filename.contains("/snapd/") || filename.starts_with("/snap/") {
        let name = snap_name.unwrap_or_else(|| {
            Path::new(filename)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
                .split('_')
                .next()
                .unwrap_or_default()
                .to_string()
        });
        return (Source::Snap, Some(name));
    }
    (Source::Apt, None)
}

#[derive(Debug, Clone, Default)]
pub struct DesktopMeta {
    pub filename: String,
    pub categories: Vec<String>,
    pub flatpak: Option<String>,
    pub snap: Option<String>,
}

fn applications_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![glib::user_data_dir().join("applications")];
    dirs.extend(
        glib::system_data_dirs()
            .into_iter()
            .map(|d| d.join("applications")),
    );
    dirs
}

/// Extracts the four useful keys of the `[Desktop Entry]` group.
///
/// Deliberately minimal parsing: these keys have no localized value or
/// escaping in practice, and a full `KeyFile` would cost a second
/// parser where GIO already ran one.
fn parse_desktop(text: &str, filename: String) -> DesktopMeta {
    let mut meta = DesktopMeta {
        filename,
        ..Default::default()
    };
    let mut in_entry = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "Categories" => {
                meta.categories = value
                    .trim_matches(';')
                    .split(';')
                    .filter(|c| !c.is_empty())
                    .map(str::to_string)
                    .collect();
            }
            "X-Flatpak" if !value.is_empty() => meta.flatpak = Some(value.to_string()),
            "X-SnapInstanceName" if !value.is_empty() => meta.snap = Some(value.to_string()),
            _ => {}
        }
    }
    meta
}

fn index_dir(dir: &Path, prefix: &str, out: &mut BTreeMap<String, DesktopMeta>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        if path.is_dir() {
            // The GIO id of a `.desktop` in a subfolder replaces
            // separators with `-` (`kde/foo.desktop` -> `kde-foo.desktop`).
            index_dir(&path, &format!("{prefix}{name}-"), out);
            continue;
        }
        if !name.ends_with(".desktop") {
            continue;
        }
        let id = format!("{prefix}{name}");
        if out.contains_key(&id) {
            continue; // the first directory wins, like GIO
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        out.insert(
            id,
            parse_desktop(&text, path.to_string_lossy().into_owned()),
        );
    }
}

pub fn desktop_index() -> BTreeMap<String, DesktopMeta> {
    let mut out = BTreeMap::new();
    for dir in applications_dirs() {
        index_dir(&dir, "", &mut out);
    }
    out
}

/// The `.desktop` index (reads ~200 files, no GObject) is
/// built on a worker thread while the main thread loads
/// the `AppInfo`s, which cannot leave that thread: `gio-rs` does not
/// declare them `Send`.
pub fn scan() -> BTreeMap<String, AppEntry> {
    let indexer = std::thread::spawn(desktop_index);
    let all = gio::AppInfo::all();
    let index = indexer.join().unwrap_or_default();
    let mut out = BTreeMap::new();
    for info in all {
        if !info.should_show() {
            continue;
        }
        let meta = info.id().and_then(|id| index.get(id.as_str()));
        if let Some(entry) = AppEntry::from_info(info, meta) {
            out.insert(entry.id.clone(), entry);
        }
    }
    out
}

pub fn install_plan(path: &str) -> Option<(Vec<String>, String)> {
    let p = Path::new(path);
    let ext = p
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let base = p
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    match ext.as_str() {
        "deb" => Some((
            vec![
                "pkexec".into(),
                "apt-get".into(),
                "install".into(),
                "-y".into(),
                path.into(),
            ],
            format!("apt-get install {base}"),
        )),
        "flatpak" | "flatpakref" => Some((
            vec!["flatpak".into(), "install".into(), "-y".into(), path.into()],
            format!("flatpak install {base}"),
        )),
        "snap" => Some((
            vec![
                "pkexec".into(),
                "snap".into(),
                "install".into(),
                "--dangerous".into(),
                path.into(),
            ],
            format!("snap install {base}"),
        )),
        _ => None,
    }
}

/// Packages that the `apt-get -s remove` simulation would remove **in addition to**
/// `pkg` (dependents). Empty if the simulation fails: the confirmation then
/// shows no warning.
pub fn apt_extra_removals(pkg: &str) -> Vec<String> {
    match common::process::run("apt-get", &["-s", "remove", pkg], Duration::from_secs(20)) {
        Ok(out) if out.ok() => parse_simulated_removals(&out.stdout, pkg),
        _ => Vec::new(),
    }
}

fn parse_simulated_removals(stdout: &str, pkg: &str) -> Vec<String> {
    stdout
        .lines()
        .filter_map(|l| l.strip_prefix("Remv "))
        .filter_map(|l| l.split_whitespace().next())
        .filter(|name| name.split(':').next() != Some(pkg))
        .map(str::to_string)
        .collect()
}

/// Extension with its leading dot, or `?` if absent.
pub fn display_extension(path: &str) -> String {
    Path::new(path)
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_else(|| "?".to_string())
}

pub fn system_update_steps() -> Vec<(Vec<String>, String)> {
    vec![
        (
            vec!["pkexec".into(), "apt-get".into(), "update".into()],
            "apt-get update".to_string(),
        ),
        (
            vec![
                "pkexec".into(),
                "apt-get".into(),
                "upgrade".into(),
                "-y".into(),
            ],
            "apt-get upgrade -y".to_string(),
        ),
        (
            vec!["flatpak".into(), "update".into(), "-y".into()],
            "flatpak update -y".to_string(),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpkg_owner_must_be_single_and_valid() {
        let f = "/usr/share/applications/vlc.desktop";
        assert_eq!(
            parse_dpkg_owner(&format!("vlc: {f}\n")),
            Some("vlc".to_string())
        );
        assert_eq!(
            parse_dpkg_owner(&format!("libstdc++6:amd64: {f}\n")),
            Some("libstdc++6".to_string())
        );
        // Several owners, several lines: ambiguous -> rejected.
        assert_eq!(parse_dpkg_owner(&format!("vlc, vlc-bin: {f}\n")), None);
        assert_eq!(parse_dpkg_owner(&format!("a1: {f}\nb2: {f}\n")), None);
        // Name outside Debian naming rules: never passed to apt-get.
        assert_eq!(parse_dpkg_owner(&format!("-rf: {f}\n")), None);
        assert_eq!(parse_dpkg_owner(&format!("Vlc;reboot: {f}\n")), None);
        assert_eq!(parse_dpkg_owner(&format!("a b: {f}\n")), None);
        assert_eq!(parse_dpkg_owner(""), None);
        assert_eq!(parse_dpkg_owner("no separator"), None);
        // A diversion line does not count as an owner.
        assert_eq!(
            parse_dpkg_owner(&format!("diversion by x from: y\nvlc: {f}\n")),
            Some("vlc".to_string())
        );
    }

    #[test]
    fn category_priority_follows_table_order() {
        // Network wins over Utility (it comes first in CATEGORY_ORDER).
        assert_eq!(primary_category(&["Utility", "Network"]), "Internet");
        assert_eq!(primary_category(&["Audio"]), "Multimedia");
        assert_eq!(primary_category(&["Video"]), "Multimedia");
        assert_eq!(primary_category(&[]), "Others");
        assert_eq!(primary_category(&["Inconnue"]), "Others");
    }

    #[test]
    fn simulated_removals_exclude_the_target_package() {
        let out = "Reading package lists...\nRemv gnome-terminal [3.52]\n\
                   Remv pop-desktop [1.0]\nRemv libfoo:amd64 [2]\nRemv libfoo:i386 [2]\n";
        assert_eq!(
            parse_simulated_removals(out, "gnome-terminal"),
            vec!["pop-desktop", "libfoo:amd64", "libfoo:i386"]
        );
        assert!(parse_simulated_removals(out, "pop-desktop").contains(&"gnome-terminal".into()));
        assert!(parse_simulated_removals("nothing\n", "x").is_empty());
    }

    #[test]
    fn install_plans() {
        let (argv, desc) = install_plan("/tmp/x.deb").unwrap();
        assert_eq!(argv[0], "pkexec");
        assert_eq!(desc, "apt-get install x.deb");
        let (argv, _) = install_plan("/tmp/y.FLATPAK").unwrap();
        assert_eq!(argv[0], "flatpak");
        assert!(install_plan("/tmp/z.tar.gz").is_none());
        assert_eq!(display_extension("/tmp/z.appimage"), ".appimage");
        assert_eq!(display_extension("/tmp/no-extension"), "?");
    }
}
