# cosmic-pop-manager

`pop-manager` installs, updates, removes and switches the tools of the
collection between their two generations (v1 Python, v2 Rust). Three parts:

- the `pop_manager` library (all the work, no GTK);
- `cosmic-pop-manager`, the command line (no GTK, neither linked nor compiled with it);
- `cosmic-pop-manager-gui`, the GTK4 interface, a separate binary behind the
  `gui` feature (on by default; `--no-default-features` compiles no graphical
  crate).

```text
cosmic-pop-manager list                    all tools and their state
cosmic-pop-manager status [tool]           details (units, versions, feasibility)
cosmic-pop-manager install <tool>          v2 if installable here, otherwise v1
cosmic-pop-manager update [tool]           reinstall what is installed and outdated
cosmic-pop-manager remove <tool>           remove (~/.config settings kept)
cosmic-pop-manager switch <tool> v1|v2     switch (installs the missing generation)
```

Options: `--v1` / `--v2` (target generation), `--all` (remove: both),
`--force` (update: even if up to date), `-n` / `--dry-run` (describe without
running anything), `--json` (output for scripts and UI), `--repo <folder>`.
Exit codes: 0 success, 1 failure, 2 usage.

`<tool>` is a manifest key (`tablet-mode`) or a port key (`tablet-mode-rs`,
which forces v2). Any other text is refused: the typed name only selects a
manifest entry, it is never interpolated.

## Graphical interface

`cosmic-pop-manager-gui` (id `com.github.popmanager.rs`) uses the common
`pop-tools-ui` front-end (rounded cards, non-modal dialogs). It has **no logic
of its own**: a list action is a command-line command
(`actions::RowAction::command`), run in the same process by `cli::run` on a
worker thread, with live output (`job::run_with`); state comes from `job::scan`
(`Probe`). The interface never blocks, polls nothing and leaves no timer.

- One card per manifest category; one row per tool: badges (installed, active
  generation, update), installed -> available versions of both generations,
  main button (install the recommended generation, update) and a "..." menu
  (install / reinstall / switch to v1 or v2 / remove one generation or both).
- Confirmation before removing or switching generation; install and update
  ask for none. Each action opens a non-modal progress window; system
  operations run one after another ("Waiting...").
- "Update all" only reinstalls what is outdated. Updating Pop Manager itself
  offers to restart.
- States: checking (spinner), offline repository (the local copy is shown, with
  the reason), repository not found (embedded catalog; "Clone the repository"
  button via `gh`), unreadable catalog (message and "Retry").
- The managed repository (`~/.local/share/pop-manager/repo`) is upgraded before
  installing or updating (`sync`); a development repository (`--repo`,
  `POP_MANAGER_REPO`, the binary's tree) is never fetched nor reset.
- `GSK_RENDERER=cairo` is set (first render ~50 ms, ~50 MB) unless the user set
  their own, and is not passed to the installers.

## Where the information comes from

- **Manifest** `apps/manifest.json` (schema 2): the `rust` block of each tool
  gives port key, crate, binary, the installer's `*_BIN` variable, `...-rs`
  folder, `.desktop` prefix `....rs`, units and conflicting v1 units. A test
  cross-checks every field against `crates/*/dist/install.sh`, `Cargo.toml` and
  `dist/`. Without a repository, the copy embedded in the binary serves the
  catalog and removal; installation requires the sources.
- **Repository**: `--repo`, `POP_MANAGER_REPO`, the binary's tree, then
  `~/.local/share/pop-manager/repo`.
- **Installed version**: `VERSION` file of the v2 install folder, compared with
  the crate's `Cargo.toml` `version`. v1: `*.py` files compared with the repository.

## Installing means running `dist/install.sh`

The crates' installers remain the single source of truth for what is installed
(launchers, units, panel button...). The manager runs them as argv
(`bash <script> [uninstall]`, never through a shell) and passes a ready binary
through the `*_BIN` variable if one exists (`dist/bin/<arch>/` or
`target/release/`); otherwise the installer builds with `cargo build --release`.
No binary and no cargo: refusal with the steps to follow.

## GitHub releases and migration

Without a local binary, v2 is installed from the repository's **latest
release** (private: through authenticated `gh`). Every file is verified against
its SHA-256 sum (`SHA256SUMS`) before being installed (`src/release.rs`).
`scripts/make-release.sh` builds the release. `--offline` cuts GitHub access,
`--check` adds it to `list`/`status`.

`cosmic-pop-manager migrate [--yes] [--dry-run] [--only <tool>] [--with-widgets-daemon]`
replaces v1 with v2: installs and verifies v2 (binary, launchers, units, panel
button and shortcuts re-read), then removes v1, after a backup in
`~/.local/share/pop-manager/backups/`. Replayable; v1 untouched if verification
fails. The widgets daemon of v1 stays in place unless `--with-widgets-daemon`.

## v1 / v2 coexistence

v1 is **never deleted** by an install or a switch to v2: its systemd units are
disabled and stopped, its files stay. Only one daemon at a time: installing or
enabling a generation stops the other's units if they run. `switch <tool> v1`
re-enables v1 (and installs it if missing). Tools without a service
(maintenance, sync...) keep both launchers side by side. `remove` without
qualifier refuses when both generations are installed (`--v1`, `--v2` or
`--all`).

## Security and tests

- Commands as argv without a shell; manifest paths and unit names validated at
  load (no `/`, `..`, nor leading dash); deletions limited to
  `~/.local/share` and `~/.config/systemd/user` (symlinks unlinked, not
  followed).
- `systemctl --user` sits behind the `Init` trait; tests use a fake
  (`testing::RecordingInit`) and, for the real `dist/install.sh`, a fake
  `systemctl` at the head of `PATH` with a temporary `HOME`. No test touches
  the real session.
- `cargo test -p cosmic-pop-manager`: unit tests, manifest vs real crates,
  end-to-end actions (7 ports installed then removed), root `install.sh`,
  binary in a subprocess.

## To do

- `bridge` is not declared: its crate has no `dist/install.sh`.
- Installing the interface goes through `crates/pop-manager/dist/install.sh`.
