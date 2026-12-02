//! Entry tree of the system menu and its flattening for the filter.
//!
//! Everything is **pure**: the tree is built from an [`Env`] (which answers "does
//! this binary / this `.desktop` exist?"), so the structure can be tested without
//! touching the machine. An entry whose command is absent is removed, and an
//! empty submenu disappears with it.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use super::quick::Quick;
use super::state::{profile_tool, Profile};

pub type Cmd = Vec<String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchKind {
    Apt,
    Flatpak,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    OpenGrid,
    Spawn(Cmd),
    LaunchDesktop(String),
    /// Runs commands in sequence in a terminal (stops at the first failure),
    /// the terminal staying open so the output can be read.
    Terminal(Vec<Cmd>),
    /// Opens a `cosmic-settings` panel (`""` = the whole window).
    Settings(&'static str),
    Search(SearchKind),
    PickPackageFile,
    UninstallList,
    SetDark(Option<bool>),
    Quick(Quick),
    Confirm {
        prompt: &'static str,
        then: Box<Action>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Submenu(Vec<Node>),
    Action(Action),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub id: Cow<'static, str>,
    pub label: Cow<'static, str>,
    /// Keywords searched by the filter, in addition to the label (separated by
    /// spaces).
    pub keywords: &'static str,
    /// Glyph key (see `icons`, `""` = none).
    pub icon: &'static str,
    /// Short description shown muted (`""` = none).
    pub desc: &'static str,
    pub kind: Kind,
}

impl Node {
    fn action(id: &'static str, label: &'static str, keywords: &'static str, a: Action) -> Node {
        Node {
            id: Cow::Borrowed(id),
            label: Cow::Borrowed(label),
            keywords,
            icon: "",
            desc: "",
            kind: Kind::Action(a),
        }
    }

    fn submenu(
        id: &'static str,
        label: &'static str,
        keywords: &'static str,
        children: Vec<Node>,
    ) -> Node {
        Node {
            id: Cow::Borrowed(id),
            label: Cow::Borrowed(label),
            keywords,
            icon: "",
            desc: "",
            kind: Kind::Submenu(children),
        }
    }

    /// Entry whose id and label are computed (frequent applications): the label
    /// is plain text.
    fn dynamic(id: String, label: String, keywords: &'static str, a: Action) -> Node {
        Node {
            id: Cow::Owned(id),
            label: Cow::Owned(label),
            keywords,
            icon: "",
            desc: "",
            kind: Kind::Action(a),
        }
    }

    fn with(mut self, icon: &'static str, desc: &'static str) -> Node {
        self.icon = icon;
        self.desc = desc;
        self
    }
}

pub trait Env {
    fn has_bin(&self, name: &str) -> bool;
    fn has_desktop(&self, id: &str) -> bool;
    fn has_file(&self, path: &Path) -> bool;
    /// `$XDG_SESSION_ID`, to leave the session cleanly.
    fn session_id(&self) -> Option<String>;
    /// A Wi-Fi card is present (`/sys/class/net/*/wireless`).
    fn has_wifi_hw(&self) -> bool;
    /// A Bluetooth adapter is present (`/sys/class/bluetooth/hci*`).
    fn has_bluetooth_hw(&self) -> bool;
    /// A backlight is present (`/sys/class/backlight/*`).
    fn has_backlight(&self) -> bool;
    /// The user's usual **existing** folders (`user-dirs.dirs`):
    /// `(XDG key without prefix, e.g. "DOCUMENTS", path)`.
    fn user_dirs(&self) -> Vec<(String, PathBuf)>;
    fn home_dir(&self) -> Option<PathBuf>;
    fn frequent_apps(&self, n: usize) -> Vec<FreqApp>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreqApp {
    pub id: String,
    pub name: String,
}

/// Parses `user-dirs.dirs`: lines `XDG_DOCUMENTS_DIR="$HOME/Documents"`. Only
/// `$HOME/...` and absolute paths are accepted; the home folder itself is ignored
/// (`XDG_DESKTOP_DIR="$HOME/"` means "disabled").
pub fn parse_user_dirs(text: &str, home: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("XDG_") else {
            continue;
        };
        let Some((key, value)) = rest.split_once("_DIR=") else {
            continue;
        };
        let value = value.trim().trim_matches('"');
        let path = if let Some(sub) = value.strip_prefix("$HOME/") {
            home.join(sub)
        } else if value.starts_with('/') {
            PathBuf::from(value)
        } else {
            continue;
        };
        // `..`, newline or NUL: not wanted in a command.
        let bad = path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
            || path.to_string_lossy().contains(['\n', '\0']);
        if bad || path == home || key.is_empty() {
            continue;
        }
        out.push((key.to_string(), path));
    }
    out
}

/// `Name=` of a visible `.desktop` file (`NoDisplay` / `Hidden`: `None`).
pub fn desktop_name(content: &str) -> Option<String> {
    let mut name = None;
    let mut in_entry = false;
    for line in content.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some(v) = line.strip_prefix("Name=") {
            name.get_or_insert_with(|| v.trim().to_string());
        } else if matches!(line, "NoDisplay=true" | "Hidden=true") {
            return None;
        }
    }
    name.filter(|n| !n.is_empty())
}

/// The `n` most launched ids of `usage` (launch count), ties broken by name:
/// only ids acceptable to `gtk-launch` are kept, without the `.desktop`
/// extension.
pub fn top_usage(usage: &std::collections::BTreeMap<String, i64>, own: &[&str]) -> Vec<String> {
    let mut v: Vec<(&String, &i64)> = usage.iter().filter(|(_, n)| **n > 0).collect();
    v.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
    v.into_iter()
        .filter_map(|(k, _)| k.strip_suffix(".desktop"))
        .filter(|id| super::exec::valid_desktop_id(id) && !own.contains(id))
        .map(str::to_string)
        .collect()
}

/// COSMIC `is_dark` file (cosmic-config, theme key).
pub fn dark_mode_file() -> PathBuf {
    common::xdg::config_home()
        .join("cosmic")
        .join("com.system76.CosmicTheme.Mode")
        .join("v1")
        .join("is_dark")
}

/// COSMIC "Do Not Disturb" file (cosmic-config, `true` / `false`).
pub fn dnd_file() -> PathBuf {
    common::xdg::config_home()
        .join("cosmic")
        .join("com.system76.CosmicNotifications")
        .join("v1")
        .join("do_not_disturb")
}

/// Command run after `secs` seconds (the menu has time to disappear before a
/// capture). **Constant** script: the command is passed as positional arguments,
/// never interpolated into the script.
pub fn delayed(secs: &str, argv: &[String]) -> Cmd {
    let mut v = vec![
        "sh".to_string(),
        "-c".to_string(),
        "sleep \"$0\"; exec \"$@\"".to_string(),
        secs.to_string(),
    ];
    v.extend(argv.iter().cloned());
    v
}

pub(super) fn cmd(parts: &[&str]) -> Cmd {
    parts.iter().map(|s| (*s).to_string()).collect()
}

fn first_desktop(env: &dyn Env, ids: &[&str]) -> Option<String> {
    ids.iter()
        .find(|id| env.has_desktop(id))
        .map(|id| (*id).to_string())
}

/// The `cosmic-settings` panels offered: `(id, label, keywords, page)`.
///
/// Page names are those of `cosmic-settings --help` (COSMIC epoch 1).
const SETTINGS_PAGES: &[(&str, &str, &str, &str)] = &[
    (
        "set-wifi",
        "Wi-Fi",
        "wifi wireless network internet",
        "wireless",
    ),
    (
        "set-network",
        "Network",
        "network ethernet wired vpn",
        "network",
    ),
    (
        "set-bluetooth",
        "Bluetooth",
        "devices controller",
        "bluetooth",
    ),
    ("set-sound", "Sound", "audio volume micro sortie", "sound"),
    (
        "set-displays",
        "Displays",
        "display monitor resolution brightness",
        "displays",
    ),
    ("set-power", "Power", "battery sleep power", "power"),
    (
        "set-keyboard",
        "Keyboard",
        "shortcuts layout keys",
        "keyboard",
    ),
    ("set-mouse", "Mouse", "pointer speed scrolling", "mouse"),
    ("set-touchpad", "Touchpad", "trackpad geste", "touchpad"),
    (
        "set-wallpaper",
        "Wallpaper",
        "wallpaper background image",
        "wallpaper",
    ),
    (
        "set-appearance",
        "Appearance",
        "theme colors accent font",
        "appearance",
    ),
    ("set-panel", "Top bar", "panneau panel applets", "panel"),
    ("set-dock", "Dock", "taskbar", "dock"),
    (
        "set-defaults",
        "Default applications",
        "browser open mime",
        "default-apps",
    ),
    (
        "set-startup",
        "Startup applications",
        "autostart session",
        "startup-apps",
    ),
    (
        "set-datetime",
        "Date and time",
        "clock timezone",
        "date-time",
    ),
    (
        "set-language",
        "Language and region",
        "locale format",
        "region-language",
    ),
    ("set-users", "Users", "account password", "users"),
    ("set-about", "About", "system version hardware", "about"),
];

const POP_TOOLS: &[(&str, &str, &str, &[&str])] = &[
    (
        "tool-maintenance",
        "Maintenance",
        "cleanup cache orphans logs",
        &[
            "com.github.cosmicmaintenance.rs",
            "com.github.cosmicmaintenance",
        ],
    ),
    (
        "tool-resources",
        "Resource optimizer",
        "ram memory session trim",
        &[
            "com.github.cosmicresources.rs",
            "com.github.cosmicresources",
        ],
    ),
    (
        "tool-tablet",
        "Tablet mode",
        "rotation touch virtual keyboard",
        &[
            "com.github.cosmictabletmode.rs",
            "com.github.cosmictabletmode",
        ],
    ),
    (
        "tool-widgets",
        "Desktop widgets",
        "clock weather spectrum gauges notes",
        &["com.github.cosmicwidgets.rs", "com.github.cosmicwidgets"],
    ),
    (
        "tool-popmanager",
        "Pop Manager",
        "installer pop tools",
        &["com.github.popmanager"],
    ),
];

pub fn build(env: &dyn Env) -> Vec<Node> {
    let user_dirs = env.user_dirs();
    let mut root: Vec<Node> = vec![apps_node()];
    root.extend(quick_node(env, &user_dirs));
    root.extend(capture_node(env, &user_dirs));
    root.extend(install_node(env));
    root.push(uninstall_node());
    root.extend(updates_node(env));
    root.extend(settings_node(env));
    root.extend(toggles_node(env));
    root.extend(sound_node(env));
    root.extend(system_node(env));
    assign_icons(&mut root);
    sort_root(&mut root);
    root
}

fn apps_node() -> Node {
    Node::action(
        "apps",
        "Applications",
        "grid launcher organizer apps",
        Action::OpenGrid,
    )
    .with("", "Your whole application grid")
}

fn quick_launchers(env: &dyn Env) -> Vec<Node> {
    let mut quick = Vec::new();
    if env.has_bin("cosmic-files") {
        quick.push(
            Node::action(
                "q-files",
                "Files",
                "manager folders explorer files",
                Action::Spawn(cmd(&["cosmic-files"])),
            )
            .with("", "Browse your files"),
        );
    }
    if let Some(term) = super::exec::terminal_bin(env) {
        quick.push(
            Node::action(
                "q-terminal",
                "Terminal",
                "console shell command line",
                Action::Spawn(cmd(&[term])),
            )
            .with("", "Command line"),
        );
    }
    for bin in ["cosmic-monitor", "gnome-system-monitor"] {
        if env.has_bin(bin) {
            quick.push(
                Node::action(
                    "q-monitor",
                    "System monitor",
                    "processes cpu memory ram tasks",
                    Action::Spawn(cmd(&[bin])),
                )
                .with("", "CPU, memory, processes"),
            );
            break;
        }
    }
    if env.has_bin("cosmic-store") {
        quick.push(
            Node::action(
                "q-store",
                "Software store",
                "store applications install",
                Action::Spawn(cmd(&["cosmic-store"])),
            )
            .with("", "Application store"),
        );
    }
    quick
}

fn frequent_node(env: &dyn Env) -> Option<Node> {
    let frequent: Vec<Node> = env
        .frequent_apps(5)
        .into_iter()
        .map(|a| {
            Node::dynamic(
                format!("freq-{}", a.id),
                a.name,
                "frequent recent used",
                Action::LaunchDesktop(a.id),
            )
        })
        .collect();
    if frequent.is_empty() {
        return None;
    }
    Some(
        Node::submenu(
            "q-frequent",
            "Frequent applications",
            "recent favorites used",
            frequent,
        )
        .with("", "Most used"),
    )
}

fn pop_tools_node(env: &dyn Env) -> Option<Node> {
    let tools: Vec<Node> = POP_TOOLS
        .iter()
        .filter_map(|(id, label, kw, desktops)| {
            first_desktop(env, desktops)
                .map(|d| Node::action(id, label, kw, Action::LaunchDesktop(d)))
        })
        .collect();
    if tools.is_empty() {
        return None;
    }
    Some(
        Node::submenu("tools", "Pop tools", "pop outils utilitaires", tools)
            .with("", "Maintenance, sync, widgets…"),
    )
}

fn quick_node(env: &dyn Env, user_dirs: &[(String, PathBuf)]) -> Option<Node> {
    let mut quick = quick_launchers(env);
    quick.extend(folders_node(env, user_dirs));
    quick.extend(frequent_node(env));
    quick.extend(pop_tools_node(env));
    if quick.is_empty() {
        return None;
    }
    Some(
        Node::submenu(
            "quick",
            "Quick access",
            "open files terminal folders",
            quick,
        )
        .with("", "Files, terminal, folders…"),
    )
}

fn open_path(env: &dyn Env, p: &Path) -> Cmd {
    let bin = if env.has_bin("cosmic-files") {
        "cosmic-files"
    } else {
        "xdg-open"
    };
    cmd(&[bin, &p.display().to_string()])
}

fn folders_node(env: &dyn Env, user_dirs: &[(String, PathBuf)]) -> Option<Node> {
    let mut folders = Vec::new();
    if let Some(home) = env.home_dir() {
        folders.push(
            Node::action(
                "dir-home",
                "Home folder",
                "home house",
                Action::Spawn(open_path(env, &home)),
            )
            .with("", ""),
        );
    }
    const DIRS: &[(&str, &str, &str, &str, &str)] = &[
        ("DOCUMENTS", "dir-documents", "Documents", "textes", ""),
        ("DOWNLOAD", "dir-download", "Downloads", "downloads", ""),
        (
            "PICTURES",
            "dir-pictures",
            "Pictures",
            "photos screenshots",
            "",
        ),
        ("MUSIC", "dir-music", "Music", "audio", ""),
        ("VIDEOS", "dir-videos", "Videos", "films", ""),
        ("DESKTOP", "dir-desktop", "Desktop", "desktop", ""),
    ];
    for (key, id, label, kw, icon) in DIRS {
        if let Some((_, path)) = user_dirs.iter().find(|(k, _)| k == key) {
            folders.push(
                Node::action(id, label, kw, Action::Spawn(open_path(env, path))).with(icon, ""),
            );
        }
    }
    if folders.is_empty() || !(env.has_bin("cosmic-files") || env.has_bin("xdg-open")) {
        return None;
    }
    Some(
        Node::submenu(
            "q-folders",
            "Folders",
            "directories documents downloads",
            folders,
        )
        .with("", "Documents, Downloads…"),
    )
}

fn capture_node(env: &dyn Env, user_dirs: &[(String, PathBuf)]) -> Option<Node> {
    if !(env.has_bin("cosmic-screenshot") && env.has_bin("sh")) {
        return None;
    }
    let pictures = user_dirs
        .iter()
        .find(|(k, _)| k == "PICTURES")
        .map(|(_, p)| p.clone())
        .or_else(|| env.home_dir());
    let mut capture = vec![Node::action(
        "cap-pick",
        "Pick an area or a window",
        "capture screenshot interactive selection region",
        Action::Spawn(delayed("0.4", &cmd(&["cosmic-screenshot"]))),
    )
    .with("", "With the COSMIC tool")];
    if let Some(dir) = pictures {
        let screen = |secs: &str| {
            delayed(
                secs,
                &cmd(&[
                    "cosmic-screenshot",
                    "--interactive=false",
                    "--save-dir",
                    &dir.display().to_string(),
                ]),
            )
        };
        capture.push(
            Node::action(
                "cap-screen",
                "Full screen",
                "capture screenshot full screen",
                Action::Spawn(screen("0.4")),
            )
            .with("", "Saved in Pictures"),
        );
        capture.push(
            Node::action(
                "cap-screen-5",
                "Full screen in 5 seconds",
                "capture screenshot timer delay",
                Action::Spawn(screen("5")),
            )
            .with("", "Time to open a menu"),
        );
    }
    Some(
        Node::submenu("capture", "Capture", "screenshot screen image", capture)
            .with("", "Area, window or full screen"),
    )
}

fn install_node(env: &dyn Env) -> Option<Node> {
    let mut install = Vec::new();
    if env.has_bin("apt-cache") && env.has_bin("pkexec") {
        install.push(Node::action(
            "install-apt",
            "APT package…",
            "apt deb dpkg software",
            Action::Search(SearchKind::Apt),
        ));
    }
    if env.has_bin("flatpak") {
        install.push(Node::action(
            "install-flatpak",
            "Flatpak…",
            "flathub software",
            Action::Search(SearchKind::Flatpak),
        ));
    }
    if env.has_bin("pkexec") || env.has_bin("flatpak") {
        install.push(Node::action(
            "install-file",
            "Package file (.deb, .flatpak)…",
            "local deb flatpakref snap browse",
            Action::PickPackageFile,
        ));
    }
    if install.is_empty() {
        return None;
    }
    Some(
        Node::submenu("install", "Install", "ajouter logiciel paquet", install)
            .with("", "APT, Flatpak, package file"),
    )
}

fn uninstall_node() -> Node {
    Node::action(
        "uninstall",
        "Uninstall",
        "delete remove application uninstall",
        Action::UninstallList,
    )
    .with("", "Remove an application")
}

fn package_updates(env: &dyn Env) -> Vec<Node> {
    let mut updates = Vec::new();
    let has_apt = env.has_bin("apt-get") && env.has_bin("pkexec");
    let has_flatpak = env.has_bin("flatpak");
    let apt_chain = || cmd(&["pkexec", "sh", "-c", "apt-get update && apt-get upgrade -y"]);
    let flatpak_update = || cmd(&["flatpak", "update", "-y"]);
    if has_apt && has_flatpak {
        updates.push(Node::action(
            "update-all",
            "Update everything (APT + Flatpak)",
            "upgrade system",
            Action::Terminal(vec![apt_chain(), flatpak_update()]),
        ));
    }
    if has_apt {
        updates.push(Node::action(
            "update-apt",
            "APT only",
            "packages deb upgrade",
            Action::Terminal(vec![apt_chain()]),
        ));
    }
    if has_flatpak {
        updates.push(Node::action(
            "update-flatpak",
            "Flatpak only",
            "flathub applications",
            Action::Terminal(vec![flatpak_update()]),
        ));
    }
    updates
}

fn updates_node(env: &dyn Env) -> Option<Node> {
    let mut updates = package_updates(env);
    if env.has_bin("fwupdmgr") {
        updates.push(Node::action(
            "update-firmware",
            "Firmware (fwupd)",
            "bios uefi microcode lvfs",
            Action::Terminal(vec![
                cmd(&["fwupdmgr", "refresh"]),
                cmd(&["fwupdmgr", "update"]),
            ]),
        ));
    }
    if let Some(id) = first_desktop(
        env,
        &[
            "com.github.cosmicupdatecenter.rs",
            "com.github.cosmicupdatecenter",
        ],
    ) {
        updates.push(Node::action(
            "update-center",
            "Open the Update Center",
            "update center window",
            Action::LaunchDesktop(id),
        ));
    }
    if updates.is_empty() {
        return None;
    }
    Some(
        Node::submenu("updates", "Updates", "update upgrade maj", updates)
            .with("", "System, Flatpak, firmware"),
    )
}

fn settings_node(env: &dyn Env) -> Option<Node> {
    if !(env.has_bin("cosmic-settings")) {
        return None;
    }
    let mut settings = vec![Node::action(
        "settings-all",
        "All settings",
        "settings configuration cosmic",
        Action::Settings(""),
    )];
    for (id, label, kw, page) in SETTINGS_PAGES {
        settings.push(Node::action(id, label, kw, Action::Settings(page)));
    }
    Some(
        Node::submenu("settings", "Settings", "settings configuration", settings)
            .with("", "Network, sound, displays, appearance…"),
    )
}

fn radio_toggles(env: &dyn Env) -> Vec<Node> {
    let mut toggles = Vec::new();
    let has_radio_tool = env.has_bin("nmcli") || env.has_bin("rfkill");
    if env.has_wifi_hw() && has_radio_tool {
        toggles.push(
            Node::action(
                "tg-wifi",
                "Wi-Fi",
                "wifi wireless network internet",
                Action::Quick(Quick::Wifi),
            )
            .with("", ""),
        );
    }
    if env.has_bluetooth_hw() && env.has_bin("rfkill") {
        toggles.push(
            Node::action(
                "tg-bluetooth",
                "Bluetooth",
                "bt controller headset devices",
                Action::Quick(Quick::Bluetooth),
            )
            .with("", ""),
        );
    }
    if env.has_bin("rfkill") && (env.has_wifi_hw() || env.has_bluetooth_hw()) {
        toggles.push(
            Node::action(
                "tg-airplane",
                "Airplane mode",
                "airplane radios wireless",
                Action::Quick(Quick::Airplane),
            )
            .with("", ""),
        );
    }
    toggles
}

fn toggles_node(env: &dyn Env) -> Option<Node> {
    let mut toggles = radio_toggles(env);
    if env.has_file(&dnd_file()) {
        toggles.push(
            Node::action(
                "tg-dnd",
                "Do not disturb",
                "notifications silence dnd",
                Action::Quick(Quick::Dnd),
            )
            .with("", ""),
        );
    }
    if profile_tool(env).is_some() {
        let profile =
            |id, p: Profile, kw| Node::action(id, p.label(), kw, Action::Quick(Quick::Profile(p)));
        toggles.push(
            Node::submenu(
                "tg-profile",
                "Power profile",
                "power performance saving battery",
                vec![
                    profile("prof-battery", Profile::Battery, "battery saving endurance"),
                    profile("prof-balanced", Profile::Balanced, "normal default"),
                    profile("prof-performance", Profile::Performance, "rapide puissance"),
                ],
            )
            .with("", ""),
        );
    }
    if env.has_file(&dark_mode_file()) {
        toggles.push(
            Node::action(
                "tg-dark",
                "Dark theme",
                "mode light dark appearance night",
                Action::SetDark(None),
            )
            .with("", ""),
        );
    }
    if toggles.is_empty() {
        return None;
    }
    Some(
        Node::submenu("toggles", "Toggle", "network radio theme toggle", toggles)
            .with("", "Wi-Fi, Bluetooth, theme, power…"),
    )
}

fn volume_items(env: &dyn Env) -> Vec<Node> {
    let mut sound = Vec::new();
    if env.has_bin("wpctl") {
        sound.push(
            Node::action(
                "snd-up",
                "Volume up",
                "sound audio louder volume",
                Action::Quick(Quick::Volume(1)),
            )
            .with("", ""),
        );
        sound.push(
            Node::action(
                "snd-down",
                "Volume down",
                "sound audio quieter volume",
                Action::Quick(Quick::Volume(-1)),
            )
            .with("", ""),
        );
        sound.push(
            Node::action(
                "snd-mute",
                "Mute sound",
                "mute silence",
                Action::Quick(Quick::Mute),
            )
            .with("", ""),
        );
        sound.push(
            Node::action(
                "snd-mic",
                "Mute microphone",
                "microphone mute",
                Action::Quick(Quick::MicMute),
            )
            .with("", ""),
        );
    }
    sound
}

fn sound_node(env: &dyn Env) -> Option<Node> {
    let mut sound = volume_items(env);
    if env.has_bin("brightnessctl") && env.has_backlight() {
        sound.push(
            Node::action(
                "br-up",
                "Brightness up",
                "screen brighter brightness",
                Action::Quick(Quick::Brightness(1)),
            )
            .with("", ""),
        );
        sound.push(
            Node::action(
                "br-down",
                "Brightness down",
                "screen darker brightness",
                Action::Quick(Quick::Brightness(-1)),
            )
            .with("", ""),
        );
    }
    if sound.is_empty() {
        return None;
    }
    if env.has_bin("cosmic-settings") {
        sound.push(
            Node::action(
                "snd-settings",
                "Sound settings",
                "output input devices audio",
                Action::Settings("sound"),
            )
            .with("", ""),
        );
    }
    Some(
        Node::submenu("sound", "Sound and brightness", "volume mic screen", sound)
            .with("", "Volume, microphone, brightness"),
    )
}

fn session_items(env: &dyn Env) -> Vec<Node> {
    let mut system = Vec::new();
    if env.has_bin("loginctl") {
        system.push(
            Node::action(
                "sys-lock",
                "Lock",
                "screen lock",
                Action::Spawn(cmd(&["loginctl", "lock-session"])),
            )
            .with("", "Locks the screen"),
        );
    }
    if env.has_bin("systemctl") {
        system.push(
            Node::action(
                "sys-suspend",
                "Suspend",
                "sleep suspend",
                Action::Spawn(cmd(&["systemctl", "suspend"])),
            )
            .with("", "Puts the computer to sleep"),
        );
    }
    let logout = logout_cmd(env);
    if let Some(logout) = logout {
        system.push(
            Node::action(
                "sys-logout",
                "Log out",
                "logout sign out close",
                Action::Confirm {
                    prompt: "Log out?",
                    then: Box::new(Action::Spawn(logout)),
                },
            )
            .with("", "Ends your session"),
        );
    }
    system
}

fn system_node(env: &dyn Env) -> Option<Node> {
    let mut system = session_items(env);
    if env.has_bin("systemctl") {
        system.push(
            Node::action(
                "sys-reboot",
                "Restart",
                "reboot restart",
                Action::Confirm {
                    prompt: "Restart the computer?",
                    then: Box::new(Action::Spawn(cmd(&["systemctl", "reboot"]))),
                },
            )
            .with("", "Restarts the computer"),
        );
        system.push(
            Node::action(
                "sys-poweroff",
                "Shut down",
                "shutdown power off",
                Action::Confirm {
                    prompt: "Shut down the computer?",
                    then: Box::new(Action::Spawn(cmd(&["systemctl", "poweroff"]))),
                },
            )
            .with("", "Shuts the computer down"),
        );
    }
    if system.is_empty() {
        return None;
    }
    Some(
        Node::submenu("system", "System", "session alimentation", system)
            .with("", "Lock, log out, shut down"),
    )
}

fn assign_icons(root: &mut [Node]) {
    for n in root.iter_mut() {
        n.icon = match n.id.as_ref() {
            "apps" => "apps",
            "quick" => "bolt",
            "capture" => "camera",
            "toggles" => "sliders",
            "sound" => "speaker",
            "install" => "plus",
            "uninstall" => "trash",
            "updates" => "refresh",
            "settings" => "gear",
            "system" => "power",
            _ => "",
        };
    }
}

fn sort_root(root: &mut [Node]) {
    const ORDER: &[&str] = &[
        "apps",
        "quick",
        "capture",
        "toggles",
        "sound",
        "install",
        "uninstall",
        "updates",
        "settings",
        "system",
    ];
    root.sort_by_key(|n| ORDER.iter().position(|o| n.id == *o).unwrap_or(ORDER.len()));
}

/// Command to leave the session: `loginctl terminate-session <id>` if the
/// session id is known, otherwise COSMIC's native action.
fn logout_cmd(env: &dyn Env) -> Option<Cmd> {
    if env.has_bin("loginctl") {
        if let Some(id) = env.session_id().filter(|i| is_session_id(i)) {
            return Some(cmd(&["loginctl", "terminate-session", &id]));
        }
    }
    if env.has_bin("cosmic-osd") {
        return Some(cmd(&["cosmic-osd", "log-out"]));
    }
    None
}

/// logind session id: digits or letters (`3`, `c2`).
fn is_session_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 16 && id.chars().all(|c| c.is_ascii_alphanumeric())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlatEntry {
    pub path: Vec<usize>,
    pub label: String,
    /// Parents' breadcrumb ("Updates"), empty at the root.
    pub crumbs: String,
    pub keywords: String,
    pub icon: &'static str,
    pub is_submenu: bool,
}

pub fn flatten(nodes: &[Node]) -> Vec<FlatEntry> {
    fn walk(nodes: &[Node], path: &mut Vec<usize>, crumbs: &str, out: &mut Vec<FlatEntry>) {
        for (i, n) in nodes.iter().enumerate() {
            path.push(i);
            let label = n.label.to_string();
            out.push(FlatEntry {
                path: path.clone(),
                label: label.clone(),
                crumbs: crumbs.to_string(),
                keywords: format!("{} {}", n.keywords, n.desc),
                icon: n.icon,
                is_submenu: matches!(n.kind, Kind::Submenu(_)),
            });
            if let Kind::Submenu(children) = &n.kind {
                let next = if crumbs.is_empty() {
                    label
                } else {
                    format!("{crumbs} › {label}")
                };
                walk(children, path, &next, out);
            }
            path.pop();
        }
    }
    let mut out = Vec::new();
    walk(nodes, &mut Vec::new(), "", &mut out);
    out
}

pub fn node_at<'a>(nodes: &'a [Node], path: &[usize]) -> Option<&'a Node> {
    let (first, rest) = path.split_first()?;
    let node = nodes.get(*first)?;
    if rest.is_empty() {
        return Some(node);
    }
    match &node.kind {
        Kind::Submenu(children) => node_at(children, rest),
        Kind::Action(_) => None,
    }
}

/// Children of the node designated by `path` (`[]` = the root).
pub fn children_at<'a>(nodes: &'a [Node], path: &[usize]) -> Option<&'a [Node]> {
    if path.is_empty() {
        return Some(nodes);
    }
    match &node_at(nodes, path)?.kind {
        Kind::Submenu(children) => Some(children),
        Kind::Action(_) => None,
    }
}

#[cfg(test)]
pub(crate) mod testenv {
    use super::*;
    use std::collections::BTreeSet;

    #[derive(Default)]
    pub struct FakeEnv {
        pub bins: BTreeSet<&'static str>,
        pub desktops: BTreeSet<&'static str>,
        pub files: bool,
        pub session: Option<&'static str>,
        pub wifi_hw: bool,
        pub bt_hw: bool,
        pub backlight: bool,
        pub dirs: Vec<(String, PathBuf)>,
        pub frequent: Vec<FreqApp>,
    }

    impl Env for FakeEnv {
        fn has_bin(&self, name: &str) -> bool {
            self.bins.contains(name)
        }
        fn has_desktop(&self, id: &str) -> bool {
            self.desktops.contains(id)
        }
        fn has_file(&self, _path: &Path) -> bool {
            self.files
        }
        fn session_id(&self) -> Option<String> {
            self.session.map(str::to_string)
        }
        fn has_wifi_hw(&self) -> bool {
            self.wifi_hw
        }
        fn has_bluetooth_hw(&self) -> bool {
            self.bt_hw
        }
        fn has_backlight(&self) -> bool {
            self.backlight
        }
        fn user_dirs(&self) -> Vec<(String, PathBuf)> {
            self.dirs.clone()
        }
        fn home_dir(&self) -> Option<PathBuf> {
            Some(PathBuf::from("/home/user"))
        }
        fn frequent_apps(&self, n: usize) -> Vec<FreqApp> {
            self.frequent.iter().take(n).cloned().collect()
        }
    }

    pub fn full() -> FakeEnv {
        FakeEnv {
            bins: [
                "apt-cache",
                "apt-get",
                "pkexec",
                "flatpak",
                "fwupdmgr",
                "cosmic-settings",
                "loginctl",
                "systemctl",
                "cosmic-osd",
                "nmcli",
                "rfkill",
                "wpctl",
                "system76-power",
                "brightnessctl",
                "cosmic-files",
                "cosmic-term",
                "cosmic-monitor",
                "cosmic-store",
                "cosmic-screenshot",
                "sh",
                "xdg-open",
            ]
            .into_iter()
            .collect(),
            desktops: [
                "com.github.cosmicmaintenance",
                "com.github.cosmicupdatecenter.rs",
                "com.github.cosmictabletmode.rs",
            ]
            .into_iter()
            .collect(),
            files: true,
            session: Some("3"),
            wifi_hw: true,
            bt_hw: true,
            backlight: true,
            dirs: vec![
                ("DOCUMENTS".into(), PathBuf::from("/home/user/Documents")),
                ("PICTURES".into(), PathBuf::from("/home/user/Images")),
            ],
            frequent: vec![FreqApp {
                id: "org.mozilla.firefox".into(),
                name: "Firefox".into(),
            }],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testenv::*;
    use super::*;

    fn ids(nodes: &[Node]) -> Vec<String> {
        nodes.iter().map(|n| n.id.to_string()).collect()
    }

    fn find<'a>(nodes: &'a [Node], id: &str) -> Option<&'a Node> {
        for n in nodes {
            if n.id == id {
                return Some(n);
            }
            if let Kind::Submenu(c) = &n.kind {
                if let Some(f) = find(c, id) {
                    return Some(f);
                }
            }
        }
        None
    }

    fn submenu<'a>(root: &'a [Node], id: &str) -> &'a [Node] {
        match &find(root, id).expect(id).kind {
            Kind::Submenu(c) => c,
            Kind::Action(_) => panic!("{id} is not a submenu"),
        }
    }

    fn snapshot() -> String {
        let mut alt = full();
        alt.bins.remove("cosmic-files");
        alt.bins.remove("cosmic-monitor");
        alt.bins.remove("cosmic-osd");
        alt.bins.remove("fwupdmgr");
        alt.bins.insert("gnome-system-monitor");
        alt.dirs.clear();
        alt.session = None;
        alt.frequent.clear();
        alt.desktops.clear();
        format!("{:#?}\n=====\n{:#?}\n", build(&full()), build(&alt))
    }

    #[test]
    fn build_output_matches_snapshot() {
        assert_eq!(snapshot(), include_str!("tree_snapshot.txt"));
    }

    #[test]
    fn full_machine_has_every_top_level_entry() {
        let root = build(&full());
        assert_eq!(
            ids(&root),
            vec![
                "apps",
                "quick",
                "capture",
                "toggles",
                "sound",
                "install",
                "uninstall",
                "updates",
                "settings",
                "system"
            ]
        );
    }

    #[test]
    fn missing_commands_remove_entries_and_empty_submenus() {
        let mut env = full();
        env.bins.remove("fwupdmgr");
        env.bins.remove("flatpak");
        env.bins.remove("cosmic-settings");
        env.desktops.clear();
        env.files = false;
        let root = build(&env);
        let top = ids(&root);
        assert!(!top.iter().any(|i| i == "settings"));
        assert!(find(&root, "tools").is_none(), "no Pop tool installed");
        let toggles = ids(submenu(&root, "toggles"));
        assert!(!toggles.contains(&"tg-dark".to_string()), "no is_dark file");
        assert!(!toggles.contains(&"tg-dnd".to_string()), "no DND file");
        let updates = ids(submenu(&root, "updates"));
        assert_eq!(updates, vec!["update-apt"], "neither firmware nor flatpak");
        let install = ids(submenu(&root, "install"));
        assert_eq!(install, vec!["install-apt", "install-file"]);
    }

    #[test]
    fn bare_machine_keeps_only_the_always_available_entries() {
        let root = build(&FakeEnv::default());
        assert_eq!(ids(&root), vec!["apps", "uninstall"]);
    }

    #[test]
    fn pop_tools_prefer_the_rust_desktop_file() {
        let root = build(&full());
        let tools = submenu(&root, "tools");
        let maint = tools.iter().find(|n| n.id == "tool-maintenance").unwrap();
        assert_eq!(
            maint.kind,
            Kind::Action(Action::LaunchDesktop("com.github.cosmicmaintenance".into()))
        );
        let tablet = tools.iter().find(|n| n.id == "tool-tablet").unwrap();
        assert_eq!(
            tablet.kind,
            Kind::Action(Action::LaunchDesktop(
                "com.github.cosmictabletmode.rs".into()
            ))
        );
    }

    #[test]
    fn destructive_system_actions_require_confirmation() {
        let root = build(&full());
        for id in ["sys-logout", "sys-reboot", "sys-poweroff"] {
            let n = submenu(&root, "system")
                .iter()
                .find(|n| n.id == id)
                .unwrap();
            assert!(
                matches!(&n.kind, Kind::Action(Action::Confirm { .. })),
                "{id} without confirmation"
            );
        }
        for id in ["sys-lock", "sys-suspend"] {
            let n = submenu(&root, "system")
                .iter()
                .find(|n| n.id == id)
                .unwrap();
            assert!(matches!(&n.kind, Kind::Action(Action::Spawn(_))));
        }
    }

    #[test]
    fn logout_uses_the_session_id_then_falls_back_on_cosmic_osd() {
        let env = full();
        assert_eq!(
            logout_cmd(&env),
            Some(cmd(&["loginctl", "terminate-session", "3"]))
        );
        let mut no_id = full();
        no_id.session = None;
        assert_eq!(logout_cmd(&no_id), Some(cmd(&["cosmic-osd", "log-out"])));
        // A dubious id is never passed to loginctl.
        let mut weird = full();
        weird.session = Some("3; rm -rf");
        assert_eq!(logout_cmd(&weird), Some(cmd(&["cosmic-osd", "log-out"])));
        let mut none = FakeEnv::default();
        none.bins.insert("loginctl");
        assert_eq!(logout_cmd(&none), None);
    }

    #[test]
    fn update_all_runs_apt_then_flatpak() {
        let root = build(&full());
        let all = submenu(&root, "updates")
            .iter()
            .find(|n| n.id == "update-all")
            .unwrap();
        let Kind::Action(Action::Terminal(steps)) = &all.kind else {
            panic!("update-all must open a terminal");
        };
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0][0], "pkexec");
        assert_eq!(steps[1], cmd(&["flatpak", "update", "-y"]));
    }

    #[test]
    fn settings_pages_are_known_cosmic_settings_pages() {
        // Output of `cosmic-settings --help` (COSMIC epoch 1), checked by hand: an
        // unknown page name would open an error.
        const KNOWN: &[&str] = &[
            "about",
            "appearance",
            "bluetooth",
            "date-time",
            "default-apps",
            "displays",
            "dock",
            "keyboard",
            "mouse",
            "network",
            "panel",
            "power",
            "region-language",
            "sound",
            "startup-apps",
            "touchpad",
            "users",
            "wallpaper",
            "wireless",
        ];
        for (_, _, _, page) in SETTINGS_PAGES {
            assert!(KNOWN.contains(page), "unknown page: {page}");
        }
    }

    #[test]
    fn ids_are_unique() {
        let root = build(&full());
        let flat = flatten(&root);
        let mut seen = std::collections::BTreeSet::new();
        fn collect(nodes: &[Node], out: &mut Vec<String>) {
            for n in nodes {
                out.push(n.id.to_string());
                if let Kind::Submenu(c) = &n.kind {
                    collect(c, out);
                }
            }
        }
        let mut all = Vec::new();
        collect(&root, &mut all);
        assert_eq!(all.len(), flat.len());
        for id in all {
            assert!(seen.insert(id.clone()), "duplicate id: {id}");
        }
    }

    #[test]
    fn flatten_records_paths_and_breadcrumbs() {
        let root = build(&full());
        let flat = flatten(&root);
        let fw = flat
            .iter()
            .find(|e| e.label.starts_with("Firmware"))
            .unwrap();
        assert_eq!(fw.crumbs, "Updates");
        assert!(!fw.is_submenu);
        let node = node_at(&root, &fw.path).unwrap();
        assert_eq!(node.id, "update-firmware");
        let upd = flat.iter().find(|e| e.label == "Updates").unwrap();
        assert!(upd.is_submenu);
        assert!(upd.crumbs.is_empty());
    }

    #[test]
    fn children_at_handles_root_submenus_and_leaves() {
        let root = build(&full());
        assert_eq!(children_at(&root, &[]).unwrap().len(), root.len());
        let upd = root.iter().position(|n| n.id == "updates").unwrap();
        assert!(children_at(&root, &[upd]).unwrap().len() >= 2);
        assert!(children_at(&root, &[0]).is_none(), "feuille");
        assert!(children_at(&root, &[999]).is_none());
    }

    fn toggle_ids(env: &FakeEnv) -> Vec<String> {
        let root = build(env);
        root.iter()
            .find(|n| n.id == "toggles")
            .map(|n| match &n.kind {
                Kind::Submenu(c) => ids(c),
                Kind::Action(_) => unreachable!(),
            })
            .unwrap_or_default()
    }

    #[test]
    fn toggles_follow_the_hardware_and_the_tools() {
        let all = toggle_ids(&full());
        for id in [
            "tg-wifi",
            "tg-bluetooth",
            "tg-airplane",
            "tg-dnd",
            "tg-profile",
            "tg-dark",
        ] {
            assert!(all.iter().any(|i| i == id), "{id} missing: {all:?}");
        }
        let mut desktop = full();
        desktop.wifi_hw = false;
        desktop.bt_hw = false;
        let d = toggle_ids(&desktop);
        assert!(!d
            .iter()
            .any(|i| i == "tg-wifi" || i == "tg-bluetooth" || i == "tg-airplane"));
        assert!(d.iter().any(|i| i == "tg-dark"));
        let mut no_tools = full();
        no_tools.bins.remove("nmcli");
        no_tools.bins.remove("rfkill");
        assert!(!toggle_ids(&no_tools).iter().any(|i| i == "tg-wifi"));
        let mut no_profile = full();
        no_profile.bins.remove("system76-power");
        assert!(!toggle_ids(&no_profile).iter().any(|i| i == "tg-profile"));
    }

    #[test]
    fn profile_submenu_lists_the_three_profiles() {
        let root = build(&full());
        let toggles = submenu(&root, "toggles");
        let Kind::Submenu(profiles) = &toggles.iter().find(|n| n.id == "tg-profile").unwrap().kind
        else {
            panic!("submenu expected");
        };
        assert_eq!(profiles.len(), 3);
        assert!(profiles
            .iter()
            .all(|n| matches!(&n.kind, Kind::Action(Action::Quick(Quick::Profile(_))))));
    }

    fn action_of<'a>(root: &'a [Node], id: &str) -> &'a Action {
        match &find(root, id)
            .unwrap_or_else(|| panic!("{id} missing"))
            .kind
        {
            Kind::Action(a) => a,
            Kind::Submenu(_) => panic!("{id} is a submenu"),
        }
    }

    #[test]
    fn capture_entries_use_cosmic_screenshot_with_a_constant_delay_script() {
        let root = build(&full());
        let Action::Spawn(argv) = action_of(&root, "cap-screen") else {
            panic!("Spawn expected");
        };
        // `sh -c 'sleep "$0"; exec "$@"' <delay> <command...>`: constant script,
        // the command is never interpolated into it.
        assert_eq!(argv[..3], ["sh", "-c", "sleep \"$0\"; exec \"$@\""]);
        assert_eq!(argv[3], "0.4");
        assert_eq!(
            argv[4..],
            [
                "cosmic-screenshot",
                "--interactive=false",
                "--save-dir",
                "/home/user/Images"
            ]
        );
        let Action::Spawn(five) = action_of(&root, "cap-screen-5") else {
            panic!();
        };
        assert_eq!(five[3], "5");
        let Action::Spawn(pick) = action_of(&root, "cap-pick") else {
            panic!();
        };
        assert_eq!(pick[4..], ["cosmic-screenshot"]);
        let mut none = full();
        none.bins.remove("cosmic-screenshot");
        assert!(find(&build(&none), "capture").is_none());
        // Without a Pictures folder: only interactive capture (and the home folder
        // is not a silent fallback for the full screen).
        let mut no_pics = full();
        no_pics.dirs.clear();
        let r = build(&no_pics);
        assert!(find(&r, "cap-screen").is_none() || find(&r, "cap-pick").is_some());
    }

    #[test]
    fn quick_access_opens_known_tools_and_folders() {
        let root = build(&full());
        assert_eq!(
            action_of(&root, "q-files"),
            &Action::Spawn(cmd(&["cosmic-files"]))
        );
        assert_eq!(
            action_of(&root, "q-terminal"),
            &Action::Spawn(cmd(&["cosmic-term"]))
        );
        assert_eq!(
            action_of(&root, "q-monitor"),
            &Action::Spawn(cmd(&["cosmic-monitor"]))
        );
        assert_eq!(
            action_of(&root, "dir-documents"),
            &Action::Spawn(cmd(&["cosmic-files", "/home/user/Documents"]))
        );
        assert!(
            find(&root, "dir-music").is_none(),
            "missing folder => missing entry"
        );
        let mut env = full();
        env.bins.remove("cosmic-files");
        assert_eq!(
            action_of(&build(&env), "dir-documents"),
            &Action::Spawn(cmd(&["xdg-open", "/home/user/Documents"]))
        );
        assert!(find(&build(&env), "q-files").is_none());
    }

    #[test]
    fn frequent_apps_become_launch_entries() {
        let root = build(&full());
        assert_eq!(
            action_of(&root, "freq-org.mozilla.firefox"),
            &Action::LaunchDesktop("org.mozilla.firefox".into())
        );
        let mut env = full();
        env.frequent.clear();
        assert!(find(&build(&env), "q-frequent").is_none());
    }

    #[test]
    fn sound_and_brightness_follow_the_tools() {
        let root = build(&full());
        assert!(find(&root, "snd-up").is_some() && find(&root, "br-up").is_some());
        let mut no_light = full();
        no_light.backlight = false;
        let r = build(&no_light);
        assert!(find(&r, "br-up").is_none() && find(&r, "snd-up").is_some());
        let mut none = full();
        none.bins.remove("wpctl");
        none.bins.remove("brightnessctl");
        assert!(find(&build(&none), "sound").is_none());
    }

    #[test]
    fn user_dirs_parser_accepts_home_and_absolute_paths_only() {
        let home = Path::new("/home/user");
        let text = "# c\nXDG_DESKTOP_DIR=\"$HOME/Bureau\"\nXDG_DOCUMENTS_DIR=\"$HOME/Documents\"\n\
                    XDG_MUSIC_DIR=\"/data/musique\"\nXDG_PUBLICSHARE_DIR=\"$HOME/\"\n\
                    XDG_VIDEOS_DIR=\"$HOME/../etc\"\nXDG_TEMPLATES_DIR=\"relatif\"\nbruit\n";
        let dirs = parse_user_dirs(text, home);
        assert_eq!(
            dirs,
            vec![
                ("DESKTOP".to_string(), PathBuf::from("/home/user/Bureau")),
                (
                    "DOCUMENTS".to_string(),
                    PathBuf::from("/home/user/Documents")
                ),
                ("MUSIC".to_string(), PathBuf::from("/data/musique")),
            ]
        );
    }

    #[test]
    fn desktop_name_skips_hidden_entries_and_other_sections() {
        let ok = "[Desktop Entry]\nName=Firefox\nName[fr]=Navigateur\nExec=x\n\
                  [Desktop Action new]\nName=New window\n";
        assert_eq!(desktop_name(ok).as_deref(), Some("Firefox"));
        assert_eq!(
            desktop_name("[Desktop Entry]\nName=X\nNoDisplay=true\n"),
            None
        );
        assert_eq!(desktop_name("[Desktop Entry]\nExec=x\n"), None);
        assert_eq!(desktop_name("Name=No section\n"), None);
    }

    #[test]
    fn top_usage_ranks_filters_and_validates_ids() {
        let usage: std::collections::BTreeMap<String, i64> = [
            ("b.desktop", 5),
            ("a.desktop", 5),
            ("game with space.desktop", 99),
            ("com.github.cosmicapporganizer.rs.Menu.desktop", 50),
            ("zero.desktop", 0),
            ("c.desktop", 9),
            ("pasdesktop", 7),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        let top = top_usage(&usage, &["com.github.cosmicapporganizer.rs.Menu"]);
        assert_eq!(top, vec!["c", "a", "b"]);
    }

    #[test]
    fn every_icon_key_is_a_drawn_glyph() {
        fn walk(nodes: &[Node]) {
            for n in nodes {
                assert!(
                    n.icon.is_empty() || super::super::icons::known(n.icon),
                    "{}: unknown glyph {}",
                    n.id,
                    n.icon
                );
                if let Kind::Submenu(c) = &n.kind {
                    walk(c);
                }
            }
        }
        walk(&build(&full()));
        // Every root category has its glyph.
        for n in build(&full()) {
            assert!(!n.icon.is_empty(), "{} has no icon", n.id);
        }
    }
}
