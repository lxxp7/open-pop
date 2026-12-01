#!/usr/bin/env bash
# Installs the "cosmic-widgets" desktop widgets for the current user,
# without sudo.
#
#   ./install.sh              daemon + systemd --user service + settings (GTK4) and its launcher
#   ./install.sh --no-gui     daemon only (no settings, no launcher)
#   ./install.sh --launcher   + a .desktop launcher that restarts the daemon
#   ./install.sh --settings-only   settings only: no service is installed
#   ./install.sh uninstall    remove what this script installed
#   ./install.sh --help
#   (--gui is accepted: it is the default behavior)
#
#   ~/pop-tools/apps/widgets/cosmic-widgets            daemon
#   ~/pop-tools/apps/widgets/cosmic-widgets-settings   settings (crates/widgets-settings)
#   ~/pop-tools/apps/widgets/VERSION                   version from Cargo.toml
#   ~/.config/systemd/user/cosmic-widgets-rs.service
#   ~/.local/share/applications/com.github.cosmicwidgets.rs.Settings.desktop
# Config: ~/.config/cosmic-widgets/config.json
#
# Binary lookup order:
#   1. $WIDGETS_BIN (explicit path)
#   2. crates/widgets/dist/bin/<arch>/cosmic-widgets   (release binary)
#   3. target/release/cosmic-widgets                   (existing build)
#   4. cargo build --release                           (fallback, needs cargo)
# Same order for the settings ($WIDGETS_SETTINGS_BIN, cosmic-widgets-settings),
# but a missing settings binary is not fatal: the daemon is installed and the
# settings are skipped with a warning.
set -euo pipefail

DIST_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
CRATE_DIR="$(cd "$DIST_DIR/.." && pwd)"
REPO_DIR="$(cd "$CRATE_DIR/../.." && pwd)"

BIN="cosmic-widgets"
GUI_BIN="cosmic-widgets-settings"
APP_ID="com.github.cosmicwidgets.rs"
SETTINGS_ID="$APP_ID.Settings"

INSTALL_DIR_NAME="cosmic-widgets-rs"
SERVICE="cosmic-widgets-rs.service"
CONFIG_DIR_NAME="cosmic-widgets"

TOOL_KEY="widgets"
POP_TOOLS_HOME="${POP_TOOLS_HOME:-$HOME/pop-tools}"
case "$POP_TOOLS_HOME" in
  /?*) ;;
  *) echo "!! POP_TOOLS_HOME must be an absolute path : $POP_TOOLS_HOME" >&2; exit 1 ;;
esac
APP_DIR="$POP_TOOLS_HOME/apps/$TOOL_KEY"
LEGACY_DIR="$HOME/.local/share/$INSTALL_DIR_NAME"
DESKTOP_DIR="$HOME/.local/share/applications"
UNIT_DIR="$HOME/.config/systemd/user"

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
  if [[ -n "${WIDGETS_BIN:-}" ]]; then
    [[ -x "$WIDGETS_BIN" ]] || die "WIDGETS_BIN=$WIDGETS_BIN not found or not executable"
    printf '%s\n' "$WIDGETS_BIN"; return
  fi
  local prebuilt="$DIST_DIR/bin/$arch/$BIN"
  [[ -x "$prebuilt" ]] && { printf '%s\n' "$prebuilt"; return; }
  local built="$REPO_DIR/target/release/$BIN"
  [[ -x "$built" ]] && { printf '%s\n' "$built"; return; }
  if command -v cargo >/dev/null 2>&1; then
    say "No release binary: building (cargo build --release)…" >&2
    ( cd "$REPO_DIR" && cargo build --release --bin "$BIN" ) >&2
    [[ -x "$built" ]] || die "the build did not produce $built"
    printf '%s\n' "$built"; return
  fi
  die "no binary found and 'cargo' is missing: install rustup or provide \$WIDGETS_BIN"
}

locate_gui() {
  if [[ -n "${WIDGETS_SETTINGS_BIN:-}" ]]; then
    [[ -x "$WIDGETS_SETTINGS_BIN" ]] || die "WIDGETS_SETTINGS_BIN=$WIDGETS_SETTINGS_BIN not found or not executable"
    printf '%s\n' "$WIDGETS_SETTINGS_BIN"; return
  fi
  local c
  for c in "$DIST_DIR/bin/$arch/$GUI_BIN" "$(dirname "$1")/$GUI_BIN" "$REPO_DIR/target/release/$GUI_BIN"; do
    [[ -x "$c" ]] && { printf '%s\n' "$c"; return; }
  done
  if [[ -f "$REPO_DIR/Cargo.toml" ]] && command -v cargo >/dev/null 2>&1; then
    say "Building the settings (cargo build --release)…" >&2
    ( cd "$REPO_DIR" && cargo build --release -p "cosmic-widgets-settings" ) >&2 || true
    [[ -x "$REPO_DIR/target/release/$GUI_BIN" ]] && printf '%s\n' "$REPO_DIR/target/release/$GUI_BIN"
  fi
  return 0
}

check_runtime() {
  [[ "${XDG_SESSION_TYPE:-}" == "wayland" ]] \
    || warn "not a Wayland session: the widgets (layer-shell) will not appear"
  command -v parec >/dev/null 2>&1 \
    || warn "parec missing: the audio spectrum will stay flat (package pulseaudio-utils / pipewire-pulse)"
  command -v pactl >/dev/null 2>&1 \
    || warn "pactl missing: cannot detect the default audio device"
}

stop_running_daemon() {
  local lock="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/cosmic-widgets.lock"
  if [[ -r "$lock" ]]; then
    local pid; pid="$(tr -cd '0-9' < "$lock" 2>/dev/null || true)"
    [[ -n "$pid" ]] && kill "$pid" 2>/dev/null || true
    sleep 1
  fi
}

legacy_notice() {
  if [[ -d "$LEGACY_DIR" && ! -L "$LEGACY_DIR" ]]; then
    warn "old installation in $LEGACY_DIR: "cosmic-pop-manager relocate" moves it into $POP_TOOLS_HOME"
  fi
}

install_all() {
  local with_gui="${1:-yes}" with_launcher="${2:-no}" with_daemon="${3:-yes}"
  [[ "$with_daemon" == "yes" ]] && check_runtime
  local src; src="$(locate_binary)"
  say "Binaire : $src"

  mkdir -p "$APP_DIR" "$UNIT_DIR"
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

  if [[ "$with_daemon" == "yes" ]]; then
    stop_running_daemon

    sed "s|__EXECSTART__|$(q "$APP_DIR/$BIN")|" \
        "$DIST_DIR/$SERVICE" > "$UNIT_DIR/$SERVICE"
    say "Service : $UNIT_DIR/$SERVICE"

    if command -v systemctl >/dev/null 2>&1; then
      systemctl --user daemon-reload
      systemctl --user enable --now "$SERVICE" \
        || warn "cannot start the service (user session?)"
    fi
  else
    say "Settings only: no service installed."
  fi

  mkdir -p "$DESKTOP_DIR"
  if [[ "$with_gui" == "yes" ]]; then
    local gui; gui="$(locate_gui "$src")"
    if [[ -n "$gui" ]]; then
      install -m 0755 "$gui" "$APP_DIR/$GUI_BIN"
      say "Installed: $APP_DIR/$GUI_BIN"
      sed "s|__EXEC__|$(q "$APP_DIR/$GUI_BIN")|" \
          "$DIST_DIR/$SETTINGS_ID.desktop" > "$DESKTOP_DIR/$SETTINGS_ID.desktop"
      update-desktop-database "$DESKTOP_DIR" 2>/dev/null || true
      say "Settings launcher: $DESKTOP_DIR/$SETTINGS_ID.desktop"
    else
      warn "settings ($GUI_BIN) not found: daemon only (provide \$WIDGETS_SETTINGS_BIN or build with cargo)"
    fi
  fi

  if [[ "$with_launcher" == "yes" ]]; then
    sed "s|__EXEC__|$(q "$APP_DIR/$BIN")|" \
        "$DIST_DIR/$APP_ID.desktop" > "$DESKTOP_DIR/$APP_ID.desktop"
    update-desktop-database "$DESKTOP_DIR" 2>/dev/null || true
    say "Daemon launcher: $DESKTOP_DIR/$APP_ID.desktop"
  fi

  say "Done."
  echo "   Settings: $APP_DIR/$GUI_BIN  (or \"Desktop Widgets Settings\" in the launcher)"
  echo "              or ~/.config/$CONFIG_DIR_NAME/config.json (hot-reloaded)"
  if [[ "$with_daemon" == "yes" ]]; then
    echo "   Status   : systemctl --user status $SERVICE"
    echo "   Log      : journalctl --user -u $SERVICE -f"
  else
    echo "   Daemon: ./install.sh   (installs the service)"
  fi
}

uninstall_all() {
  if command -v systemctl >/dev/null 2>&1; then
    systemctl --user disable --now "$SERVICE" 2>/dev/null || true
  fi
  rm -f "$UNIT_DIR/$SERVICE"
  for d in "$APP_DIR" "$LEGACY_DIR"; do
    if [[ "$d" == "$LEGACY_DIR" && -L "$d" ]]; then rm -f "$d"; continue; fi
    rm -f "$d/$BIN" "$d/$GUI_BIN" "$d/VERSION"
    rmdir "$d" 2>/dev/null || true
  done
  rm -f "$DESKTOP_DIR/$APP_ID.desktop" "$DESKTOP_DIR/$SETTINGS_ID.desktop"
  command -v systemctl >/dev/null 2>&1 && systemctl --user daemon-reload || true
  say "Uninstalled. Config ~/.config/$CONFIG_DIR_NAME/ kept."
}

gui=yes ; launcher=no ; daemon=yes ; action=install
for a in "$@"; do
  case "$a" in
    --install)             action=install ;;
    --gui)                 gui=yes ;;
    --no-gui)              gui=no ;;
    --launcher)            launcher=yes ;;
    --settings-only)       daemon=no ;;
    uninstall|--uninstall) action=uninstall ;;
    --help|-h)             sed -n '2,27p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *)                     die "unknown argument: $a (see --help)" ;;
  esac
done
case "$action" in
  install)   install_all "$gui" "$launcher" "$daemon" ;;
  uninstall) uninstall_all ;;
esac
