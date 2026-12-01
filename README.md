# Pop!_OS / COSMIC tools

A collection of small utilities for Pop!_OS 24.04 with the COSMIC desktop,
written in Rust + GTK4. Each tool installs **without sudo**, under
`~/pop-tools/apps/`, and shows up in the application library.

## Installation

```bash
git clone https://github.com/OWNER/open-pop.git ~/open-pop
cd ~/open-pop
./install.sh
```

The installer shows a menu and lets you choose what to install:

```
  1) Pop Manager                  Installs, updates and removes the other tools (recommended)
  2) Application Organizer        Grid with pages and folders...
  3) Tablet Mode                  Automatic screen rotation...
  4) Update Center                APT + Flatpak in a single window...
  ...

  Enter the numbers separated by spaces (e.g. 1 4)
```

Other uses:

```bash
./install.sh --list             # list the tools
./install.sh --all              # install everything
./install.sh organizer osk      # install only those
./install.sh --dry-run --all    # show what would be done, without doing anything
```

A tool is installed from a release binary if one is present (`<TOOL>_BIN`,
`crates/<crate>/dist/bin/<arch>/` or `target/release/`), otherwise it is built
with `cargo` (install it with [rustup](https://rustup.rs)). Building needs the
GTK 4 development files:

```bash
sudo apt install pkg-config libgtk-4-dev libwayland-dev libxkbcommon-dev \
  libfontconfig1-dev libfreetype-dev
```

Afterwards, `cosmic-pop-manager` (see `crates/pop-manager/`) installs, updates
and removes the tools, and downloads the binaries of the GitHub releases
(verified by SHA-256). To make a release: `scripts/make-release.sh`
(`--publish` to send it).

## The tools

| Tool | Description |
|------|-------------|
| **[Pop Manager](crates/pop-manager/)** | Installs, updates and removes the tools of this collection; verifies release binaries by SHA-256. |
| **[Application Organizer](crates/organizer/)** | Application grid with **pages** and **folders** that can be reorganized by drag and drop. Uninstall (Flatpak/Snap/APT), install of local `.deb`/`.flatpak` packages, system updates, themes, top bar button and Super shortcut. |
| **[Tablet Mode](crates/tabletd/)** | Automatic screen rotation from the accelerometer, rotation lock, manual rotation, settings window and bar button. For convertible PCs. |
| **[Update Center](crates/update-center/)** | Unified APT + Flatpak view, one-click update, periodic notification. |
| **[Maintenance](crates/maintenance/)** | Analysis and cleanup: APT cache, logs, orphaned packages, Flatpak runtimes, user cache, trash. Shows sizes **before** acting. |
| **[Desktop Widgets](crates/widgets/)** | Audio spectrum, clock, system gauges, now playing, weather and sticky notes on the wallpaper, with their [settings](crates/widgets-settings/). |
| **[On-screen Keyboard](crates/osk/)** | Touch keyboard that opens on text fields (tablet mode) or from a bar button. |
| **[Resource Optimizer](crates/session-trim/)** | Window that measures live where memory goes and lets you reclaim it: neutralizing unused COSMIC components, system services state, and shutdown after inactivity of resident tools. |

Each crate contains its own detailed `README.md` and its `dist/install.sh`.

## Uninstall

`cosmic-pop-manager` removes a tool. Each tool's `dist/install.sh uninstall`
does the same by hand: it deletes the tool's folder in `~/pop-tools/apps/` and
its `.desktop` file in `~/.local/share/applications/`.

## License

MIT, see [LICENSE](LICENSE).
