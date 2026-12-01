#!/usr/bin/env bash
# Installs the Resource Optimizer (Rust version) for the current user,
# without sudo, nothing outside $HOME.
#
#   ./install.sh              binary + .desktop launcher
#   ./install.sh uninstall    removes the binary (and restores the neutralized components)
#   ./install.sh --help
#
# Installed files:
#   ~/pop-tools/apps/session-trim/cosmic-resources   binary
#   ~/pop-tools/apps/session-trim/VERSION            version from Cargo.toml
#   ~/.local/bin/session-trim-rs                          -> binary (CLI)
#   ~/.local/share/applications/com.github.cosmicresources.rs.desktop
# The configuration stays SHARED: ~/.config/cosmic-resources/config.json (key `idle_quit_minutes`, read by cosmic-app-organizer).
#
# No service: the tool is launched on demand. The inert shims (`~/.local/bin/cosmic-*` marked "# session-trim shim") are shared files.
#
# Priority for finding the binary:
#   1. $RESOURCES_BIN (explicit path)
#   2. crates/session-trim/dist/bin/<arch>/cosmic-resources
#   3. target/release/cosmic-resources
#   4. cargo build --release
set -euo pipefail

DIST_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
CRATE_DIR="$(cd "$DIST_DIR/.." && pwd)"
REPO_DIR="$(cd "$CRATE_DIR/../.." && pwd)"

BIN="cosmic-resources"
APP_ID="com.github.cosmicresources.rs"
INSTALL_DIR_NAME="cosmic-resources-rs"
SHIM_MARKER="# session-trim shim"

# Single layout: ~/pop-tools/apps/<tool key> (base: $POP_TOOLS_HOME).
TOOL_KEY="session-trim"
POP_TOOLS_HOME="${POP_TOOLS_HOME:-$HOME/pop-tools}"
case "$POP_TOOLS_HOME" in
  /?*) ;;
  *) echo "!! POP_TOOLS_HOME must be an absolute path: $POP_TOOLS_HOME" >&2; exit 1 ;;
esac
APP_DIR="$POP_TOOLS_HOME/apps/$TOOL_KEY"
# Old location (before ~/pop-tools): reported at install, cleaned at uninstall.
LEGACY_DIR="$HOME/.local/share/$INSTALL_DIR_NAME"
BIN_DIR="$HOME/.local/bin"
DESKTOP_DIR="$HOME/.local/share/applications"

arch="$(uname -m)"

say()  { printf '==> %s\n' "$*"; }
warn() { printf '!! %s\n' "$*" >&2; }
die()  { warn "$*"; exit 1; }
# Value of an Exec=/ExecStart= field: quoted if the path has spaces.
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
  if [[ -n "${RESOURCES_BIN:-}" ]]; then
    [[ -x "$RESOURCES_BIN" ]] || die "RESOURCES_BIN=$RESOURCES_BIN not found or not executable"
    printf '%s\n' "$RESOURCES_BIN"; return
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
  die "no binary found and 'cargo' missing: install rustup or provide \$RESOURCES_BIN"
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

  mkdir -p "$APP_DIR" "$BIN_DIR" "$DESKTOP_DIR"
  legacy_notice
  install -m 0755 "$src" "$APP_DIR/$BIN"
  ln -sf "$APP_DIR/$BIN" "$BIN_DIR/session-trim-rs"
  say "Installed: $APP_DIR/$BIN  (+ $BIN_DIR/session-trim-rs)"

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

  say "Done."
  echo "   Launch \"Resource Optimizer\" from your application library,"
  echo "   or from the command line: session-trim-rs status"
}

uninstall_all() {
  # Restore the neutralised components (marked files): otherwise they would stay inert with no UI to re-enable them.
  if [[ -d "$BIN_DIR" ]]; then
    for f in "$BIN_DIR"/cosmic-*; do
      [[ -f "$f" ]] || continue
      if head -c 200 "$f" | grep -qF "$SHIM_MARKER"; then
        rm -f "$f"; say "Restored: $(basename "$f")"
      fi
    done
  fi
  rm -f "$BIN_DIR/session-trim-rs"
  # New folder, then old location (compatibility link or leftover).
  for d in "$APP_DIR" "$LEGACY_DIR"; do
    if [[ "$d" == "$LEGACY_DIR" && -L "$d" ]]; then rm -f "$d"; continue; fi
    rm -f "$d/$BIN" "$d/VERSION"
    rmdir "$d" 2>/dev/null || true
  done
  rm -f "$DESKTOP_DIR/$APP_ID.desktop"
  update-desktop-database "$DESKTOP_DIR" 2>/dev/null || true
  say "Rust version uninstalled. Config ~/.config/cosmic-resources/ kept."
}

case "${1:-}" in
  ""|--install)          install_all ;;
  uninstall|--uninstall) uninstall_all ;;
  --help|-h)             sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//' ;;
  *)                     die "unknown argument: $1 (see --help)" ;;
esac
