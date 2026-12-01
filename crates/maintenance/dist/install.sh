#!/usr/bin/env bash
# Installs Maintenance (Rust version) for the current user, without sudo,
# nothing outside $HOME.
#
#   ./install.sh              binary + .desktop launcher
#   ./install.sh uninstall    removes the binary
#   ./install.sh --help
#
# Installed files:
#   ~/pop-tools/apps/maintenance/cosmic-maintenance   binary
#   ~/pop-tools/apps/maintenance/VERSION              version from Cargo.toml
#   ~/.local/share/applications/com.github.cosmicmaintenance.rs.desktop
#
# No service and no config: the tool is launched on demand and persists
# nothing.
#
# Priority for finding the binary:
#   1. $MAINTENANCE_BIN
#   2. crates/maintenance/dist/bin/<arch>/cosmic-maintenance
#   3. target/release/cosmic-maintenance
#   4. cargo build --release
set -euo pipefail

DIST_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=../../../scripts/lib/install-common.sh
source "$DIST_DIR/../../../scripts/lib/install-common.sh"

BIN="cosmic-maintenance"
APP_ID="com.github.cosmicmaintenance.rs"
INSTALL_DIR_NAME="cosmic-maintenance-rs"

TOOL_KEY="maintenance"
APP_DIR="$POP_TOOLS_HOME/apps/$TOOL_KEY"
# Old location (before ~/pop-tools): reported at install, cleaned at uninstall.
LEGACY_DIR="$HOME/.local/share/$INSTALL_DIR_NAME"
DESKTOP_DIR="$HOME/.local/share/applications"

locate_binary() {
  if [[ -n "${MAINTENANCE_BIN:-}" ]]; then
    [[ -x "$MAINTENANCE_BIN" ]] || die "MAINTENANCE_BIN=$MAINTENANCE_BIN not found or not executable"
    printf '%s\n' "$MAINTENANCE_BIN"; return
  fi
  local prebuilt="$DIST_DIR/bin/$arch/$BIN"
  [[ -x "$prebuilt" ]] && { printf '%s\n' "$prebuilt"; return; }
  local built="$REPO_DIR/target/release/$BIN"
  [[ -x "$built" ]] && { printf '%s\n' "$built"; return; }
  if command -v cargo >/dev/null 2>&1; then
    say "No release binary: building (cargo build --release)..." >&2
    ( cd "$REPO_DIR" && cargo build --release -p "$BIN" ) >&2
    [[ -x "$built" ]] || die "the build did not produce $built"
    printf '%s\n' "$built"; return
  fi
  die "no binary found and 'cargo' missing: install rustup or provide \$MAINTENANCE_BIN"
}

# Leftover of an install from before ~/pop-tools: not moved here.
legacy_notice() {
  if [[ -d "$LEGACY_DIR" && ! -L "$LEGACY_DIR" ]]; then
    warn "old installation in $LEGACY_DIR: "cosmic-pop-manager relocate" tidies it into $POP_TOOLS_HOME"
  fi
}

install_all() {
  local src; src="$(locate_binary)"
  say "Binaire : $src"

  mkdir -p "$APP_DIR" "$DESKTOP_DIR"
  legacy_notice
  install -m 0755 "$src" "$APP_DIR/$BIN"
  say "Installed: $APP_DIR/$BIN"

  local ver; ver="$(tool_version "$APP_DIR/$BIN")"
  if [[ -n "$ver" ]]; then
    printf '%s\n' "$ver" > "$APP_DIR/VERSION"
    say "Version : $ver"
  else
    warn "version not found (VERSION marker not written)"
  fi

  sed "s|__EXEC__|$(q "$APP_DIR/$BIN")|" \
      "$DIST_DIR/$APP_ID.desktop" > "$DESKTOP_DIR/$APP_ID.desktop"
  update-desktop-database "$DESKTOP_DIR" 2>/dev/null || true
  say "Launcher: $DESKTOP_DIR/$APP_ID.desktop"

  say "Done. Launch \"Maintenance\" from your application library."
}

uninstall_all() {
  # New folder, then old location (compatibility link or leftover).
  for d in "$APP_DIR" "$LEGACY_DIR"; do
    if [[ "$d" == "$LEGACY_DIR" && -L "$d" ]]; then rm -f "$d"; continue; fi
    rm -f "$d/$BIN" "$d/VERSION"
    rmdir "$d" 2>/dev/null || true
  done
  rm -f "$DESKTOP_DIR/$APP_ID.desktop"
  update-desktop-database "$DESKTOP_DIR" 2>/dev/null || true
  say "Uninstalled."
}

case "${1:-}" in
  ""|--install)          install_all ;;
  uninstall|--uninstall) uninstall_all ;;
  --help|-h)             sed -n '2,13p' "$0" | sed 's/^# \{0,1\}//' ;;
  *)                     die "unknown argument: $1 (see --help)" ;;
esac
