/// COSMIC components that can be neutralized: `(binary name, title, what you lose)`.
///
/// `cosmic-session` hardcodes its list and invokes them **by name**, hence through
/// the `PATH`: an inert replacement in `~/.local/bin` (which comes before
/// `/usr/bin`) is enough to stop them from starting.
pub const TRIMMABLE: &[(&str, &str, &str)] = &[
    (
        "cosmic-app-library",
        "Default app grid",
        "Useless if you use the Organizer",
    ),
    (
        "cosmic-files-applet",
        "Panel files applet",
        "Useless if you use another file manager",
    ),
    (
        "cosmic-workspaces",
        "Workspaces overview",
        "You lose the virtual desktops preview",
    ),
    (
        "cosmic-launcher",
        "Keyboard launcher",
        "You lose search from the Super key",
    ),
    (
        "cosmic-osd",
        "Volume and brightness overlays",
        "You lose the on-screen bubbles when levels change",
    ),
    (
        "cosmic-idle",
        "Automatic sleep",
        "The screen will no longer turn off by itself",
    ),
];

/// Essential bricks, shown read-only (neutralizing them
/// would break the session).
pub const ESSENTIAL: &[&str] = &[
    "cosmic-comp",
    "cosmic-panel",
    "cosmic-bg",
    "cosmic-notifications",
];

/// System services: `(unit, title, description)`. Changing them requires
/// `sudo`: the window measures and provides the command, it does not run it.
pub const SERVICES: &[(&str, &str, &str)] = &[
    ("mysql", "MySQL", "Database server"),
    (
        "com.system76.SystemUpdater",
        "System76 Updater",
        "Firmware and system updates",
    ),
    (
        "com.system76.Scheduler",
        "System76 Scheduler",
        "CPU priorities for responsiveness",
    ),
    ("mullvad-daemon", "Mullvad", "Keeps the VPN connection up"),
];

/// Resident home-made tools that can shut down after inactivity:
/// `(process pattern, title)`. Desktop widgets are excluded.
pub const RESIDENT_TOOLS: &[(&str, &str)] = &[("cosmic-app-organizer", "App organizer")];

/// Shutdown delay choices: `(minutes, label)`. `0` = stay resident.
pub const IDLE_CHOICES: &[(u32, &str)] = &[
    (0, "Never (stay resident)"),
    (2, "2 minutes"),
    (5, "5 minutes"),
    (10, "10 minutes"),
    (30, "30 minutes"),
];
