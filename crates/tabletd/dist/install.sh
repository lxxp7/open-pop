#!/usr/bin/env bash
# Installs the rotation daemon "cosmic-tabletd" (Rust version) for
# the current user, without sudo.
#
#   ./install.sh              daemon + systemd --user service + settings (GTK4) and launcher
#   ./install.sh --panel      + "Tablet mode" button in the top bar
#   ./install.sh --no-gui     daemon only (without the settings or their launcher)
#   ./install.sh uninstall    removes what this script installed
#   ./install.sh --help
#   (--gui is accepted: it is the default behavior)
#
# Installed files:
#   ~/pop-tools/apps/tablet-mode/cosmic-tabletd           daemon
#   ~/pop-tools/apps/tablet-mode/cosmic-tablet-settings   settings (crates/tablet-settings)
#   ~/pop-tools/apps/tablet-mode/VERSION                  version from Cargo.toml
#   ~/.config/systemd/user/cosmic-tablet-mode-rs.service
#   ~/.local/share/applications/com.github.cosmictabletmode.rs*.desktop
# The configuration stays SHARED: ~/.config/cosmic-tablet-mode/config.json.
#
# Priority for finding the daemon binary:
#   1. $TABLETD_BIN (explicit path)
#   2. crates/tabletd/dist/bin/<arch>/cosmic-tabletd   (release binary)
#   3. target/release/cosmic-tabletd                   (existing build)
#   4. cargo build --release                           (fallback, cargo required)
# Same order for the settings ($TABLET_SETTINGS_BIN, cosmic-tablet-settings), but
# their absence is not fatal: the daemon is installed, the settings are skipped
# with a warning.
set -euo pipefail

DIST_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
CRATE_DIR="$(cd "$DIST_DIR/.." && pwd)"
REPO_DIR="$(cd "$CRATE_DIR/../.." && pwd)"

BIN="cosmic-tabletd"
GUI_BIN="cosmic-tablet-settings"      # GTK4 settings (crates/tablet-settings)
APP_ID="com.github.cosmictabletmode.rs"

INSTALL_DIR_NAME="cosmic-tablet-mode-rs"
SERVICE="cosmic-tablet-mode-rs.service"
CONFIG_DIR_NAME="cosmic-tablet-mode"        # shared config (v1 schema)

# Single layout: ~/pop-tools/apps/<tool key> (base: $POP_TOOLS_HOME).
TOOL_KEY="tablet-mode"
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

# Version to write in the VERSION marker: the one in crates/tabletd/Cargo.toml
# (source of truth). Falls back to
# `<bin> --version` when installing from a lone binary, without a source tree.
tool_version() {
  local cargo="$CRATE_DIR/Cargo.toml" v=""
  if [[ -f "$cargo" ]]; then
    # First `version = "x.y.z"` line of the [package] section (ignores
    # `version.workspace = true`).
    v="$(sed -n '/^\[package\]/,/^\[/{ s/^version[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p }' "$cargo" | head -n1)"
  fi
  if [[ -z "$v" && -n "${1:-}" && -x "${1:-}" ]]; then
    v="$("$1" --version 2>/dev/null | awk 'NF{print $NF; exit}')"
  fi
  printf '%s' "$v"
}

locate_binary() {
  if [[ -n "${TABLETD_BIN:-}" ]]; then
    [[ -x "$TABLETD_BIN" ]] || die "TABLETD_BIN=$TABLETD_BIN not found or not executable"
    printf '%s\n' "$TABLETD_BIN"; return
  fi
  local prebuilt="$DIST_DIR/bin/$arch/$BIN"
  if [[ -x "$prebuilt" ]]; then
    printf '%s\n' "$prebuilt"; return
  fi
  local built="$REPO_DIR/target/release/$BIN"
  if [[ -x "$built" ]]; then
    printf '%s\n' "$built"; return
  fi
  if command -v cargo >/dev/null 2>&1; then
    say "No release binary: building (cargo build --release)..." >&2
    ( cd "$REPO_DIR" && cargo build --release --bin "$BIN" ) >&2
    [[ -x "$built" ]] || die "the build did not produce $built"
    printf '%s\n' "$built"; return
  fi
  die "no binary found and 'cargo' missing: install rustup or provide \$TABLETD_BIN"
}

# Settings binary; nothing (and exit 0) if not found: they are optional.
locate_gui() {
  if [[ -n "${TABLET_SETTINGS_BIN:-}" ]]; then
    [[ -x "$TABLET_SETTINGS_BIN" ]] || die "TABLET_SETTINGS_BIN=$TABLET_SETTINGS_BIN not found or not executable"
    printf '%s\n' "$TABLET_SETTINGS_BIN"; return
  fi
  local c
  for c in "$DIST_DIR/bin/$arch/$GUI_BIN" "$(dirname "$1")/$GUI_BIN" "$REPO_DIR/target/release/$GUI_BIN"; do
    [[ -x "$c" ]] && { printf '%s\n' "$c"; return; }
  done
  # Build only in a source tree (Cargo.toml at the root).
  if [[ -f "$REPO_DIR/Cargo.toml" ]] && command -v cargo >/dev/null 2>&1; then
    say "Building the settings (cargo build --release)..." >&2
    ( cd "$REPO_DIR" && cargo build --release -p "$GUI_BIN" ) >&2 || true
    [[ -x "$REPO_DIR/target/release/$GUI_BIN" ]] && printf '%s\n' "$REPO_DIR/target/release/$GUI_BIN"
  fi
  return 0
}

check_runtime() {
  command -v cosmic-randr >/dev/null 2>&1 \
    || warn "cosmic-randr not found (COSMIC session required at runtime)"
  if command -v systemctl >/dev/null 2>&1; then
    systemctl is-active --quiet iio-sensor-proxy \
      || warn "iio-sensor-proxy inactive: sudo apt install iio-sensor-proxy"
  fi
}

# Leftover of an install from before ~/pop-tools: not moved here.
legacy_notice() {
  if [[ -d "$LEGACY_DIR" && ! -L "$LEGACY_DIR" ]]; then
    warn "old installation in $LEGACY_DIR: \"cosmic-pop-manager relocate\" tidies it into $POP_TOOLS_HOME"
  fi
}

install_all() {
  local with_gui="${1:-yes}" with_panel="${2:-no}"
  check_runtime
  local src; src="$(locate_binary)"
  say "Binary: $src"

  mkdir -p "$APP_DIR" "$UNIT_DIR"
  legacy_notice
  install -m 0755 "$src" "$APP_DIR/$BIN"
  say "Installed: $APP_DIR/$BIN"

  # Version marker read by pop-manager to detect updates.
  local ver; ver="$(tool_version "$APP_DIR/$BIN")"
  if [[ -n "$ver" ]]; then
    printf '%s\n' "$ver" > "$APP_DIR/VERSION"
    say "Version : $ver"
  else
    warn "version not found (VERSION marker not written)"
  fi

  sed "s|__EXECSTART__|$(q "$APP_DIR/$BIN")|" \
      "$DIST_DIR/$SERVICE" > "$UNIT_DIR/$SERVICE"
  say "Service : $UNIT_DIR/$SERVICE"

  if command -v systemctl >/dev/null 2>&1; then
    systemctl --user daemon-reload
    systemctl --user enable --now "$SERVICE" \
      || warn "could not start the service (user session?)"
  fi

  if [[ "$with_gui" == "yes" ]]; then
    local gui; gui="$(locate_gui "$src")"
    if [[ -n "$gui" ]]; then
      install -m 0755 "$gui" "$APP_DIR/$GUI_BIN"
      say "Installed: $APP_DIR/$GUI_BIN"
      mkdir -p "$DESKTOP_DIR"
      sed "s|__EXEC__|$(q "$APP_DIR/$GUI_BIN")|" \
          "$DIST_DIR/$APP_ID.desktop" > "$DESKTOP_DIR/$APP_ID.desktop"
      cp "$DIST_DIR/$APP_ID.PanelButton.desktop" "$DESKTOP_DIR/"
      update-desktop-database "$DESKTOP_DIR" 2>/dev/null || true
      say "Launchers installed in $DESKTOP_DIR"
      if [[ "$with_panel" == "yes" ]]; then
        say "Adding the button to the top bar..."
        "$APP_DIR/$GUI_BIN" panel add || warn "failed to add the button (see above)"
        echo "   Apply the button: pkill cosmic-panel   (it restarts by itself)"
      else
        echo "   Top bar button: $APP_DIR/$GUI_BIN panel add && pkill cosmic-panel"
      fi
    else
      warn "settings ($GUI_BIN) not found: daemon only (provide \$TABLET_SETTINGS_BIN or build with cargo)"
    fi
  fi

  say "Done."
  echo "   Status:  systemctl --user status $SERVICE"
  echo "   Journal: journalctl --user -u $SERVICE -f"
}

uninstall_all() {
  # The top bar button first: the binary is needed to remove it.
  local live="$APP_DIR"; [[ -x "$live/$GUI_BIN" ]] || live="$LEGACY_DIR"
  if [[ -x "$live/$GUI_BIN" ]]; then
    "$live/$GUI_BIN" panel remove 2>/dev/null || true
  fi
  if command -v systemctl >/dev/null 2>&1; then
    systemctl --user disable --now "$SERVICE" 2>/dev/null || true
  fi
  rm -f "$UNIT_DIR/$SERVICE"
  # New folder, then old location (compatibility link or leftover).
  for d in "$APP_DIR" "$LEGACY_DIR"; do
    if [[ "$d" == "$LEGACY_DIR" && -L "$d" ]]; then rm -f "$d"; continue; fi
    rm -f "$d/$BIN" "$d/$GUI_BIN" "$d/VERSION"
    rmdir "$d" 2>/dev/null || true
  done
  rm -f "$DESKTOP_DIR/$APP_ID.desktop" "$DESKTOP_DIR/$APP_ID.PanelButton.desktop"
  command -v systemctl >/dev/null 2>&1 && systemctl --user daemon-reload || true
  say "Rust version uninstalled. Config ~/.config/$CONFIG_DIR_NAME/ kept."
}

gui=yes ; panel=no ; action=install
for a in "$@"; do
  case "$a" in
    --install)             action=install ;;
    --gui)                 gui=yes ;;
    --no-gui)              gui=no ;;
    --panel)               panel=yes ;;
    uninstall|--uninstall) action=uninstall ;;
    --help|-h)             sed -n '2,32p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *)                     die "unknown argument: $a (see --help)" ;;
  esac
done
case "$action" in
  install)   install_all "$gui" "$panel" ;;
  uninstall) uninstall_all ;;
esac
