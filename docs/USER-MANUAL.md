# User manual

Launcher names below are the entries in the COSMIC application library after
installation. See [INSTALL.md](INSTALL.md) to install a tool.

## Application Organizer

Launcher: "Application Organizer".

An application grid you arrange by hand.

- Left rail: your pages (name and app count) and the folders of the page you
  are on. Click a folder to scroll to it; drop an app on it to move the app.
  The "New page" button adds a page; a "New folder" button adds a folder.
- Drag and drop apps to reorder them, move them to another folder or page.
  Dropping on an empty area creates a folder named after the app's category.
- First launch is pre-filled by category.
- Search box ("Search…"): start typing anywhere. It also filters the
  "Frequents" strip and jumps to the page holding the results. Escape clears
  the search, then closes the window.
- Right click an app (or press the Menu key): Launch, Move to a page, Hide,
  Uninstall. Uninstall handles Flatpak, Snap, APT (through `pkexec`) and local
  `.desktop` files. For APT it lists the other packages that would be removed
  before you confirm.
- An "Add an app" dialog installs local `.deb`, `.flatpak`, `.flatpakref` and
  `.snap` files.
- Keyboard: arrows move in the grid, Enter or Space launches, Left from the
  first column reaches the rail.

Settings: `~/.config/cosmic-app-organizer/` (`layout.json`, `config.json`,
`style.css`). Themes: `system`, `dark`, `light`, `oled`, `oled-nebula`,
`transparent`.

Command line:

```text
cosmic-app-organizer                          open the window
cosmic-app-organizer --menu                   system menu
cosmic-app-organizer panel add|remove|status  top bar button
cosmic-app-organizer shortcut add|remove|status            Super key
cosmic-app-organizer shortcut menu-add|menu-remove|menu-status   Super+Space
cosmic-app-organizer --version | --help
```

### System menu

Window title "System menu", launched by `--menu` or Super+Space (install with
`crates/organizer/dist/install.sh --menu`). Entries: Applications, Install
(APT, Flatpak or a package file), Uninstall, Updates, Settings, Pop tools, Style
(light or dark), System (lock, suspend, log out, restart, power off with
confirmation). Typing filters all entries; Up and Down navigate; Enter runs;
Escape or Backspace on an empty field goes back one level. Entries whose
command is missing are hidden. Installs and updates open in a terminal.

## Tablet Mode

Launcher: "Tablet Mode (Rust)". For convertible PCs with an accelerometer.

The daemon `cosmic-tabletd` reads the sensor through `iio-sensor-proxy` and
rotates the screen with `cosmic-randr`. It runs as the user service
`cosmic-tablet-mode-rs`. The settings window is titled "Tablet mode":

| Section | Control |
|---------|---------|
| Rotation | "Auto-rotation" switch (off locks the current orientation). |
| Manual rotation | Buttons Normal, Left, Upside down, Right. |
| Direction fix | "Swap left/right" if the screen turns the wrong way. |
| On-screen keyboard | "Command" field with a "Launch" button, "Launch automatically in tablet mode", "Layout", "Keyboard height", "Keyboard opacity". |

The window also shows the state of the sensor, the display and the daemon, and
a refresh button in the title bar. Config: `~/.config/cosmic-tablet-mode/config.json`
(shared by the daemon, the settings and the keyboard). Changes apply at the
next rotation, no restart needed.

```bash
systemctl --user status cosmic-tablet-mode-rs
journalctl --user -u cosmic-tablet-mode-rs -f
cosmic-tablet-settings panel add|remove|status    # top bar button
```

## Update Center

Launcher: "Update Center (Rust)".

One list of pending APT updates (`old -> new`) and Flatpak updates. Buttons:

- "Check for updates": runs `apt-get update` through `pkexec`.
- "Update everything": `apt-get upgrade -y` (never `full-upgrade`), then
  `flatpak update -y`. Command output is shown while it runs.

A user timer runs `cosmic-update-center check` 5 minutes after login and every
6 hours, and sends a desktop notification when new updates appear (not repeated
while nothing changes).

```bash
cosmic-update-center check                    # count and notify now
cosmic-update-center panel add|remove|status  # top bar button
```

## Maintenance

Launcher: "Maintenance (Rust)". Window title "Maintenance".

Measures first, deletes only what you tick. The title shows the reclaimable
space. Items:

| Item | Cleanup |
|------|---------|
| APT package cache | `apt-get clean` |
| System logs | `journalctl --vacuum-size=50M` |
| Orphaned packages | `apt-get autoremove --purge -y` |
| Unused Flatpak runtimes | `flatpak uninstall --unused -y` |
| User cache | empties `~/.cache` |
| Trash | empties `~/.local/share/Trash` (never ticked by default) |

Click "Clean selection", then confirm. System commands are grouped into one
`pkexec` prompt. The refresh button in the title bar ("Scan again") re-measures.

## Desktop Widgets

Launcher: "Desktop Widgets Settings (Rust)". The daemon `cosmic-widgets` runs as
the user service `cosmic-widgets-rs` and draws on the wallpaper layer, below
windows. Clicks pass through, except on the sticky note.

Widgets: Audio spectrum (bars, ring, wave), Clock, System gauges (CPU, RAM, GPU,
network), Now playing (MPRIS, with cover art), Weather (Open-Meteo), Sticky note
(editable, autosaved).

The settings window "Desktop widgets" lists these widgets plus "Appearance" and
"General". A chip in the title bar shows "Daemon running" or "Daemon stopped".
The title-bar menu has "Restart the widgets", "Reset all settings" and
"Uninstall everything…". Changes are hot-reloaded widget by widget.

Config: `~/.config/cosmic-widgets/config.json`. The spectrum needs `parec` and
`pactl`; otherwise the bars stay flat. Default font: Fira Sans.

```bash
systemctl --user restart cosmic-widgets-rs
journalctl --user -u cosmic-widgets-rs -f
```

## On-screen Keyboard

Launcher: "On-screen keyboard". Binary `pop-osk` (not `cosmic-osk`, which COSMIC
already ships).

Opens by itself on a text field in tablet mode, or on demand from the top bar
button, the launcher or `pop-osk toggle`. It never takes keyboard focus. Pages:
letters (labels follow the active keymap), digits and symbols, numeric keypad,
Fn keys with arrows, emoji. Shift, Ctrl, Alt and Super are sticky: one tap is
once, two taps lock.

```bash
pop-osk show | hide | toggle | status | quit
pop-osk panel add|remove|status
pop-osk doctor                  # protocol and layout diagnostics
```

For automatic appearance, install with `--autostart` (service `pop-osk`).
Show mode, layout, height and opacity are set in the Tablet Mode settings
(`osk_show` is `tablet`, `always` or `never`; default `tablet`). GTK and Qt apps
need `im-config -n none` and a new login to open the keyboard by themselves.

## Resource Optimizer

Launcher: "Resource Optimizer (Rust)". Window title "Resource optimizer".

Measures where memory goes (PSS) and proposes savings. Nothing changes without
a click. Sections:

1. COSMIC components: one switch each. A neutralized component is replaced by
   an inert stub in `~/.local/bin` and stays off at the next session.
2. Shutdown after inactivity: "Quit after" N minutes for resident tools; applies
   at the next launch of each tool.
3. System services: a copy button puts `sudo systemctl disable --now <unit>` in
   the clipboard. The window never runs `sudo`.
4. Essentials (`cosmic-comp`, `cosmic-panel`...): read-only.

"Apply now" neutralizes selected components without logging out. The refresh
button ("Measure again") re-reads memory.

```bash
cosmic-resources status
cosmic-resources disable NAME...    # effective next session
cosmic-resources enable NAME...     # restore
cosmic-resources apply
```

Uninstalling the tool restores all neutralized components.

## Pop Manager

Launcher: "Pop Manager (Rust)". Window title "Pop Manager".

One row per tool with badges (installed, update available) and a main button
"Install" or "Update"; a "..." menu offers reinstall and remove. "Update
everything" reinstalls only what is outdated. Removal asks for confirmation.
Release binaries are verified by SHA-256. If the repository is missing, a
"Clone the repository" button appears; on errors use "Retry".

Command line:

```bash
cosmic-pop-manager list
cosmic-pop-manager status [tool]
cosmic-pop-manager install <tool>
cosmic-pop-manager update [tool]
cosmic-pop-manager remove <tool>
```

Options include `-n` / `--dry-run`, `--json`, `--offline`, `--repo <dir>`.
Exit codes: 0 success, 1 failure, 2 usage error. The binary also has v1/v2
switching and `migrate` commands, which only apply to an older Python
generation of these tools that is not part of this repository.
