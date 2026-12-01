# Build dependencies

What you need to compile open-pop from source. The installer builds with
`cargo build --release` when no prebuilt binary is found.

## Toolchain

| Item | Requirement |
|------|-------------|
| Rust | Stable, edition 2021, installed with [rustup](https://rustup.rs). `clippy` and `rustfmt` components for development. |
| C compiler | `build-essential` (the `rustls` TLS stack used by `ureq` and several `-sys` crates compile C). |
| `pkg-config` | Locates the system libraries below. |
| Network | First build downloads crates from crates.io. `cargo test --offline` needs them already cached. |

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
. ~/.cargo/env
rustup component add clippy rustfmt
```

## System packages (apt)

The set used by `.github/workflows/release.yml`, plus `build-essential`:

```bash
sudo apt install build-essential pkg-config libgtk-4-dev libwayland-dev \
  libxkbcommon-dev libfontconfig-dev libfreetype-dev
```

`libgtk-4-dev` pulls in GLib, Cairo, Pango and the other GTK4 headers. The
workspace requires GTK 4.12 or newer (`gtk4` crate feature `v4_12`); Pop!_OS 24.04
ships 4.14.

## Per tool

| Tool (crate) | GTK4 dev files | Other system libraries | Notes |
|--------------|:--------------:|------------------------|-------|
| Application Organizer (`cosmic-app-organizer`) | yes | none | Optional `layer-shell` feature needs `libgtk4-layer-shell-dev`. |
| Tablet Mode daemon (`cosmic-tabletd`) | no | none | Pure Rust (`zbus`). |
| Tablet Mode settings (`cosmic-tablet-settings`) | yes | none | Depends on `cosmic-tabletd` as a library. |
| Update Center (`cosmic-update-center`) | yes | none | |
| Maintenance (`cosmic-maintenance`) | yes | none | |
| Desktop Widgets (`cosmic-widgets`) | no | `libwayland-dev`, `libxkbcommon-dev`, `libfontconfig-dev`, `libfreetype-dev` | Wayland client plus software rendering. |
| Widgets settings (`cosmic-widgets-settings`) | yes | none | |
| On-screen Keyboard (`pop-osk`) | no | `libwayland-dev`, `libxkbcommon-dev`, `libfontconfig-dev`, `libfreetype-dev` | Depends on `cosmic-tabletd` as a library. |
| Resource Optimizer (`cosmic-resources`) | yes | none | |
| Pop Manager (`cosmic-pop-manager`, `-gui`) | GUI only | none | `--no-default-features` builds the command line without GTK. |

If you only build GTK-free tools (`cosmic-tabletd`, `cosmic-widgets`,
`pop-osk`), `libgtk-4-dev` is not needed.

## Optional: layer-shell for the organizer

In applet mode the organizer can become an overlay surface (out of the taskbar)
when built with the `layer-shell` feature:

```bash
# not in Ubuntu 24.04 apt: build gtk4-layer-shell from source, or skip the feature
cargo build --release -p cosmic-app-organizer --features layer-shell
```

The default build does not need this library.

## Build commands

```bash
cargo build --release                       # whole workspace
cargo build --release -p cosmic-maintenance # one crate
cargo build --release --locked -p cosmic-pop-manager --no-default-features
```

Binaries land in `target/release/`. Release profile: `opt-level = "z"`, LTO,
stripped, `panic = "abort"`; `tiny-skia` is built at `opt-level = 3`.

## Runtime programs (not needed to build)

| Program | Package | Used by |
|---------|---------|---------|
| `cosmic-randr` | COSMIC session | Tablet Mode |
| `iio-sensor-proxy` | `iio-sensor-proxy` | Tablet Mode |
| `pkexec` | `pkexec` | Organizer, Update Center, Maintenance |
| `gdbus` | `libglib2.0-bin` | Organizer (quick toggle) |
| `flatpak` | `flatpak` | Organizer, Update Center, Maintenance |
| `parec`, `pactl` | `pulseaudio-utils` or `pipewire-pulse` | Widgets (spectrum) |
| Fira Sans font | not in Ubuntu 24.04 apt; install it manually, or set `font_text` / `font_display` in the widgets config | Widgets (default font) |
| `gh` | `gh` | Pop Manager (release download), optional |
