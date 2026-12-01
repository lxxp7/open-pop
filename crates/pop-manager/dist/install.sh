#!/usr/bin/env bash
# Installs Pop Manager (Rust version) for the current user, without sudo,
# nothing outside $HOME.
#
#   ./install.sh              interface + command line + .desktop launcher
#   ./install.sh uninstall    removes what this script installed
#   ./install.sh --help
#
# Installed files:
#   ~/pop-tools/apps/pop-manager/cosmic-pop-manager-gui   GTK4 interface
#   ~/pop-tools/apps/pop-manager/cosmic-pop-manager       command line
#   ~/pop-tools/apps/pop-manager/VERSION                  version from Cargo.toml
#   ~/.local/bin/cosmic-pop-manager                        link to the command line
#   ~/.local/share/applications/com.github.popmanager.rs.desktop
#
# No service, no configuration.
#
# Lookup order for the interface binary:
#   1. $POPMANAGER_BIN
#   2. crates/pop-manager/dist/bin/<arch>/cosmic-pop-manager-gui
#   3. target/release/cosmic-pop-manager-gui
#   4. cargo build --release   (also builds the command line)
# The command line (cosmic-pop-manager) is looked up next to the interface,
# then in dist/bin/<arch>/ and target/release/; without it, only the interface
# is installed.
set -euo pipefail

DIST_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
CRATE_DIR="$(cd "$DIST_DIR/.." && pwd)"
REPO_DIR="$(cd "$CRATE_DIR/../.." && pwd)"

BIN="cosmic-pop-manager-gui"
CLI_BIN="cosmic-pop-manager"
APP_ID="com.github.popmanager.rs"
INSTALL_DIR_NAME="pop-manager-rs"

TOOL_KEY="pop-manager"
POP_TOOLS_HOME="${POP_TOOLS_HOME:-$HOME/pop-tools}"
case "$POP_TOOLS_HOME" in
  /?*) ;;
  *) echo "!! POP_TOOLS_HOME must be an absolute path : $POP_TOOLS_HOME" >&2; exit 1 ;;
esac
APP_DIR="$POP_TOOLS_HOME/apps/$TOOL_KEY"
# Legacy location (before ~/pop-tools): reported on install, cleaned on uninstall.
LEGACY_DIR="$HOME/.local/share/$INSTALL_DIR_NAME"
DESKTOP_DIR="$HOME/.local/share/applications"
LINK_DIR="$HOME/.local/bin"

arch="$(uname -m)"

say()  { printf '==> %s\n' "$*"; }
warn() { printf '!! %s\n' "$*" >&2; }
die()  { warn "$*"; exit 1; }
q()    { case "$1" in *[[:space:]]*) printf '"%s"' "$1" ;; *) printf '%s' "$1" ;; esac; }

tool_version() {
  local cargo="$CRATE_DIR/Cargo.toml" v=""
  if [[ -f "$cargo" ]]; then
    v="$(sed -n '/^\[package\]/,/^\[/{ s/^version[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p }' "$cargo" | head -n1)"
  fi
  if [[ -z "$v" && -n "${1:-}" && -x "${1:-}" ]]; then
    v="$("$1" --version 2>/dev/null | awk 'NF{print $NF; exit}')"
  fi
  printf '%s' "$v"
}

locate_binary() {
  if [[ -n "${POPMANAGER_BIN:-}" ]]; then
    [[ -x "$POPMANAGER_BIN" ]] || die "POPMANAGER_BIN=$POPMANAGER_BIN not found or not executable"
    printf '%s\n' "$POPMANAGER_BIN"; return
  fi
  local prebuilt="$DIST_DIR/bin/$arch/$BIN"
  [[ -x "$prebuilt" ]] && { printf '%s\n' "$prebuilt"; return; }
  local built="$REPO_DIR/target/release/$BIN"
  [[ -x "$built" ]] && { printf '%s\n' "$built"; return; }
  if command -v cargo >/dev/null 2>&1; then
    say "No release binary: building (cargo build --release)..." >&2
    ( cd "$REPO_DIR" && cargo build --release -p cosmic-pop-manager ) >&2
    [[ -x "$built" ]] || die "the build did not produce $built"
    printf '%s\n' "$built"; return
  fi
  die "no binary found and 'cargo' missing - install rustup or provide \$POPMANAGER_BIN"
}

locate_cli() {
  local c
  for c in "$(dirname "$1")/$CLI_BIN" "$DIST_DIR/bin/$arch/$CLI_BIN" "$REPO_DIR/target/release/$CLI_BIN"; do
    [[ -x "$c" ]] && { printf '%s\n' "$c"; return; }
  done
  return 0
}

# Leftover of a pre-~/pop-tools install: not moved here.
legacy_notice() {
  if [[ -d "$LEGACY_DIR" && ! -L "$LEGACY_DIR" ]]; then
    warn "old installation in $LEGACY_DIR: "cosmic-pop-manager relocate" moves it into $POP_TOOLS_HOME"
  fi
}

install_all() {
  local src; src="$(locate_binary)"
  say "Binary: $src"

  mkdir -p "$APP_DIR" "$DESKTOP_DIR"
  legacy_notice
  install -m 0755 "$src" "$APP_DIR/$BIN"
  say "Installed: $APP_DIR/$BIN"

  local cli; cli="$(locate_cli "$src")"
  if [[ -n "$cli" ]]; then
    install -m 0755 "$cli" "$APP_DIR/$CLI_BIN"
    mkdir -p "$LINK_DIR"
    ln -sfn "$APP_DIR/$CLI_BIN" "$LINK_DIR/$CLI_BIN"
    say "Command line: $LINK_DIR/$CLI_BIN"
  else
    warn "command line ($CLI_BIN) not found: only the interface is installed"
  fi

  local ver; ver="$(tool_version "$APP_DIR/$BIN")"
  if [[ -n "$ver" ]]; then
    printf '%s\n' "$ver" > "$APP_DIR/VERSION"
    say "Version: $ver"
  else
    warn "version not found (VERSION marker not written)"
  fi

  sed "s|__EXEC__|$(q "$APP_DIR/$BIN")|" \
      "$DIST_DIR/$APP_ID.desktop" > "$DESKTOP_DIR/$APP_ID.desktop"
  update-desktop-database "$DESKTOP_DIR" 2>/dev/null || true
  say "Launcher: $DESKTOP_DIR/$APP_ID.desktop"

  say "Done. Launch \"Pop Manager (Rust)\" from your application library."
}

uninstall_all() {
  if [[ -L "$LINK_DIR/$CLI_BIN" ]]; then
    case "$(readlink "$LINK_DIR/$CLI_BIN")" in
      "$APP_DIR/$CLI_BIN"|"$LEGACY_DIR/$CLI_BIN") rm -f "$LINK_DIR/$CLI_BIN" ;;
    esac
  fi
  for d in "$APP_DIR" "$LEGACY_DIR"; do
    if [[ "$d" == "$LEGACY_DIR" && -L "$d" ]]; then rm -f "$d"; continue; fi
    rm -f "$d/$BIN" "$d/$CLI_BIN" "$d/VERSION"
    rmdir "$d" 2>/dev/null || true
  done
  rm -f "$DESKTOP_DIR/$APP_ID.desktop"
  update-desktop-database "$DESKTOP_DIR" 2>/dev/null || true
  say "Rust version uninstalled."
  echo "   The Python manager (apps/pop-manager/) and the cloned repository are untouched."
}

case "${1:-}" in
  ""|--install)          install_all ;;
  uninstall|--uninstall) uninstall_all ;;
  --help|-h)             sed -n '2,25p' "$0" | sed 's/^# \{0,1\}//' ;;
  *)                     die "unknown argument: $1 (see --help)" ;;
esac
