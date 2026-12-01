# pop-osk (touch on-screen keyboard)

Windows-style on-screen keyboard for COSMIC (Pop!_OS 24.04), **native Wayland, no
GTK**: `smithay-client-toolkit` + `tiny-skia` + `cosmic-text`, like
`cosmic-widgets`. It opens **by itself on a text field** (tablet mode)
or **with a button** (top bar, launcher, `pop-osk toggle`).

> The binary is called `pop-osk`, not `cosmic-osk`: COSMIC already ships a
> `cosmic-osk` package (`/usr/bin/cosmic-osk`, started by `cosmic-session`) that we
> must never shadow.

## How it works

| Need | Mechanism |
|---|---|
| Appear on a text field | `zwp_input_method_v2`: `activate` / `deactivate` / `content_type` / `surrounding_text` (numeric keypad for number fields, capital at the start of a sentence); deferred hiding of 450 ms (focus jumps from one field to another) |
| Type text | `commit_string` (accents, EUR sign, emoji, dead keys and Compose resolved by `xkbcommon`) |
| Control keys, Ctrl/Alt/Super+letter, apps without text-input | `zwp_virtual_keyboard_v1` (physical keys of the **compositor's** layout) |
| Window | `zwlr_layer_shell_v1`, `overlay` layer anchored at the bottom, exclusive zone (windows resize above it), **keyboard focus never taken** (`KeyboardInteractivity::None`), output chosen by the compositor (the one of the focused app) |
| Input | `wl_touch` (multi-touch: held Shift + letter) and `wl_pointer`; key repeat (COSMIC's delay/rate) |
| Control | D-Bus `com.github.poposk` (`Show`, `Hide`, `Toggle`, `Quit`, `Visible` property), single instance |

Layouts: the "letters" page is the **physical** keyboard grid with the labels
of the active xkb keymap (AZERTY `fr` by default, with AltGr, accented letters,
EUR sign and subscript digits; QWERTY `us`, `de`, `es`... without coding anything), plus the
digits/symbols, symbols 2, numeric keypad, Fn (Esc, F1-F12, arrows,
sticky Ctrl/Alt/Super) and emoji pages. **Sticky** modifiers: one press = once,
two = locked, held (multi-touch) = for the duration of the press.

## Command line

```text
pop-osk                  daemon (same as `daemon`); `daemon --show` shows it right away
pop-osk show|hide|toggle|status|quit   (show/toggle start the daemon when needed)
pop-osk panel add|remove|status        "On-screen keyboard" button in the top bar
pop-osk doctor           compositor protocols, IM variables, layout, daemon
pop-osk dump f.png [page] [theme] [WxH] [shift]   renders the keyboard to a PNG (no Wayland)
```

## Settings (optional keys of the tablet mode shared `config.json`)

`~/.config/cosmic-tablet-mode/config.json` (schema v1 unchanged; unknown keys
kept on write) — adjustable in "Tablet mode" (`cosmic-tablet-settings`):

| Key | Values | Default |
|---|---|---|
| `osk_show` | `tablet` (only in tablet mode) · `always` · `never` | `tablet` |
| `osk_layout` | `auto` (COSMIC's) · `fr:azerty` · `us` · … | `auto` |
| `osk_height` | 25-60 (% of the screen, capped at 46 % of the width) | 38 |
| `osk_opacity` | 40-100 | 100 |

"Tablet mode" = rotated screen: `cosmic-tabletd` sets the marker
`$XDG_RUNTIME_DIR/cosmic-tablet-mode.active`, which the keyboard checks when a
field takes focus (one `stat`, no polling). With `osk_auto` and without
`osk_command`, `cosmic-tabletd` launches `pop-osk` if it is installed. The theme follows
the organizer's (`theme` of the organizer's `config.json`, read-only).

## Install

```bash
crates/osk/dist/install.sh              # binary, launcher, ~/.local/bin/pop-osk link, unit (not enabled)
crates/osk/dist/install.sh --autostart  # + service at session start (automatic appearance)
crates/osk/dist/install.sh --panel      # + button in the top bar
crates/osk/dist/install.sh uninstall
```

## Known limitations

- **GTK/Qt apps**: the session sets `GTK_IM_MODULE=ibus` / `QT_IM_MODULE=ibus`
  (`im-config`) although no `ibus-daemon` is running: these apps then do not use
  text-input-v3 and the keyboard does not open by itself for them. Fix:
  `im-config -n none` then log out and in (or `GTK_IM_MODULE=wayland`). The manual
  button and the virtual keys work everywhere. COSMIC/iced apps,
  winit, `foot`... speak text-input-v3; Chromium/Electron need
  `--enable-wayland-ime`.
- Only one input method at a time: if IBus/fcitx already holds the protocol, `pop-osk`
  reports it (`unavailable`) and stays in button + virtual keys mode.
- Characters absent from the compositor's layout (emoji...) can only be
  typed in a text-input field.
- No floating mode or drag handle (optional, not done).

## Measurements (release, 2560×1440, dev machine)

At rest (daemon alone) ~6.7 MB RSS, 0 % CPU (no timer, no polling);
keyboard shown ~21 MB (buffers + useful fonts), ~8 MB once released
(30 s after hiding); first display ~24-50 ms, redraw of one key 1-5 ms,
full redraw 8 ms.
