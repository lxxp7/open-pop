# cosmic-widgets

Desktop widgets for COSMIC (Pop!_OS). Surfaces placed on the
`zwlr_layer_shell_v1` `bottom` layer (above the wallpaper, below windows) with
an **empty input region**, so clicks pass through.

- **Native Wayland, no GTK**: `smithay-client-toolkit` + `wl_shm` + `tiny-skia`
  (software rendering) + `cosmic-text` (text). FFT with `rustfft`, audio
  captured through `parec`, MPRIS through `zbus`, weather through `ureq`.
- About 5.7 MB binary, 15-22 MB RSS depending on the active widgets.

## Widgets

| Widget | Notes |
|---|---|
| **spectrum** (bars / ring / wave) | bars use incremental pixel rendering |
| **clock** | |
| **gauges** (CPU / RAM / GPU / network) | GPU via sysfs, `nvidia-smi` as fallback |
| **nowplaying** (MPRIS via `zbus`) | cover art (PNG and JPEG) |
| **weather** (Open-Meteo) | disk cache, 120 s backoff, vector icons |
| **notes** (editable sticky note) | interactive surface, line-by-line editor, debounced 2 s autosave |

Shared base: multi-output layer-shell, double-buffered `wl_shm`, empty input
region (except the sticky note), `calloop` loop, seat/keyboard/pointer,
per-widget hot reload (`notify`), single instance (`flock`), clean surface
teardown on SIGINT/SIGTERM.

Redraw is **paused when nothing changes**: spectrum on silence (after about
1.2 s), settled gauges, clock within the same second. At prolonged idle the
`dirty()` check rate drops to 4 Hz.

## Runtime dependencies

- a **Wayland** session exposing `zwlr_layer_shell_v1` (`cosmic-comp`, sway,
  wlroots...);
- **`parec`** + **`pactl`** (package `pipewire-pulse` / `pulseaudio-utils`) for
  the spectrum, otherwise the bars stay flat;
- **Fira Sans** font (or change `font_text` / `font_display` in the config);
- to build: `rustup` (stable toolchain), `libxkbcommon-dev`. GTK is **not**
  required.

## Installation (no sudo)

```bash
cd crates/widgets/dist
./install.sh              # binary + systemd --user service
./install.sh --gui        # + .desktop launcher (restarts the daemon)
./install.sh uninstall
```

`install.sh` looks for the binary in this order:

1. `$WIDGETS_BIN` (explicit path);
2. `crates/widgets/dist/bin/<arch>/cosmic-widgets` (release binary);
3. `target/release/cosmic-widgets` (existing build);
4. `cargo build --release` (fallback, needs `cargo`).

| Path | Content |
|---|---|
| `~/pop-tools/apps/widgets/cosmic-widgets` | binary |
| `~/pop-tools/apps/widgets/VERSION` | version from `crates/widgets/Cargo.toml` |
| `~/.config/systemd/user/cosmic-widgets-rs.service` | service |
| `~/.local/share/applications/com.github.cosmicwidgets.rs.desktop` | launcher (`--gui`) |
| `~/.config/cosmic-widgets/config.json` | configuration |

## Configuration

`~/.config/cosmic-widgets/config.json` (`SCHEMA_VERSION = 3`). Three levels:
widget setting > `appearance` block > default. Older schemas (`_version` 1/2)
are migrated to 3.

The daemon **watches** the folder and **hot-reloads widget by widget**:
tuning a gauge does not restart the spectrum's audio capture. The sticky note
text is excluded from the signature (it saves itself).

### Visual system

Legibility plate ("scrim", 3 fills + inner edge), inks `ink1/2/3`
(`#FFFFFF` / `#DDE1E8` / `#B9BFCA`), accents `#7ACBF5` / `#B78AF5` (never text
in accent color), 7 typographic roles (weight goes up as size goes down).

**Tabular figures (`tnum`)**: `cosmic-text` 0.12 does not expose OpenType
features. Instead of hoping the font ships `tnum`, the width is **forced**:
each ASCII digit advance is set to the widest of `0..9` and the glyph is
centered in that cell. The result is stable even on a font without `tnum`.

### Notes

- **Spectrum glow** (`glow_mode`): a translucent fringe (side wings + cap)
  painted under each bar; `soft` / `wide` / `none` are honored.
- **Spectrum amplitude gradient**: precomputed in a 256-step table instead of
  one `LinearGradient` per bar.
- **Spectrum peaks / mirror / vignette / ring / wave**: rendered in "full"
  (non-incremental) mode, at a higher cost. These options are off by default.
- **GPU**: usage from `/sys/class/drm/card*/device/gpu_busy_percent` (amdgpu /
  i915) and temperature from `/sys/class/hwmon`; **falls back to `nvidia-smi`**
  (one call every 2 s in the collector thread, outside the render loop) when
  sysfs gives nothing.
- **Sticky note**: single-font **line-by-line editor, no automatic word
  wrap**. The title is the first line, bold and larger.
- `date_format`: subset of `strftime` (`%A %B %a %d %e %m %Y %y %H %M %S %%`),
  with English day and month names.

## Usage

```bash
systemctl --user status  cosmic-widgets-rs
systemctl --user restart cosmic-widgets-rs
journalctl --user -u cosmic-widgets-rs -f
cosmic-widgets --version
```

## Uninstall

```bash
cd crates/widgets/dist && ./install.sh uninstall
# the config ~/.config/cosmic-widgets/ is kept
```
