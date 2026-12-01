#!/usr/bin/env bash
# Installs the Update Center (Rust version) for the current user,
# without sudo.
#
#   ./install.sh              binary + launchers + periodic check (timer)
#   ./install.sh --panel      + top bar button (next to the indicators)
#   ./install.sh uninstall    removes what this script installed
#   ./install.sh --help
#
# Installed files:
#   ~/pop-tools/apps/update-center/cosmic-update-center   binary (GUI + check + panel)
#   ~/pop-tools/apps/update-center/VERSION                version from Cargo.toml
#   ~/.config/systemd/user/cosmic-update-center-rs.{service,timer}
#   ~/.local/share/applications/com.github.cosmicupdatecenter.rs*.desktop
#   ~/.cache/cosmic-update-center-rs/state                        checker state
#
# Only one checker must run: if the Python timer (cosmic-update-center.timer)
# is active, it is disabled in favour of the Rust version, without deleting anything.
# The top bar button is exclusive too (same RON): --panel switches to it.
#
# Priority for finding the binary:
#   1. $UPDATECENTER_BIN
#   2. crates/update-center/dist/bin/<arch>/cosmic-update-center
#   3. target/release/cosmic-update-center
#   4. cargo build --release
set -euo pipefail

DIST_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
CRATE_DIR="$(cd "$DIST_DIR/.." && pwd)"
REPO_DIR="$(cd "$CRATE_DIR/../.." && pwd)"

BIN="cosmic-update-center"
APP_ID="com.github.cosmicupdatecenter.rs"
INSTALL_DIR_NAME="cosmic-update-center-rs"
SERVICE="cosmic-update-center-rs.service"
TIMER="cosmic-update-center-rs.timer"
PY_TIMER="cosmic-update-center.timer"

# Single layout: ~/pop-tools/apps/<tool key> (base: $POP_TOOLS_HOME).
TOOL_KEY="update-center"
POP_TOOLS_HOME="${POP_TOOLS_HOME:-$HOME/pop-tools}"
case "$POP_TOOLS_HOME" in
  /?*) ;;
  *) echo "!! POP_TOOLS_HOME must be an absolute path: $POP_TOOLS_HOME" >&2; exit 1 ;;
esac
APP_DIR="$POP_TOOLS_HOME/apps/$TOOL_KEY"
# Old location (before ~/pop-tools): reported at install, cleaned at uninstall.
LEGACY_DIR="$HOME/.local/share/$INSTALL_DIR_NAME"
DESKTOP_DIR="$HOME/.local/share/applications"
UNIT_DIR="$HOME/.config/systemd/user"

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
  if [[ -n "${UPDATECENTER_BIN:-}" ]]; then
    [[ -x "$UPDATECENTER_BIN" ]] || die "UPDATECENTER_BIN=$UPDATECENTER_BIN not found or not executable"
    printf '%s\n' "$UPDATECENTER_BIN"; return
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
  die "no binary found and 'cargo' missing: install rustup or provide \$UPDATECENTER_BIN"
}

disable_python_timer() {
  command -v systemctl >/dev/null 2>&1 || return 0
  if systemctl --user is-enabled --quiet "$PY_TIMER" 2>/dev/null \
     || systemctl --user is-active --quiet "$PY_TIMER" 2>/dev/null; then
    systemctl --user disable --now "$PY_TIMER" 2>/dev/null || true
    say "Python checker disabled in favour of the Rust version."
    echo "   (its files stay in place; reinstall v1 to go back)"
  fi
}

# Leftover of an install from before ~/pop-tools: not moved here.
legacy_notice() {
  if [[ -d "$LEGACY_DIR" && ! -L "$LEGACY_DIR" ]]; then
    warn "old installation in $LEGACY_DIR: "cosmic-pop-manager relocate" tidies it into $POP_TOOLS_HOME"
  fi
}

install_all() {
  local with_panel="${1:-no}"
  local src; src="$(locate_binary)"
  say "Binaire : $src"

  mkdir -p "$APP_DIR" "$DESKTOP_DIR" "$UNIT_DIR"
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
  cp "$DIST_DIR/$APP_ID.PanelButton.desktop" "$DESKTOP_DIR/"
  update-desktop-database "$DESKTOP_DIR" 2>/dev/null || true
  say "Lanceurs : $DESKTOP_DIR/$APP_ID*.desktop"

  disable_python_timer

  sed "s|__EXECSTART__|$(q "$APP_DIR/$BIN")|" \
      "$DIST_DIR/$SERVICE" > "$UNIT_DIR/$SERVICE"
  cp "$DIST_DIR/$TIMER" "$UNIT_DIR/$TIMER"
  say "Units: $UNIT_DIR/$SERVICE + $TIMER"
  if command -v systemctl >/dev/null 2>&1; then
    systemctl --user daemon-reload
    systemctl --user enable --now "$TIMER" \
      || warn "could not enable the timer (user session?)"
  fi

  if [[ "$with_panel" == "yes" ]]; then
    say "Adding the button to the top bar..."
    "$APP_DIR/$BIN" panel add || warn "failed to add the button (see above)"
  else
    echo "   Top bar button: $APP_DIR/$BIN panel add && pkill cosmic-panel"
  fi

  say "Done."
  echo "   Window: $APP_DIR/$BIN"
  echo "   Timer   : systemctl --user list-timers $TIMER"
}

uninstall_all() {
  if command -v systemctl >/dev/null 2>&1; then
    systemctl --user disable --now "$TIMER" 2>/dev/null || true
  fi
  local live="$APP_DIR"; [[ -x "$live/$BIN" ]] || live="$LEGACY_DIR"
  if [[ -x "$live/$BIN" ]]; then
    "$live/$BIN" panel remove 2>/dev/null || true
  fi
  rm -f "$UNIT_DIR/$SERVICE" "$UNIT_DIR/$TIMER"
  # New folder, then old location (compatibility link or leftover).
  for d in "$APP_DIR" "$LEGACY_DIR"; do
    if [[ "$d" == "$LEGACY_DIR" && -L "$d" ]]; then rm -f "$d"; continue; fi
    rm -f "$d/$BIN" "$d/VERSION"
    rmdir "$d" 2>/dev/null || true
  done
  rm -f "$DESKTOP_DIR/$APP_ID.desktop" "$DESKTOP_DIR/$APP_ID.PanelButton.desktop"
  rm -rf "$HOME/.cache/cosmic-update-center-rs"
  command -v systemctl >/dev/null 2>&1 && systemctl --user daemon-reload || true
  update-desktop-database "$DESKTOP_DIR" 2>/dev/null || true
  say "Rust version uninstalled."
}

panel=no ; action=install
for a in "$@"; do
  case "$a" in
    --panel)               panel=yes ;;
    ""|--install)          action=install ;;
    uninstall|--uninstall) action=uninstall ;;
    --help|-h)             sed -n '2,20p' "$0" | sed 's/^# \{0,1\}//' ; exit 0 ;;
    *)                     die "unknown argument: $a (see --help)" ;;
  esac
done

case "$action" in
  install)   install_all "$panel" ;;
  uninstall) uninstall_all ;;
esac
