# cosmic-pop-manager

`pop-manager` installs, updates, removes and lists the tools of the
collection. Three parts:

- the `pop_manager` library (all the work, no GTK);
- `cosmic-pop-manager`, the command line (no GTK, neither linked nor compiled with it);
- `cosmic-pop-manager-gui`, the GTK4 interface, a separate binary behind the
  `gui` feature (on by default; `--no-default-features` compiles no graphical
  crate).

```text
cosmic-pop-manager list                    all tools and their state
cosmic-pop-manager status [tool]           details (units, versions, feasibility)
cosmic-pop-manager install <tool>          install (or reinstall)
cosmic-pop-manager update [tool]           reinstall what is installed and outdated
cosmic-pop-manager remove <tool>           remove (~/.config settings kept)
```

Options: `--force` (update: even if up to date), `-n` / `--dry-run` (describe without
running anything), `--json` (output for scripts and UI), `--repo <folder>`.
Exit codes: 0 success, 1 failure, 2 usage.

`<tool>` is a manifest key (`tablet-mode`) or a port key (`tablet-mode-rs`). Any other text is refused: the typed name only selects a
manifest entry, it is never interpolated.

## Graphical interface

`cosmic-pop-manager-gui` (id `com.github.popmanager.rs`) uses the common
`pop-tools-ui` front-end (rounded cards, non-modal dialogs). It has **no logic
of its own**: a list action is a command-line command
(`actions::RowAction::command`), run in the same process by `cli::run` on a
worker thread, with live output (`job::run_with`); state comes from `job::scan`
(`Probe`). The interface never blocks, polls nothing and leaves no timer.

- One card per manifest category; one row per tool: badges (installed, update),
  installed -> available versions, main button (install, update) and a "..."
  menu (install / reinstall / remove).
- Confirmation before removing; install and update ask for none. Each action opens a non-modal progress window; system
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

- **Manifest** `manifest.json` (schema 2): the `rust` block of each tool
  gives port key, crate, binary, the installer's `*_BIN` variable, `...-rs`
  folder, `.desktop` prefix `....rs`, units. A test
  cross-checks every field against `crates/*/dist/install.sh`, `Cargo.toml` and
  `dist/`. Without a repository, the copy embedded in the binary serves the
  catalog and removal; installation requires the sources.
- **Repository**: `--repo`, `POP_MANAGER_REPO`, the binary's tree, then
  `~/.local/share/pop-manager/repo`.
- **Installed version**: `VERSION` file of the install folder, compared with
  the crate's `Cargo.toml` `version`.

## Installing means running `dist/install.sh`

The crates' installers remain the single source of truth for what is installed
(launchers, units, panel button...). The manager runs them as argv
(`bash <script> [uninstall]`, never through a shell) and passes a ready binary
through the `*_BIN` variable if one exists (`dist/bin/<arch>/` or
`target/release/`); otherwise the installer builds with `cargo build --release`.
No binary and no cargo: refusal with the steps to follow.

## GitHub releases

Without a local binary, the tool is installed from the repository's **latest
release** (private: through authenticated `gh`). Every file is verified against
its SHA-256 sum (`SHA256SUMS`) before being installed (`src/release.rs`).
`scripts/make-release.sh` builds the release. `--offline` cuts GitHub access,
`--check` adds it to `list`/`status`.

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
