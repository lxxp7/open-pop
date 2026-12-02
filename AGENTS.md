# AGENTS.md

Entry point for AI agents and new contributors. Every statement below was
checked against the code. It complements [docs/AGENT-MANUAL.md](docs/AGENT-MANUAL.md),
which owns the "add a new tool" procedure (crate, `dist/install.sh`,
`manifest.json`, root `install.sh`, docs); that procedure is not repeated here.
Build prerequisites: [docs/BUILD-DEPENDENCIES.md](docs/BUILD-DEPENDENCIES.md).

## 1. Repository map

Cargo workspace (`members = ["crates/*"]`, resolver 2). Rust edition 2021, MIT.
Release profile is size-optimized (`opt-level = "z"`, LTO, `panic = "abort"`),
except `tiny-skia`/`tiny-skia-path` at `opt-level = 3`.

Root files: `manifest.json` (tool catalog, `schema_version` 2), `install.sh`
(`TOOLS` array), `VERSION` (release version, tag `v<VERSION>`),
`scripts/make-release.sh`, `.github/workflows/{ci,release}.yml`.

Dependency alias used everywhere: `common = { package = "pop-tools-common", ... }`.
GTK is imported as `gtk = { package = "gtk4", version = "0.11", features = ["v4_12"] }`.

| Directory | Package (lib name) | Binaries | Internal deps | Role |
|-----------|--------------------|----------|---------------|------|
| `crates/common` | `pop-tools-common` (`common`) | none | none | Atomic JSON config, XDG paths, `~/pop-tools` layout, subprocess, systemd, COSMIC panel/RON helpers, repo slug. No GTK. |
| `crates/ui-common` | `pop-tools-ui` (`pop_tools_ui`) | none | common | Shared GTK4 front-end: palettes, CSS, `Appearance`, dialogs, widgets. Feature `testkit`. |
| `crates/organizer` | `cosmic-app-organizer` | `cosmic-app-organizer` | common, ui-common | App grid, folders, pages; subcommands `--menu`, `panel`, `shortcut`, `update`. Owns the shared `config.json` that holds the theme. Feature `layer-shell`. |
| `crates/tabletd` | `cosmic-tabletd` (`tabletd`) | `cosmic-tabletd` | common | Rotation daemon (sensor via D-Bus, `cosmic-randr`); its library holds the config used by the settings UI and the keyboard. |
| `crates/tablet-settings` | `cosmic-tablet-settings` | `cosmic-tablet-settings` | common, tabletd, ui-common | GTK4 settings for tablet mode. |
| `crates/osk` | `pop-osk` | `pop-osk` | common, tabletd | Wayland input-method on-screen keyboard (tiny-skia, cosmic-text, zbus), no GTK. Subcommands: `daemon`, `show`/`hide`/`toggle`/`status`, `quit`, `panel`, `doctor`, `dump`. |
| `crates/update-center` | `cosmic-update-center` | `cosmic-update-center` | common, ui-common | APT + Flatpak window; `check` subcommand (run by a timer); `panel`. |
| `crates/maintenance` | `cosmic-maintenance` | `cosmic-maintenance` | common, ui-common | Disk cleanup (`tasks.rs`, `clean.rs`, `measure.rs`, `ui.rs`). |
| `crates/widgets` | `cosmic-widgets` (`widgets_core`) | `cosmic-widgets` | common | Layer-shell desktop widgets daemon (tiny-skia, no GTK). Library exports only `config` and `theme` so the settings UI can share the schema. |
| `crates/widgets-settings` | `cosmic-widgets-settings` | `cosmic-widgets-settings` | common, ui-common, widgets | GTK4 settings for the widgets. |
| `crates/session-trim` | `cosmic-resources` | `cosmic-resources` | common, ui-common | Memory measurement, component neutralizing (CLI + GTK UI). |
| `crates/pop-manager` | `cosmic-pop-manager` (`pop_manager`) | `cosmic-pop-manager` (CLI), `cosmic-pop-manager-gui` (feature `gui`, default) | common; ui-common only with `gui` | Catalog/install/update/remove/switch of the other tools, driven by `manifest.json`. |

Pairs shipped as one manifest entry via `extra_bins`: tablet mode
(`tabletd` + `tablet-settings`), widgets (`widgets` + `widgets-settings`),
pop-manager (GUI + CLI).

Each tool crate (except the libraries) has `dist/` with `install.sh`, `.desktop`
files and, for daemons, a systemd unit.

`common` modules: `config` (JSON load/save), `fs` (`write_atomic`), `layout`
(`POP_TOOLS_HOME`, default `~/pop-tools`), `panel` and `ron_bindings` (COSMIC
panel and shortcut files), `process` (`run`, `spawn_detached`), `repo`
(`REPO_SLUG`), `systemd` (`user`), `xdg`.

`ui-common` modules: `palette` (`Palette`, `Look`, `TextSize`, `THEME_KEYS`),
`css` (templates `SURFACES`, `EXTRAS`, `build_css`, `AppLayer`), `appearance`
(`Appearance`), `dialogs`, `widgets`, `bootstrap`, `renderer`, `i18n`, `testkit`.

## 2. Build, test, run

### The gate

Run all three before declaring a change done; all must pass:

```bash
cargo fmt --all
cargo clippy --workspace --all-targets --offline -- -D warnings
cargo test --workspace --offline --no-fail-fast
```

`--offline` requires the crates in `~/.cargo/registry`; drop it otherwise. CI
(`.github/workflows/ci.yml`) runs `cargo fmt --check`, clippy with
`-D warnings`, `cargo build --release`, `cargo test --workspace`.

### Build one tool

```bash
cargo build --release -p <package>                       # package column above
cargo build --release -p cosmic-app-organizer --features layer-shell
cargo build -p cosmic-pop-manager --no-default-features  # CLI only, no GTK
cargo test -p <package> [test_name]
```

Packages that need system libraries: every GTK crate (`gtk4` dev headers) and
the Wayland ones (`libwayland`, `libxkbcommon`, `fontconfig`, `freetype`); see
BUILD-DEPENDENCIES.md. The `layer-shell` feature of the organizer additionally
needs `libgtk4-layer-shell-dev`.

### Run

Binaries land in `target/debug/` or `target/release/`.

| Tool | Command | Notes |
|------|---------|-------|
| organizer | `cosmic-app-organizer` | `--menu` (system menu), `panel ...`, `shortcut ...`, `update ...`, `--help`. Resident process. |
| tabletd | `cosmic-tabletd` | Daemon; creates its config if missing; needs the accelerometer and `cosmic-randr`. |
| tablet-settings | `cosmic-tablet-settings` | GTK window. |
| osk | `pop-osk daemon` | `pop-osk doctor` checks Wayland protocols and the daemon; `pop-osk dump out.png [page] [theme] [WxH] [shift]` renders to PNG without Wayland (useful to check a theme). |
| update-center | `cosmic-update-center` | `check` runs the headless check. |
| maintenance | `cosmic-maintenance` | GTK window; unknown arguments exit with 2. |
| widgets | `cosmic-widgets` | Needs a Wayland session with `zwlr_layer_shell_v1`; single instance via `flock` on `$XDG_RUNTIME_DIR/cosmic-widgets.lock`. |
| widgets-settings | `cosmic-widgets-settings` | GTK window; edits the same file as the daemon. |
| session-trim | `cosmic-resources` | CLI subcommands in `cli.rs`, otherwise GTK UI. |
| pop-manager | `cosmic-pop-manager <list\|status\|install\|update\|remove\|switch\|relocate>` | `--dry-run`, `--json`, `--repo`. GUI: `cosmic-pop-manager-gui`. |

Install flow for a tool: `./install.sh --dry-run <key>`.

## 3. Add a feature end to end

Ownership rule: the daemon or logic crate owns the config schema and defaults;
the `*-settings` crate only edits that schema; shared look and feel lives in
`ui-common`; anything reused by two crates moves to `common`.

1. **Schema first, in the owning crate.** Where config lives:
   - tablet mode: `crates/tabletd/src/config.rs` (`Config`, file
     `~/.config/cosmic-tablet-mode/config.json`). Reading is tolerant per
     field (`from_value`): a missing or wrongly typed key falls back to its
     default. Add the field, its default and its range constant there.
     `save_to` merges into the existing JSON so unknown keys survive.
   - widgets: `crates/widgets/src/config.rs` (`defaults()`, `SCHEMA_VERSION`,
     `migrate`, `load`, `save`; file `~/.config/cosmic-widgets/config.json`).
     `load` merges the file over `defaults()`, so a new key needs only an
     entry in `defaults()`. Bump `SCHEMA_VERSION` and add a `migrate` step
     only when an existing value must change.
   - organizer: `crates/organizer/src/config.rs` (`Config::load`/`save`,
     `~/.config/cosmic-app-organizer/config.json`). Its `theme`, `text_size`
     and `glass_opacity` keys are read by the other GTK tools through
     `pop_tools_ui::Appearance::shared()`.
   - resources: `crates/session-trim/src/config.rs`.
2. **UI to daemon.** There is no IPC for configuration: the settings UI writes
   the JSON file atomically and the daemon rereads it.
   - tablet-settings builds a `tabletd::config::Config`, calls `cfg.save()`;
     `tabletd` calls `Config::load()` on each orientation event (no restart
     needed).
   - widgets-settings keeps only the keys it changed (`store.rs`, `Store::flush`
     rereads the file, applies those keys, writes with
     `common::config::save_atomic`), so the daemon's own writes (sticky-note
     text) are not clobbered. The daemon watches the file with `notify` and
     `rebuild()` recreates only widgets whose `daemon::signature` changed.
3. **UI control.** Add the control in the settings crate (tablet-settings
   `ui.rs`, widgets-settings via `spec.rs`, organizer `ui/settings.rs`). Keep
   pure decisions (clamping, mapping, text) in a non-GTK function such as
   `tablet-settings/src/logic.rs`, so they are unit-testable.
4. **Consume the value** in the daemon (`tabletd/src/daemon.rs`,
   `widgets/src/widgets/<kind>.rs`, ...).
5. **Tests**, next to the code (`#[cfg(test)] mod tests` in the same file) in
   the crate that owns the logic:
   - config tolerance and defaults: `tabletd/src/config.rs`,
     `widgets/src/config.rs` tests.
   - UI choices vs schema: `tablet-settings/src/logic.rs` tests,
     `widgets-settings/src/spec.rs` tests (see section 5).
   - tool catalog consistency: `crates/pop-manager/tests/` (`manifest.rs`
     cross-checks `manifest.json` against each crate's `Cargo.toml`,
     `dist/install.sh` and the root `install.sh`).
6. **Docs**: crate `README.md` and [docs/USER-MANUAL.md](docs/USER-MANUAL.md)
   when behavior changes (required by AGENT-MANUAL.md).
7. Run the gate, then one commit per logical change.

## 4. Add a theme

Theme keys are strings stored in the organizer's `config.json` (`theme`). The
current set is `THEME_KEYS` in `crates/ui-common/src/palette.rs`:
`system`, `dark`, `light`, `oled`, `oled-nebula`, `transparent`. Unknown keys
resolve to `system` (`palette_key`).

How rendering works: CSS templates contain tokens (`%s1%`, `%ink%`, `%ac%`,
...). `palette::render` replaces them with the fields of a `Palette`. GTK 4.14
has no `var()`, hence the token mechanism. `Look` carries `TextSize`, glass
opacity (`GLASS_OPACITY_MIN`..`MAX`, 35..97) and `system_dark`. `Appearance`
(`appearance.rs`) reads `theme`, `text_size`, `glass_opacity` from the shared
organizer config and builds the stylesheet (`stylesheet`, `apply`).

Files to touch for a new theme `foo`:

1. `crates/ui-common/src/palette.rs`
   - Add `const FOO: Palette = Palette { ... }`. **Every field is mandatory**
     (no defaults except via struct update like `SYSTEM_DARK` does with
     `..SYSTEM`): `rail s1 s2 s3 ink ink2 dim faint deco line line2 ac acw acs
     acb bg dlg pop dang dangw dangb onac grad scrim pad`.
     Constraints stated in the field docs: `faint` must reach 4.5:1 on the
     rail and background; `deco` is decoration only (no text); `bg` empty
     means "keep the GTK theme background".
   - Append `"foo"` to `THEME_KEYS` and add an arm to `palette()`.
   - If you add a template token, add it to the `tokens` table in `render`
     (a forgotten token ends up as invalid CSS; the test
     `no_placeholder_survives_rendering` catches it). Longer tokens must come
     before their prefixes (`%ink2%` before `%ink%`).
2. `crates/ui-common/src/testkit.rs`: add an arm to `scenes(key)` giving the
   backgrounds the theme is evaluated on (the `_` arm covers the system
   theme). `tests.rs` iterates `THEME_KEYS` and checks WCAG AA contrast of
   secondary surfaces, focus ring (3:1), chips and selected text.
3. `crates/organizer/src/theme.rs`: add the grid CSS constant and an arm in
   `css(name)`. Its tests iterate `THEME_KEYS` and check contrast per scene.
4. `crates/organizer/src/ui/settings.rs`: add the label to the
   `gtk::DropDown::from_strings` list, **in the same order as `THEME_KEYS`**
   (selection is by index into `THEME_KEYS`).
5. `crates/osk/src/theme.rs`: add an arm in `Theme::from_key` and the key to
   the list in `every_theme_has_readable_text_on_keys`. The keyboard does not
   use CSS.
6. `crates/organizer/src/menu/style.rs` needs no edit (its test iterates
   `THEME_KEYS`); `crates/widgets` has its own appearance schema
   (`widgets/src/theme.rs`, keys such as `ink1`, `accent1`) and does not use
   these palettes.

Verify:

```bash
cargo test -p pop-tools-ui --features testkit
cargo test -p cosmic-app-organizer
cargo test -p pop-osk
pop-osk dump /tmp/foo.png letters foo   # keyboard render without Wayland
```

Then the full gate. Visual check: set `"theme": "foo"` in the organizer
`config.json` and open any GTK tool.

## 5. Add a widget (crates/widgets + widgets-settings)

Existing kinds in `crates/widgets/src/config.rs`: `spectrum`, `clock`,
`gauges`, `nowplaying`, `weather`, `notes`; `ORDER` fixes their order.
Implementations live in `crates/widgets/src/widgets/<kind>.rs`.

Step by step for kind `foo`:

1. **Config** (`crates/widgets/src/config.rs`)
   - Add `pub const FOO: &str = "foo";`.
   - Extend `ORDER` (its length is part of the type: `[&str; 6]` becomes 7).
   - Add a `"foo": { ... }` block to `defaults()`. Keep the shared keys the
     others have: `enabled`, `position`, `width`, `height`, `margin_x`,
     `margin_y`, `opacity`, `color1`, `color2`. `defaults()` is one big
     `json!` expression; `lib.rs`/`main.rs` set `#![recursion_limit = "512"]`
     for it.
   - `load()` drops widgets whose name is not in `ORDER`, so skipping this step
     makes the widget vanish.
   - Schema change for existing values only: bump `SCHEMA_VERSION`, add a
     `migrate` branch and a test (see `v1_migrates_opacity_and_font`).
2. **Widget** (`crates/widgets/src/widgets/foo.rs`)
   - Declare `mod foo;` in `widgets/mod.rs`.
   - Implement the `Widget` trait: required `refresh_hz` and `draw`; optional
     `interactive`, `incremental`, `dirty`, `teardown`, `key`, `pointer`,
     `set_focus`. `draw` receives a `tiny_skia::Pixmap` and returns a `Damage`
     (`None` = whole surface).
   - Read options through `Base` (the widget struct holds a `base: Base`; `base.cfg` is a `WCfg` with typed
     getters `str`, `opt_str`, `f32`, `i64`, `bool`, `list`; helpers `c1()`,
     `c2()`, `ink()`, `text()`, `measure()`, `scrim()`). Do not read the JSON
     directly.
   - Register it in `build()` at the bottom of `widgets/mod.rs`
     (`crate::config::FOO => Some(Box::new(foo::Foo::new(base, ...)))`).
   - Shared sources (audio, system stats, MPRIS) arrive through `Shared`.
3. **Daemon**: nothing else. `app.rs::rebuild` iterates `ORDER`, builds the
   enabled widgets, and `daemon::geometry` turns `position`/`width`/`height`/
   margins into layer-shell anchors (nine positions, size floored at 40).
   If an option must not trigger a rebuild (as the notes `text` does),
   exclude it in `daemon::signature`.
4. **Settings page** (`crates/widgets-settings/src/spec.rs`)
   - Define `FOO_STYLE: Section` (and `FOO_ADVANCED` if needed) from
     `Field { key, label, hint, kind }`; helpers `f`, `h`, `spin`, `scale`.
     `Kind` variants: `Switch`, `Spin`, `Scale`, `Choice`, `Color`, `Font`,
     `Text`, `GaugeSet`, `NetScale`, `City`. Every `key` must exist in
     `defaults()` and every default must be inside its range or choices.
   - Extend `WIDGETS: [WidgetSpec; N]` with `{ id: "foo", label, intro, style,
     advanced }`; keep the same order as `config::ORDER`. `widget_sections` assembles each page as
     Placement, Style, Legibility, Typography and colors, then the optional
     Advanced section.
   - A new `Kind` requires a branch in `pages.rs` control building.
5. **Tests that guard the contract** (`spec.rs`):
   `every_widget_field_exists_in_the_daemon_defaults_and_is_in_range`,
   `widget_list_matches_the_daemon_order`, `no_key_is_offered_twice_on_a_page`,
   `every_widget_page_has_placement_style_and_the_shared_sections`,
   `choices_have_unique_keys`. Add a unit test for the widget's pure logic in
   `foo.rs`.
6. Update `crates/widgets/README.md`, [docs/USER-MANUAL.md](docs/USER-MANUAL.md)
   and the `description` in `manifest.json` / root `install.sh` only if the
   public blurb lists widget names.

Run: `cargo test -p cosmic-widgets -p cosmic-widgets-settings`. To see it,
start `cosmic-widgets` in a Wayland session and set `"enabled": true` for the
kind (the daemon reloads on file change).

## 6. Conventions

- Language: English for code, identifiers, UI strings, docs, commit messages.
- Comments: only the reason something is done, or a known limit. No comments
  that restate the code, no generated boilerplate commentary. Keep existing
  comments when editing a file.
- Commits: one per logical change, subject prefixed `refactor:`, `fix:`,
  `feat:` or `docs:` (history also uses `chore:` and `merge:`). Imperative,
  scope optional (`feat(osk): ...`). Add a `Co-Authored-By:` trailer only when
  the user asks for one or the environment instructs it.
- No personal data in code, docs or tests: no user names, emails, hostnames,
  absolute home paths (use `~` or `$HOME`).
- Never require `sudo`; privileged steps go through `pkexec`, on demand.
- Run external commands as argv (`Command::new(..).args(..)`), never through a
  shell assembled from user input.
- GTK stays off the main thread for slow work: worker thread, result through
  `async-channel`, applied with `glib::spawn_future_local`.
- Resident daemons must stay small; check RSS before adding a dependency.
- Do not commit `target/`, `release-*/` or secrets.
- Changing a crate's behavior means updating its README and the manuals.
- Version bumps: crates with an explicit `version` are the source of truth for
  the installer's VERSION marker; bump the pair together (tabletd +
  tablet-settings, widgets + widgets-settings). Release steps are in
  AGENT-MANUAL.md.

## 7. Known pitfalls

- **GTK4 and layer-shell.** The organizer's overlay surface needs the
  `layer-shell` cargo feature (`gtk4-layer-shell`, code in
  `organizer/src/ui/layer_shell.rs`, gated by `#[cfg(feature = "layer-shell")]`;
  `ui::HAVE_LAYER_SHELL` exposes it at runtime). Default builds omit it, so
  code that touches layer-shell types must stay behind the cfg, and CI does
  not compile it. `widgets` and `osk` do not use GTK: they talk to
  `zwlr_layer_shell_v1` directly through `smithay-client-toolkit`; do not
  redeclare `wayland-client` or `calloop` in their `Cargo.toml`, use
  `smithay_client_toolkit::reexports` to avoid a version mismatch.
- **GTK CSS has no `var()`** in the targeted GTK (4.14): use palette tokens.
  Rendering must not require GL (the organizer comments assume Cairo).
- **Tests and the environment.** `common::xdg` reads `HOME`, `XDG_*` from the
  process environment, and `std::env::set_var` races with parallel tests.
  Prefer functions taking the path as a parameter and call them with a
  `tempfile` directory (examples: `Config::save_to`/`load_from` in tabletd,
  `common::layout::resolve(home, env)`, `common::layout::apps_dir_in(base, key)`,
  `tablet_settings::logic::daemon_running(proc_root)`). If a test must set an
  environment variable, serialize it behind a mutex as
  `widgets-settings/src/store.rs` does (`ENV` lock + temp dir). Never let a
  test touch the real home, a real `systemctl` or the live session;
  `pop-manager` tests use a temporary `HOME`, a fake `systemctl` and the
  recording doubles in `pop-manager/src/testing.rs`.
- **Repository slug.** Never hardcode `owner/repo` or a placeholder; use
  `common::repo::REPO_SLUG`. A test checks it against the `repository` field
  of the root `Cargo.toml` and the `REPO_SLUG` line of
  `scripts/make-release.sh`; change all three together.
- **Config writes.** Use `common::config::save_atomic(path, &value)` for JSON
  (creates the parent directory, pretty-prints, then calls
  `common::fs::write_atomic`) and `common::fs::write_atomic(path, bytes)` for
  any other file. Do not call `std::fs::write` on a config. `write_atomic`
  writes a temp file beside the target, fsyncs, renames, follows symlinks and
  keeps the file mode. Preserve unknown keys when rewriting a file another
  program also edits (see `tabletd::config::Config::save_to`).
- **systemd.** Call `common::systemd::user(&["restart", "unit"])` for
  `systemctl --user`; it adds `--user`, a 30 s timeout and returns the error
  text as `Err(String)`. Do not build the command by hand.
- **Detached processes.** Launch long-lived children with
  `common::process::spawn_detached(&mut Command)`: stdio on `/dev/null`, own
  process group, not waited on. For short commands with a timeout use
  `common::process::run(program, args, timeout)`.
- **Manifest drift.** Adding or renaming a binary, crate or install key
  without updating `manifest.json`, `crates/<crate>/dist/install.sh` and the
  root `install.sh` `TOOLS` array fails `crates/pop-manager/tests/manifest.rs`.
- **Config tolerance.** Readers must accept a missing file, invalid JSON and
  wrongly typed keys without panicking (`common::config::load_value` returns an
  empty value on failure). Keep that behavior in new readers.
- **Single instance.** Daemons guard themselves (`flock` for widgets, D-Bus
  name for pop-osk); a second launch exits successfully rather than failing.
