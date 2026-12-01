# cosmic-app-organizer

Desktop-style application grid organizer for COSMIC / Pop!_OS, written in GTK4-rs.

- Side rail: pages (name and app count; create / rename / delete / move or
  drag to reorder), then the folders of the shown page (a click scrolls to the
  folder; an app can be dropped on it).
- "Frequents" strip of pills with horizontal scrolling, compact grid.
- Folders are collapsible sections you create and name.
- 100% manual placement by drag and drop: reorder, change folder, change page;
  dropping on an empty area creates a folder named after the app's category.
- First launch is pre-filled by category, then everything can be rearranged.
- Right click on an app: Launch / Move to a page / Hide / Uninstall (Flatpak,
  Snap, APT via `pkexec`, or a local `.desktop` file).
- Add local `.deb` / `.flatpak` / `.flatpakref` / `.snap` packages.
- Keyboard: arrows in the grid, Down from the search, Left from the first
  column to reach the rail and Right to come back, Enter / Space to launch,
  Menu key for the context menu, Escape. Typing anywhere feeds the search;
  Escape clears the search, then closes (dialogs too); the focused tile is
  outlined.
- Incremental search (also filters "Frequents" and switches to the page that
  holds the results), built-in themes (`system` / `dark` / `light` / `oled` /
  `oled-nebula` / `transparent`) + user `style.css`.
- Uninstall / install / updates show the command output live, the window
  cannot be closed while it runs, a clear message appears when `pkexec` is
  cancelled or missing, and for APT the list of **other packages** that would
  be removed is shown before confirming (`apt-get -s remove`).
- Confirmation before deleting a folder or a page that contains apps.
- Launching carries the display context (Wayland activation token: the
  launched app takes focus).
- Data safety: an unreadable `layout.json` is kept as `layout.json.corrupt`
  instead of being overwritten; nothing is rewritten when the scan finds no
  app.
- Memory: the closed window is really freed in resident mode; GTK reference
  cycles (closures capturing their own widget) are undone with `downgrade()`;
  the heap is returned to the system after each close (`malloc_trim`) and the
  idle shutdown is armed on every close.

Configuration lives in `~/.config/cosmic-app-organizer/` (`layout.json`,
`config.json`, `usage.json`, `style.css`).

The single binary bundles every utility:

```text
cosmic-app-organizer                        open the window
cosmic-app-organizer panel    add|remove|status   top bar button
cosmic-app-organizer shortcut add|remove|status   Super key
cosmic-app-organizer shortcut menu-add|menu-remove|menu-status   Super+Space
cosmic-app-organizer --menu                 system menu, on demand
cosmic-app-organizer update   check|update        app update
cosmic-app-organizer --version | --help
```

`ORGANIZER_APPLET=1` switches to applet mode (launcher: no window buttons,
hides on a click elsewhere, resident process for instant reopening).
`POP_NO_LAYER_SHELL` is not used here (see *Layer-shell*).

## System menu (`--menu`)

Hierarchical Omarchy-style menu (Super+Space), filterable from the keyboard,
same binary and same theme as the grid (`config.json`: "OLED Nebula" etc.,
user `style.css`). **On-demand process**: it quits with its window, no daemon
and no resident timer (zero idle cost).

| Entry | Content |
|---|---|
| Applications | opens the organizer grid |
| Install | APT package (`apt-cache search`), Flatpak (`flatpak search`), `.deb` / `.flatpak` file |
| Uninstall | list of installed apps (same multi-backend logic as the grid) |
| Updates | everything (APT + Flatpak), APT only, Flatpak only, firmware (`fwupdmgr`), Update Center |
| Settings | `cosmic-settings <page>` panels (Wi-Fi, Bluetooth, Sound, Displays...) |
| Pop tools | Maintenance, Sync, Bridge, Optimizer, Tablet mode, Widgets, Pop Manager |
| Style | COSMIC light / dark toggle (writes `is_dark`, like cosmic-settings) |
| System | lock, suspend; log out, restart, power off (with confirmation) |

An entry whose command or `.desktop` is missing is hidden (an empty submenu
disappears). Keyboard: typing = flat filter over all entries (accent
insensitive), Up/Down to navigate, Enter to open / run, Escape or Backspace on
an empty field = previous level, Escape at the root = close. APT / Flatpak
searches run in a thread, 250 ms after the last keystroke, one at a time.
Installs / updates run in a terminal (`cosmic-term`, otherwise a common
terminal) that stays open so the output can be read; elevation goes through
`pkexec`.

Super+Space: `install.sh --menu` or
`cosmic-app-organizer shortcut menu-add` (`.bak` backup on first add, the
"Super alone" entry is never touched; any other use of the combination makes
the add refuse). `menu-remove` removes the entry.

The menu forces the Cairo renderer (`GSK_RENDERER=cairo` if unset): ~40 MB RSS
and ~70 ms until the window is shown, versus ~137 MB and ~260 ms with the
default GL renderer. With the `layer-shell` feature, the menu becomes a
centered overlay surface that takes the keyboard on open.
`ORGANIZER_MENU_BENCH=<ms>` prints time / memory / CPU on stderr.
The grid does the same (Cairo rendering if `GSK_RENDERER` is unset, search
cursor without blinking): ~64 MB at first render versus ~168 MB with the GL
renderer. The setting is not passed on to launched applications.

## Dependencies

- **build**: `rustup` (stable toolchain) + GTK 4 >= 4.12 development files
  (`libgtk-4-dev`, present on Pop!_OS 24.04).
- **runtime**: COSMIC session, `gdbus` (quick toggle in applet mode),
  `pkexec` (APT/Snap uninstall, `.deb`/`.snap` install), `flatpak`, `dpkg`
  (resolves an app's APT package), optional `gh` (update from a private
  repository).

## Build

```bash
source ~/.cargo/env
cargo build --release -p cosmic-app-organizer
# -> target/release/cosmic-app-organizer
```

Quality (everything must pass):

```bash
cargo fmt   -p cosmic-app-organizer -- --check
cargo clippy -p cosmic-app-organizer --all-targets -- -D warnings
cargo test  -p cosmic-app-organizer
```

## Installation (no sudo)

```bash
cd crates/organizer/dist
./install.sh                 # binary + .desktop launchers (COSMIC library)
./install.sh --panel         # + top bar button (next to the native one)
./install.sh --super         # + Super key -> organizer (replaces AppLibrary)
./install.sh --panel --super
./install.sh uninstall
./install.sh --help
```

`install.sh` looks for the binary in this order:

1. `$ORGANIZER_BIN` (explicit path);
2. `crates/organizer/dist/bin/<arch>/cosmic-app-organizer` (release binary);
3. `target/release/cosmic-app-organizer` (existing build);
4. `cargo build --release` (fallback, `cargo` required).

Locations:

| Path | Content |
|---|---|
| `~/pop-tools/apps/organizer/cosmic-app-organizer` | binary |
| `~/pop-tools/apps/organizer/organizer-launch.sh` | "quick toggle" launcher (D-Bus Activate, otherwise resident launch) |
| `~/pop-tools/apps/organizer/VERSION` | version from `crates/organizer/Cargo.toml` (update marker) |
| `~/.local/share/applications/com.github.cosmicapporganizer.rs*.desktop` | 3 launchers (window, internal `NoDisplay` applet target, top bar button) |
| `~/.config/cosmic-app-organizer/` | configuration |

The organizer has no service/daemon: nothing to disable in systemd. `--panel` /
`--super` add the top bar button and Super key entry (`.bak` backup on first
add); `uninstall` removes them.

### Uninstall

```bash
cd crates/organizer/dist && ./install.sh uninstall
```

Removes the binary, the launcher, the `VERSION` marker, the 3 `.desktop` files,
and undoes the top bar button + Super key if they pointed at this binary.
**Does not touch** `~/.config/cosmic-app-organizer/`.

## Layer-shell (optional, disabled by default)

In applet mode, the window becomes an overlay surface (out of the taskbar /
Alt-Tab) when `gtk4-layer-shell` is present. Here it is a **Cargo feature**
disabled by default, because `libgtk4-layer-shell-dev` is not a base Pop!_OS
dependency:

```bash
cargo build --release -p cosmic-app-organizer --features layer-shell
```

The default build (normal window) works without this library.
`organizer-launch.sh` exposes `~/.local/lib/libgtk4-layer-shell.so` to the
dynamic loader if it exists (binary built with the feature).

## Notes

- **Auto-updater (`cosmic-app-organizer update`)**: **functional but not
  finalized**. It compares the local version to `crates/organizer/Cargo.toml`
  published on GitHub (`raw.githubusercontent.com`, `gh` fallback for a private
  repository), downloads the branch tarball and replays `dist/install.sh`. It
  targets the **branch**, not GitHub *releases* with per-architecture assets
  (none exist yet). Transport is `curl` / `gh` rather than an embedded TLS
  stack. To revisit once releases exist (prebuilt asset + SHA-256 check).
- **`.desktop` metadata**: `gio-rs` does not expose `Gio.DesktopAppInfo`. An
  index of the `.desktop` files is rebuilt (same folders as GIO) to read
  `Categories`, `X-Flatpak`, `X-SnapInstanceName` and the file path; icon,
  display name and launching are still provided by `GAppInfo`.
- **Writing `layout.json` / `config.json`**: atomic (`.tmp` + `rename`). The
  content keeps the `json.dump(indent=2, ensure_ascii=False)` format
  byte-for-byte.
- **Language**: English only.
