# cosmic-resources

Resource optimizer for COSMIC / Pop!_OS (GTK4-rs). A window that **measures**
where memory goes and **proposes** to reclaim it: nothing is applied without a
click.

Four sections:

1. **COSMIC components** that can be neutralized. `cosmic-session` hardcodes its
   list and invokes them *by name*, through the `PATH`: an inert replacement in
   `~/.local/bin` (which comes before `/usr/bin`) is enough to stop them from
   starting. One switch per component, memory measured live.
2. **Shutdown after inactivity** of resident home-made tools: writes
   `idle_quit_minutes` into `~/.config/cosmic-resources/config.json`, a key
   already read by `cosmic-app-organizer` (and future resident tools).
3. **System services**: measured memory + a "copy" button that puts
   `sudo systemctl disable --now <unit>` in the clipboard. The window never
   touches services itself (that needs `sudo`).
4. **Essentials** (`cosmic-comp`, `cosmic-panel`...): read-only, to show where
   the rest goes.

Memory is measured as **PSS** (`/proc/<pid>/smaps_rollup`), not RSS: RSS would
count shared libraries several times.

## Subcommands

The binary also bundles a command-line interface:

```text
cosmic-resources                       opens the window
cosmic-resources status                state + memory of each component
cosmic-resources disable NAME...       neutralize (effective at the next session)
cosmic-resources enable  NAME...       restore
cosmic-resources apply                 neutralize now, without reopening the session
cosmic-resources --version | --help
```

`install.sh` creates a link `~/.local/bin/session-trim-rs` to the binary.

## Dependencies

- **build**: `rustup` + GTK 4 >= 4.12 development files (`libgtk-4-dev`,
  available on Pop!_OS 24.04).
- **runtime**: COSMIC session; `pgrep`, `systemctl` (readings); `kill`
  ("Apply now"). No `sudo`.

## Build

```bash
source ~/.cargo/env
cargo build --release -p cosmic-resources    # -> target/release/cosmic-resources

cargo fmt   -p cosmic-resources -- --check
cargo clippy -p cosmic-resources --all-targets -- -D warnings
cargo test  -p cosmic-resources
```

## Installation (no sudo)

```bash
cd crates/session-trim/dist
./install.sh              # binary + CLI link + .desktop launcher
./install.sh uninstall    # removes the binary AND restores the neutralized components
./install.sh --help
```

`install.sh` looks for the binary in this order: `$RESOURCES_BIN`,
`crates/session-trim/dist/bin/<arch>/`, `target/release/`, `cargo build --release`.

| Path | Content |
|---|---|
| `~/pop-tools/apps/session-trim/cosmic-resources` | binary |
| `~/pop-tools/apps/session-trim/VERSION` | version from `Cargo.toml` (update marker) |
| `~/.local/bin/session-trim-rs` | link to the binary (CLI) |
| `~/.local/share/applications/com.github.cosmicresources.rs.desktop` | launcher |
| `~/.config/cosmic-resources/config.json` | configuration |
| `~/.local/bin/cosmic-*` (marked `# session-trim shim`) | inert replacements |

No service: the tool is launched on demand.

`./install.sh uninstall` **restores** the neutralized components, then removes
the binary, the CLI link and the `.desktop`. It does **not** touch
`~/.config/cosmic-resources/`.

## Design notes

- **Measurement off the main thread**: the ~15 subprocesses (`pgrep` /
  `systemctl`) run on a worker thread and a snapshot is applied through
  `async-channel` + `glib::spawn_future_local`, so the window never freezes.
- **Config write**: atomic via `common::config::save_atomic` (`.tmp` +
  `rename`). Unknown keys of the file are kept.
- **Remeasure timer** disarmed when the window closes.
- **CSS classes** (`heading`, `title-4`, `caption`, `boxed-list`, `frame`,
  `numeric`): provided by the COSMIC theme; no embedded CSS provider.

## Not done

- No updater; the `VERSION` marker exists for a future manager.
- Supervising the idle shutdown from a daemon / systemd timers was not kept:
  each resident tool reads `idle_quit_minutes` and shuts itself down (already
  in place in `cosmic-app-organizer`).
