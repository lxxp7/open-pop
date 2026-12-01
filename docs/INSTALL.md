# Installation manual

## Requirements

- Pop!_OS 24.04 with the COSMIC desktop (Wayland session).
- x86_64 for prebuilt release binaries (`scripts/make-release.sh` refuses other
  machines). Other architectures can build from source.
- Build dependencies and Rust: see [BUILD-DEPENDENCIES.md](BUILD-DEPENDENCIES.md).
- No `sudo` is needed to install. `sudo` is only used by you, to install the
  build packages with apt.

## 1. Get the sources

```bash
git clone https://github.com/OWNER/open-pop.git ~/open-pop
cd ~/open-pop
```

## 2. Build dependencies

```bash
sudo apt install build-essential pkg-config libgtk-4-dev libwayland-dev \
  libxkbcommon-dev libfontconfig1-dev libfreetype-dev
```

## 3. Rust toolchain

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
. ~/.cargo/env
cargo --version
```

Skip steps 2 and 3 if every binary is already available (see "Where the binary
comes from").

## 4. Run the installer

```bash
./install.sh
```

Type the numbers of the tools separated by spaces (for example `1 4`), `a` for
everything, or press Enter to cancel.

| Command | Effect |
|---------|--------|
| `./install.sh` | Interactive menu. |
| `./install.sh --list` (`-l`) | List the tools and the binary source of each. |
| `./install.sh --all` (`-a`) | Install every tool. |
| `./install.sh <key> [<key>...]` | Install only those tools. |
| `./install.sh --dry-run ...` (`-n`) | Print what would run, change nothing. |
| `./install.sh --help` (`-h`) | Print the header of the script. |

Tool keys: `pop-manager`, `organizer`, `tablet-mode`, `update-center`,
`maintenance`, `widgets`, `osk`, `session-trim`. An unknown key prints
`Unknown tool` and counts as a failure; an unknown option exits with code 2.

### Where the binary comes from

For each tool the installer takes the first of:

1. The environment variable `<TOOL>_BIN` (path to an executable).
2. `crates/<crate>/dist/bin/<arch>/<binary>` (a release binary).
3. `target/release/<binary>` (an existing build).
4. `cargo build --release` (needs `cargo`).

| Key | Variable | Binary |
|-----|----------|--------|
| `pop-manager` | `POPMANAGER_BIN` | `cosmic-pop-manager-gui` |
| `organizer` | `ORGANIZER_BIN` | `cosmic-app-organizer` |
| `tablet-mode` | `TABLETD_BIN` | `cosmic-tabletd` |
| `update-center` | `UPDATECENTER_BIN` | `cosmic-update-center` |
| `maintenance` | `MAINTENANCE_BIN` | `cosmic-maintenance` |
| `widgets` | `WIDGETS_BIN` | `cosmic-widgets` |
| `osk` | `OSK_BIN` | `pop-osk` |
| `session-trim` | `RESOURCES_BIN` | `cosmic-resources` |

`./install.sh --list` shows which source applies to each tool right now.

### Install location

Base directory: `~/pop-tools` (override with an absolute `POP_TOOLS_HOME`).

| Path | Content |
|------|---------|
| `~/pop-tools/apps/<key>/` | Binaries, a `VERSION` marker. |
| `~/.local/share/applications/` | `.desktop` launchers. |
| `~/.config/systemd/user/` | User units (Tablet Mode, Update Center, Widgets, On-screen Keyboard). |
| `~/.local/bin/` | Links for `pop-osk`, `session-trim-rs`, `cosmic-pop-manager`. |

## Per-tool installers

Each crate has `crates/<crate>/dist/install.sh` with extra options. Run it
directly for these.

| Tool | Command | Options |
|------|---------|---------|
| Organizer | `crates/organizer/dist/install.sh` | `--panel` top bar button, `--super` Super key opens the organizer, `--menu` Super+Space opens the system menu |
| Tablet Mode | `crates/tabletd/dist/install.sh` | `--panel` top bar button, `--no-gui` daemon only |
| Update Center | `crates/update-center/dist/install.sh` | `--panel` top bar button |
| Maintenance | `crates/maintenance/dist/install.sh` | none |
| Widgets | `crates/widgets/dist/install.sh` | `--no-gui` daemon only, `--launcher` extra launcher that restarts the daemon, `--settings-only` |
| On-screen Keyboard | `crates/osk/dist/install.sh` | `--autostart` enable the service at login, `--panel` top bar button |
| Resource Optimizer | `crates/session-trim/dist/install.sh` | none |
| Pop Manager | `crates/pop-manager/dist/install.sh` | none |

After `--panel`, restart the panel to show the button: `pkill cosmic-panel`
(it restarts by itself).

## Uninstall

Per tool:

```bash
crates/<crate>/dist/install.sh uninstall
```

Or with Pop Manager: `cosmic-pop-manager remove <tool>`.

What uninstall does: removes the binaries, launchers, links and user units; for
the Organizer and Tablet Mode it also removes the bar button and shortcuts it
added; for the Resource Optimizer it restores the neutralized COSMIC
components first. Settings under `~/.config/` are kept. Delete them by hand if
you want a clean slate.

## Releases

`scripts/make-release.sh` builds the binaries listed in `manifest.json` into
`release-v<VERSION>/` with `VERSIONS` and `SHA256SUMS`. Add `--publish` to
create the GitHub release (clean tree and pushed commit required). Pop Manager
verifies each asset against `SHA256SUMS` before installing it.

## Troubleshooting

| Message or symptom | Cause and fix |
|--------------------|---------------|
| `neither a release binary nor cargo` | No binary found and `cargo` not in `PATH`. Install rustup and run `. ~/.cargo/env`, or set `<TOOL>_BIN`. |
| `no binary found and 'cargo' is missing` | Same, from a crate installer. |
| `Unknown tool: <key>` | Typo. Run `./install.sh --list`. |
| `POP_TOOLS_HOME must be an absolute path` | Set it to a path starting with `/`. |
| Build fails: `pkg-config` cannot find `gtk4`, `xkbcommon`, `wayland-client` or `fontconfig` | Install the apt packages from step 2. |
| Build fails with a GTK version error | GTK 4.12 or newer is required; Pop!_OS 24.04 has it. |
| Tool not in the application library | Run `update-desktop-database ~/.local/share/applications` or log out and in. |
| `iio-sensor-proxy inactive` (Tablet Mode) | `sudo apt install iio-sensor-proxy`. Only convertibles with an accelerometer rotate. |
| `cosmic-randr not found` | Run from a COSMIC session. |
| `gdbus not found` (Organizer) | Install `libglib2.0-bin`. The quick toggle becomes a plain launch. |
| `not a Wayland session: the widgets (layer-shell) will not appear` | Log in to the COSMIC Wayland session. |
| Tablet Mode settings missing | The settings binary was not found and could not be built; the daemon is still installed. Provide `TABLET_SETTINGS_BIN` or install cargo, then rerun. Same for Widgets with `WIDGETS_SETTINGS_BIN`. |
| Services not running | `systemctl --user status <unit>` and `journalctl --user -u <unit> -f`. Units: `cosmic-tablet-mode-rs`, `cosmic-update-center-rs.timer`, `cosmic-widgets-rs`, `pop-osk`. |
| On-screen keyboard does not open in GTK or Qt apps | Run `im-config -n none`, then log out and in. The manual button works everywhere. `pop-osk doctor` prints diagnostics. |
