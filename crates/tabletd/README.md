# cosmic-tabletd

Automatic screen rotation daemon for COSMIC (Pop!_OS). It listens to the
accelerometer through `iio-sensor-proxy` (D-Bus `net.hadess.SensorProxy`) and
applies the rotation with `cosmic-randr`.

- No Python interpreter, no GTK dependency.
- ~0 % CPU when nothing moves (blocked on the D-Bus signal stream).
- Binary ~1.3 MB, target RSS < 3 MB.

The daemon is installed together with its settings window and top bar button,
which live in the [`tablet-settings`](../tablet-settings/) crate
(`cosmic-tablet-settings`). The daemon also exposes a small library (`tabletd`:
configuration, `cosmic-randr`, virtual keyboard launch) that the settings reuse:
both read and write exactly the same file.

## Runtime dependencies

- a **COSMIC** session (`cosmic-randr` in the `PATH`);
- **`iio-sensor-proxy`** running: `sudo apt install iio-sensor-proxy`;
- to build it yourself: `rustup` (stable toolchain). GTK is **not** required.

## Installation (no sudo)

```bash
cd crates/tabletd/dist
./install.sh              # daemon + systemd --user service + settings and launcher
./install.sh --panel      # + "Tablet mode" button in the top bar
./install.sh --no-gui     # daemon only
./install.sh uninstall
```

`install.sh` looks for the binary in this order:

1. `$TABLETD_BIN` (explicit path);
2. `crates/tabletd/dist/bin/<arch>/cosmic-tabletd` (release binary);
3. `target/release/cosmic-tabletd` (existing build);
4. `cargo build --release` (fallback, `cargo` required).

The settings (`cosmic-tablet-settings`) are searched in the same order
(`$TABLET_SETTINGS_BIN`, `dist/bin/<arch>/`, next to the daemon,
`target/release/`, then a build in a source tree); without them the daemon is
still installed. The `VERSION` marker is the one from `crates/tabletd/Cargo.toml`.

Locations:

| Path | Content |
|---|---|
| `~/pop-tools/apps/tablet-mode/cosmic-tabletd` | binary |
| `~/pop-tools/apps/tablet-mode/cosmic-tablet-settings` | settings (GTK4) |
| `~/pop-tools/apps/tablet-mode/VERSION` | version from `crates/tabletd/Cargo.toml` (update marker) |
| `~/.config/systemd/user/cosmic-tablet-mode-rs.service` | service (`ExecStart` points to the binary) |
| `~/.local/share/applications/` | `com.github.cosmictabletmode.rs*.desktop` launchers (settings and bar button) |
| `~/.config/cosmic-tablet-mode/config.json` | shared configuration |

Only one rotation daemon must run at a time: the installer disables an older
`cosmic-tablet-mode.service` if one is active, and the `.service` declares
`Conflicts=cosmic-tablet-mode.service`.

## Configuration

`~/.config/cosmic-tablet-mode/config.json`

| Key | Default | Role |
|-----|---------|------|
| `output` | `""` | target screen (empty = first active screen, e.g. `eDP-1`) |
| `auto_rotate` | `true` | automatic rotation (`false` = locked) |
| `settle_ms` | `700` | stability required before applying (debounce) |
| `mapping` | `normal/bottom-up/left-up/right-up` -> `normal/rotate180/rotate90/rotate270` | sensor orientation -> `cosmic-randr` transform |
| `osk_command` | `""` | virtual keyboard command |
| `osk_auto` | `false` | opt-in (see below) |
| `osk_show`, `osk_layout`, `osk_height`, `osk_opacity` | `tablet`, `auto`, `38`, `100` | optional settings of the `pop-osk` virtual keyboard (see `crates/osk/README.md`). Tolerant reading (unknown or out-of-range value = default / clamped); unknown keys of the file are kept on write |

### Tablet mode marker

On every applied rotation the daemon creates (rotated screen) or removes
(`normal`) `$XDG_RUNTIME_DIR/cosmic-tablet-mode.active`; `pop-osk` checks it when
a text field takes focus (`osk_show = tablet`).

### `osk_auto` (virtual keyboard driven by the daemon)

With `osk_auto: true` **and** `osk_command` set (or, with an empty
`osk_command`, the `pop-osk` keyboard if installed in `~/pop-tools/apps/osk` or
the `PATH`; a typed command is never replaced), `cosmic-tabletd` launches the
keyboard when the screen goes to a rotated orientation and closes it on return
to `normal`. `osk_command` is split shell-style (quotes handled) and launched in
its own process group.

With `osk_auto` missing or `false`, the daemon never touches the keyboard.

```jsonc
// example
"osk_command": "onboard",
"osk_auto": true
```

## Usage

```bash
systemctl --user status  cosmic-tablet-mode-rs
systemctl --user restart cosmic-tablet-mode-rs
systemctl --user disable --now cosmic-tablet-mode-rs
journalctl --user -u cosmic-tablet-mode-rs -f
```

The daemon rereads the config on **every** sensor event: changing the lock, the
`mapping` or `settle_ms` takes effect at the next rotation, without a restart.

Exit: the daemon only stops by itself with a **failure** (non-zero code) if the
D-Bus stream is lost (`iio-sensor-proxy` restart); `Restart=on-failure` then
restarts it. A deliberate `stop` (SIGTERM) is a clean shutdown.

## Uninstall

```bash
cd crates/tabletd/dist && ./install.sh uninstall
# or manually:
systemctl --user disable --now cosmic-tablet-mode-rs
rm -f ~/.config/systemd/user/cosmic-tablet-mode-rs.service
rm -rf ~/pop-tools/apps/tablet-mode
rm -f ~/.local/share/applications/com.github.cosmictabletmode.rs.*.desktop
# the config ~/.config/cosmic-tablet-mode/ is kept
```
