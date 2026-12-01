# cosmic-update-center

**APT + Flatpak** update center for COSMIC / Pop!_OS (GTK4-rs). COSMIC has no
unified view: this one lists everything, updates in one click, and notifies
when something new arrives.

A single binary bundles four parts:

```text
cosmic-update-center                      opens the window
cosmic-update-center check                counts updates, notifies
cosmic-update-center panel add|remove|status   top bar button
cosmic-update-center --version | --help
```

The detection is shared between the window and the checker.

## Features

- **Unified list** of APT (`old -> new`) + Flatpak (`version (branch)`);
- **Update everything** in one click: `pkexec apt-get upgrade -y` (never
  `full-upgrade`: it removes no package) then `flatpak update -y`;
- **Check for updates** (`pkexec apt-get update`) from the interface;
- **Command output** shown in blocks during the update;
- **Automatic notification** every 6 h (and 5 min after session start) when
  updates arrive, without notifying again while nothing changes;
- Optional **top bar button**.

## Detection

| Source | Command |
|---|---|
| APT | `apt list --upgradable`: lines `name/repo version arch [upgradable from: old]` |
| Flatpak | `flatpak remote-ls --updates --columns=application,version,branch` (tab-separated columns) |

## Notification

`org.freedesktop.Notifications` over D-Bus (`zbus`), **not** `notify-send`
(absent from Pop!_OS 24.04 by default). Deduplication state in
`~/.cache/cosmic-update-center-rs/state` (`"apt:flat"`), also read by the window
at startup for an instant summary.

## Dependencies

- **build**: `rustup` + GTK 4 >= 4.12 development files (`libgtk-4-dev`).
- **runtime**: COSMIC session; `apt`, `flatpak`, `pkexec`; D-Bus session bus
  (notification). No `sudo` at install.

## Build

```bash
source ~/.cargo/env
cargo build --release -p cosmic-update-center     # -> target/release/cosmic-update-center

cargo fmt    -p cosmic-update-center -- --check
cargo clippy -p cosmic-update-center --all-targets -- -D warnings
cargo test   -p cosmic-update-center
```

## Installation (no sudo)

```bash
cd crates/update-center/dist
./install.sh              # binary + launchers + check timer
./install.sh --panel      # + top bar button
./install.sh uninstall
./install.sh --help
```

| Path | Content |
|---|---|
| `~/pop-tools/apps/update-center/cosmic-update-center` | binary (GUI + `check` + `panel`) |
| `~/pop-tools/apps/update-center/VERSION` | version from `Cargo.toml` (update marker) |
| `~/.config/systemd/user/cosmic-update-center-rs.{service,timer}` | periodic check (`ExecStart` -> `... check`) |
| `~/.local/share/applications/com.github.cosmicupdatecenter.rs*.desktop` | launcher + top bar button |
| `~/.cache/cosmic-update-center-rs/state` | checker state |

Only one checker must run: `install.sh` disables an older
`cosmic-update-center.timer` if one is active, and the `.service` declares
`Conflicts=cosmic-update-center.service`. The top bar button is exclusive (same
RON `plugins_wings`): `--panel` switches to it (`.bak` backup, reversible).

## Design notes

- **Scan off the main thread**: `list_apt` / `list_flatpak` and the update
  commands run on a worker thread (`async-channel` +
  `glib::spawn_future_local`, like `crates/organizer`), so the window never
  blocks during `apt list`.
- **Single binary**: `check` embeds libgtk (`NEEDED` link) without ever
  initializing it (peak RSS ~91 MB). A GTK-free `check` binary (separate crate)
  is possible if the footprint of the `oneshot` becomes an issue.
- **`paneltool`**: textual insertion after the `], [` marker (2nd list, right
  wing); `.bak` backup, `remove` deletes the lines carrying the id.
- **CSS classes** (`title-3`, `heading`, `boxed-list`, `dim-label`): provided by
  the COSMIC theme, no embedded CSS provider.

## Not done

- No updater; the `VERSION` marker is ready for a manager.
- A `check` binary without a GTK dependency.
- The populated list view could not be exercised in session (system up to
  date); the parsing is covered by unit tests.
