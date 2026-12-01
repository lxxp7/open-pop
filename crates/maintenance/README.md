# cosmic-maintenance

Disk cleanup for COSMIC / Pop!_OS (GTK4-rs). **Analyzes and shows sizes BEFORE
acting**, then only deletes what is checked.

## What can be analyzed / cleaned

| Task | Size measured by | Cleanup | Root? |
|---|---|---|---|
| APT package cache | `du -sb /var/cache/apt/archives` | `apt-get clean` | yes |
| System logs | `journalctl --disk-usage` | `journalctl --vacuum-size=50M` | yes |
| Unneeded packages | *(count via `apt-get -s autoremove --purge`)* | `apt-get autoremove --purge -y` | yes |
| Orphaned Flatpak runtimes | *(computed during the cleanup)* | `flatpak uninstall --unused -y` | no |
| User cache | `du -sb ~/.cache` | empties `~/.cache` | no |
| Trash | `du -sb ~/.local/share/Trash` | empties `~/.local/share/Trash/{files,info}` | no |

- **Root commands are grouped** in a single `pkexec sh -c "a ; b"`: one
  password prompt only.
- The **trash** holds personal data: **never checked by default**.
- A confirmation box ("Confirm") before any cleanup lists the chosen items.
- Command output is shown live in a non-modal window.

## Dependencies

- **build**: `rustup` + GTK 4 >= 4.12 development files (`libgtk-4-dev`).
- **runtime**: COSMIC session; `du`, `journalctl`, `apt-get`, `flatpak`,
  `pkexec`, `sh`. No `sudo` at install.

## Build

```bash
source ~/.cargo/env
cargo build --release -p cosmic-maintenance     # -> target/release/cosmic-maintenance

cargo fmt    -p cosmic-maintenance -- --check
cargo clippy -p cosmic-maintenance --all-targets -- -D warnings
cargo test   -p cosmic-maintenance
```

## Command line

The window only opens without an argument.

```text
cosmic-maintenance              opens the window
cosmic-maintenance --version | --help
cosmic-maintenance <other>      error, exit code 2  (never opens the window)
```

## Installation (no sudo)

```bash
cd crates/maintenance/dist
./install.sh              # binary + .desktop launcher
./install.sh uninstall
./install.sh --help
```

`install.sh` looks for the binary in this order: `$MAINTENANCE_BIN`,
`crates/maintenance/dist/bin/<arch>/`, `target/release/`, `cargo build --release`.

| Path | Content |
|---|---|
| `~/pop-tools/apps/maintenance/cosmic-maintenance` | binary |
| `~/pop-tools/apps/maintenance/VERSION` | version from `Cargo.toml` (update marker) |
| `~/.local/share/applications/com.github.cosmicmaintenance.rs.desktop` | launcher |

No service, no config file: the tool persists nothing.

## Design notes

- **Analysis and cleanup off the main thread**: `du` / `journalctl` /
  `apt-get -s` and the cleanup commands run on a worker thread
  (`async-channel` + `glib::spawn_future_local`, like `crates/organizer`), so
  the window never blocks during the analysis.
- **Command output**: `stdout` is read line by line, `stderr` is drained by a
  dedicated thread.
- **CSS classes** (`title-3`, `heading`, `dim-label`, `boxed-list`): provided
  by the COSMIC theme, no embedded CSS provider.
- **No config.**
- No updater; the `VERSION` marker is ready for a manager.
