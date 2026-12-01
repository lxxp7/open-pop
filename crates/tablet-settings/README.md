# cosmic-tablet-settings

Tablet mode settings: a settings window and a top bar button. Suite style
(`pop-tools-ui`: hybrid theme, rounded cards, non-modal dialogs).

```text
cosmic-tablet-settings                         opens the window
cosmic-tablet-settings panel add|remove|status "Tablet mode" button in the top bar
```

It reads and writes **the same file as the `cosmic-tabletd` daemon**
(`~/.config/cosmic-tablet-mode/config.json`, atomic write): automatic rotation
(`auto_rotate`), manual rotation (`cosmic-randr`), left/right swap of the
`mapping`, virtual keyboard command (`osk_command`) and its automatic launch by
the daemon (`osk_auto`), then the settings of the `pop-osk` virtual keyboard
(`crates/osk`): appearance on a text field (`osk_show`: tablet mode / always /
never), layout (`osk_layout`), height (`osk_height`) and opacity
(`osk_opacity`). With no command typed, `pop-osk` (if installed) is launched.
Keys outside the schema are **kept** on write (the file is merged, not rewritten).

Nothing stays resident: no timer. The state is reread on open, after each
action, when returning to the window and with "Refresh"; the sensor orientation
follows the D-Bus signal of `iio-sensor-proxy`. `cosmic-randr` runs off the UI
thread; the daemon is recognized through `/proc`.

Installation: `crates/tabletd/dist/install.sh` (same installer as the daemon,
`--panel` for the button). The bar button uses its own identifier
(`com.github.cosmictabletmode.rs.PanelButton`); the RON editing is
`common::panel` (`.bak` backup on first add, reversible).
