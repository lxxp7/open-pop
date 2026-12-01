<p align="center"><img src="assets/logo-wordmark.svg" width="420" alt="open-pop"></p>

# open-pop

open-pop is a set of eight small desktop tools for Pop!_OS 24.04 with the COSMIC
desktop, written in Rust. Most use GTK4; the on-screen keyboard and the desktop
widgets draw straight onto Wayland surfaces with no GTK. Every tool installs
without `sudo`, under `~/pop-tools/apps/<tool>/`, and appears in the COSMIC
application library.

## How it fits together

![architecture](assets/architecture.svg)

- `crates/common` holds the shared base: atomic JSON config, XDG paths,
  subprocess helpers. `crates/ui-common` holds the shared GTK4 front-end
  (themes, CSS, dialogs).
- Each tool is one crate with its own `dist/install.sh`, `.desktop` launchers
  and, where needed, a systemd user unit.
- `install.sh` at the repository root runs the crates' installers.
  `manifest.json` describes every tool for Pop Manager and the release script.
- Pop Manager installs, updates and removes the tools afterwards, and downloads
  release binaries verified by SHA-256.

## Tools

| Tool | Key | Binary | What it does |
|------|-----|--------|--------------|
| [Application Organizer](crates/organizer/) | `organizer` | `cosmic-app-organizer` | Application grid with pages and folders, drag and drop, uninstall, `.deb`/`.flatpak` install, system menu (Super+Space). |
| [Tablet Mode](crates/tabletd/) | `tablet-mode` | `cosmic-tabletd`, `cosmic-tablet-settings` | Automatic screen rotation from the accelerometer, rotation lock, settings window, bar button. |
| [Update Center](crates/update-center/) | `update-center` | `cosmic-update-center` | APT and Flatpak updates in one window, periodic notification. |
| [Maintenance](crates/maintenance/) | `maintenance` | `cosmic-maintenance` | Disk cleanup. Shows sizes before deleting anything. |
| [Desktop Widgets](crates/widgets/) | `widgets` | `cosmic-widgets`, `cosmic-widgets-settings` | Audio spectrum, clock, gauges, now playing, weather, sticky note on the wallpaper. |
| [On-screen Keyboard](crates/osk/) | `osk` | `pop-osk` | Touch keyboard that opens on text fields or from a bar button. |
| [Resource Optimizer](crates/session-trim/) | `session-trim` | `cosmic-resources` | Measures memory use and lets you switch off unused COSMIC components. |
| [Pop Manager](crates/pop-manager/) | `pop-manager` | `cosmic-pop-manager`, `cosmic-pop-manager-gui` | Installs, updates and removes the other tools. |

## Quick start

```bash
git clone https://github.com/OWNER/open-pop.git ~/open-pop
cd ~/open-pop
sudo apt install build-essential pkg-config libgtk-4-dev libwayland-dev \
  libxkbcommon-dev libfontconfig1-dev libfreetype-dev
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
./install.sh
```

The installer shows a numbered menu. Other modes:

```bash
./install.sh --list              # list tools and where each binary comes from
./install.sh --all               # install everything
./install.sh organizer osk       # install only these tool keys
./install.sh --dry-run --all     # print what would run
```

## Documentation

| Manual | Content |
|--------|---------|
| [docs/INSTALL.md](docs/INSTALL.md) | Requirements, installer modes, uninstall, troubleshooting. |
| [docs/USER-MANUAL.md](docs/USER-MANUAL.md) | How to use each tool. |
| [docs/BUILD-DEPENDENCIES.md](docs/BUILD-DEPENDENCIES.md) | System packages and toolchain, per tool. |
| [docs/AGENT-MANUAL.md](docs/AGENT-MANUAL.md) | Repository guide for AI coding agents and contributors. |

Each crate also has its own `README.md` with design notes.

## License

MIT, see [LICENSE](LICENSE).
