# Agent manual

Guide for an AI coding agent (or a new contributor) working on this repository.

## Layout

```text
Cargo.toml            workspace, members = ["crates/*"], release profile
manifest.json         catalog of the tools (schema_version 2)
install.sh            root installer: TOOLS table + menu
VERSION               release version X.Y.Z (tag = v<VERSION>)
scripts/make-release.sh   builds the release folder, optional gh publish
.github/workflows/    ci.yml (fmt, clippy, build, test), release.yml (on v* tags)
docs/                 manuals
assets/               SVG images used by the README
crates/<crate>/       one crate per binary group; dist/ holds installers
```

## Which crate owns what

| Crate (package) | Directory | Owns |
|-----------------|-----------|------|
| `pop-tools-common` (lib `common`) | `crates/common` | Atomic JSON config, XDG paths, layout (`~/pop-tools`), subprocess helpers, panel and RON editing. |
| `pop-tools-ui` | `crates/ui-common` | Shared GTK4 front-end: themes, CSS, dialogs, widgets. Feature `testkit`. |
| `cosmic-app-organizer` | `crates/organizer` | Grid, folders, pages, uninstall/install, system menu (`--menu`), panel and shortcut commands. |
| `cosmic-tabletd` | `crates/tabletd` | Rotation daemon and the library reused by the settings and the keyboard (config, `cosmic-randr`). |
| `cosmic-tablet-settings` | `crates/tablet-settings` | GTK4 settings for Tablet Mode, bar button. |
| `cosmic-update-center` | `crates/update-center` | APT and Flatpak window, `check` subcommand, timer. |
| `cosmic-maintenance` | `crates/maintenance` | Disk cleanup tasks (`tasks.rs`, `clean.rs`, `measure.rs`, `ui.rs`). |
| `cosmic-widgets` | `crates/widgets` | Wayland layer-shell daemon, no GTK. |
| `cosmic-widgets-settings` | `crates/widgets-settings` | GTK4 settings for the widgets. |
| `pop-osk` | `crates/osk` | Wayland input-method keyboard, no GTK. |
| `cosmic-resources` | `crates/session-trim` | Memory measurement and component neutralizing. |
| `cosmic-pop-manager` | `crates/pop-manager` | Library, CLI, and `gui` feature binary; reads `manifest.json`. |

Pairs: Tablet Mode = `tabletd` + `tablet-settings`; Widgets = `widgets` +
`widgets-settings`. Each pair is a single manifest entry (`extra_bins`).

## Build and test

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --offline
cargo build --release -p <package>
```

CI runs `cargo fmt --check`, the same clippy command, `cargo build --release`
and `cargo test --workspace`. All must pass before a change is done. System
packages: [BUILD-DEPENDENCIES.md](BUILD-DEPENDENCIES.md). `--offline` needs the
crates already in `~/.cargo/registry`; drop it if they are not.

The Pop Manager tests (`crates/pop-manager/tests/manifest.rs`) cross-check
`manifest.json` against each crate's `Cargo.toml`, `dist/install.sh` and the
root `install.sh`. A mismatch fails the test. Tests use a temporary `HOME` and a
fake `systemctl`; never make a test touch the real session.

## Add a tool

1. Create `crates/<name>/` with `Cargo.toml` (explicit `version = "x.y.z"`, a
   `[[bin]]`, `edition.workspace = true`, `license.workspace = true`). The
   workspace picks it up through `members = ["crates/*"]`; no edit to the root
   `Cargo.toml` is needed unless the glob changes.
2. Add `crates/<name>/dist/install.sh` modelled on an existing one: binary lookup
   order (`<TOOL>_BIN`, `dist/bin/<arch>/`, `target/release/`, `cargo build`),
   install into `$POP_TOOLS_HOME/apps/<key>` (default `~/pop-tools`), write a
   `VERSION` marker, `uninstall` and `--help`, no `sudo`.
3. Add `.desktop` files in `crates/<name>/dist/` (app id `com.github.<id>.rs`,
   `__EXEC__` placeholder replaced by the installer).
4. Add a block to `manifest.json`: `key`, `category`, `name`, `description`,
   and `rust` with `key`, `crate`, `bin`, `extra_bins`, `bin_env`,
   `install_dir`, `desktop_prefix`, `services`, `conflicts`.
5. Add a line to the `TOOLS` array in the root `install.sh`:
   `key|name|description|crate dir|binary|BIN variable`. It must agree with
   `manifest.json`.
6. Add `crates/<name>/README.md`, a row in the README "Tools" table and a
   section in [USER-MANUAL.md](USER-MANUAL.md); update the tables in
   [INSTALL.md](INSTALL.md) and [BUILD-DEPENDENCIES.md](BUILD-DEPENDENCIES.md).
7. Run fmt, clippy and the tests above, then `./install.sh --dry-run <key>`.

Release: bump the crate version and `VERSION`, run
`scripts/make-release.sh` (builds only binaries from `manifest.json`).

## Conventions

- English only: code, identifiers, UI strings, docs, commit messages.
- No comments that restate the code. Comment only the reason something is done,
  or a known limit.
- No personal data: no user names, emails, hostnames or absolute home paths in
  code, docs or tests. Use `~` or `$HOME`. The repository slug is `OWNER/open-pop`.
- Never require `sudo` to install. Privileged actions go through `pkexec`, run
  on demand, and are grouped into one prompt.
- Commands run as argv, never through a shell built from user input.
- Config writes are atomic (`common::config::save_atomic`); keep unknown keys
  of a file on rewrite.
- GTK work stays off the main thread: spawn a worker, send results through
  `async-channel`, apply with `glib::spawn_future_local`.
- Resident tools must stay small; check RSS before adding a dependency.
- Do not edit a crate's behavior without updating its README and the manuals.
- Do not commit `target/`, `release-*/` or secrets.
- Ask the owner before commit, push or publish unless told otherwise.
