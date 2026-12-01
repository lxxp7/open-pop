#!/usr/bin/env bash
# Installs the "pop-osk" on-screen keyboard for the current user, without sudo.
#
#   ./install.sh              binary + launcher + ~/.local/bin/pop-osk link + systemd unit
#                             (not enabled: the keyboard starts on demand, on the first
#                             "pop-osk toggle" / button click)
#   ./install.sh --autostart  + service enabled: the daemon runs from login
#                             (automatic appearance on text fields)
#   ./install.sh --panel      + "On-screen keyboard" button in the top bar
#   ./install.sh uninstall    removes what this script installed
#   ./install.sh --help
#
# What this script installs:
#   ~/pop-tools/apps/osk/pop-osk                    binary (daemon + command line)
#   ~/pop-tools/apps/osk/VERSION                    version from Cargo.toml
#   ~/.local/bin/pop-osk                            link to the binary
#   ~/.local/share/applications/com.github.poposk{,.PanelButton}.desktop
#   ~/.config/systemd/user/pop-osk.service          (enabled only with --autostart)
# No link named "cosmic-osk": COSMIC already ships that package (/usr/bin/cosmic-osk).
# Settings: ~/.config/cosmic-tablet-mode/config.json (osk_* keys, see README).
#
# Binary lookup order:
#   1. $OSK_BIN (explicit path)
#   2. crates/osk/dist/bin/<arch>/pop-osk   (release binary)
#   3. target/release/pop-osk               (existing build)
#   4. cargo build --release                (fallback, cargo required)
set -euo pipefail

DIST_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
CRATE_DIR="$(cd "$DIST_DIR/.." && pwd)"
REPO_DIR="$(cd "$CRATE_DIR/../.." && pwd)"

BIN="pop-osk"
APP_ID="com.github.poposk"
INSTALL_DIR_NAME="pop-osk-rs"
SERVICE="pop-osk.service"

TOOL_KEY="osk"
POP_TOOLS_HOME="${POP_TOOLS_HOME:-$HOME/pop-tools}"
case "$POP_TOOLS_HOME" in
  /?*) ;;
  *) echo "!! POP_TOOLS_HOME must be an absolute path: $POP_TOOLS_HOME" >&2; exit 1 ;;
esac
APP_DIR="$POP_TOOLS_HOME/apps/$TOOL_KEY"
LEGACY_DIR="$HOME/.local/share/$INSTALL_DIR_NAME"
LINK_DIR="$HOME/.local/bin"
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
  if [[ -n "${OSK_BIN:-}" ]]; then
    [[ -x "$OSK_BIN" ]] || die "OSK_BIN=$OSK_BIN not found or not executable"
    printf '%s\n' "$OSK_BIN"; return
  fi
  local prebuilt="$DIST_DIR/bin/$arch/$BIN"
  [[ -x "$prebuilt" ]] && { printf '%s\n' "$prebuilt"; return; }
  local built="$REPO_DIR/target/release/$BIN"
  [[ -x "$built" ]] && { printf '%s\n' "$built"; return; }
  if command -v cargo >/dev/null 2>&1; then
    say "No release binary: building (cargo build --release)…" >&2
    ( cd "$REPO_DIR" && cargo build --release -p "$BIN" ) >&2
    [[ -x "$built" ]] || die "the build did not produce $built"
    printf '%s\n' "$built"; return
  fi
  die "no binary found and 'cargo' missing — install rustup or provide \$OSK_BIN"
}

install_all() {
  local with_panel="$1" autostart="$2"
  local src; src="$(locate_binary)"
  say "Binary: $src"

  mkdir -p "$APP_DIR" "$DESKTOP_DIR" "$UNIT_DIR" "$LINK_DIR"
  # The running daemon is replaced by a fresh file (tmp + rename):
  # "text file busy" otherwise.
  install -m 0755 "$src" "$APP_DIR/$BIN.new"
  mv -f "$APP_DIR/$BIN.new" "$APP_DIR/$BIN"
  say "Installed: $APP_DIR/$BIN"

  local ver; ver="$(tool_version "$APP_DIR/$BIN")"
  if [[ -n "$ver" ]]; then
    printf '%s\n' "$ver" > "$APP_DIR/VERSION"
    say "Version: $ver"
  else
    warn "version not found (VERSION marker not written)"
  fi

  # Link ~/.local/bin/pop-osk (never "cosmic-osk"). An ordinary
  # file that is not ours is not replaced.
  if [[ -e "$LINK_DIR/$BIN" && ! -L "$LINK_DIR/$BIN" ]]; then
    warn "$LINK_DIR/$BIN exists and is not a link: left as is"
  else
    ln -sfn "$APP_DIR/$BIN" "$LINK_DIR/$BIN"
    say "Link: $LINK_DIR/$BIN"
  fi

  sed "s|__EXEC__|$(q "$APP_DIR/$BIN")|" \
      "$DIST_DIR/$APP_ID.desktop" > "$DESKTOP_DIR/$APP_ID.desktop"
  cp "$DIST_DIR/$APP_ID.PanelButton.desktop" "$DESKTOP_DIR/"
  update-desktop-database "$DESKTOP_DIR" 2>/dev/null || true
  say "Launchers: $DESKTOP_DIR/$APP_ID*.desktop"

  sed "s|__EXECSTART__|$(q "$APP_DIR/$BIN")|" \
      "$DIST_DIR/$SERVICE" > "$UNIT_DIR/$SERVICE"
  say "Unit: $UNIT_DIR/$SERVICE"
  if command -v systemctl >/dev/null 2>&1; then
    systemctl --user daemon-reload || true
    if [[ "$autostart" == "yes" ]]; then
      systemctl --user enable --now "$SERVICE" \
        || warn "cannot enable the service (user session?)"
    fi
  fi

  if [[ "$with_panel" == "yes" ]]; then
    say "Adding the button to the top bar…"
    "$APP_DIR/$BIN" panel add || warn "failed to add the button (see above)"
  else
    echo "   Top bar button: $APP_DIR/$BIN panel add   (then restart cosmic-panel)"
  fi

  say "Done."
  echo "   Open / close: $APP_DIR/$BIN toggle"
  if [[ "$autostart" != "yes" ]]; then
    echo "   Automatic appearance on text fields: ./install.sh --autostart"
  fi
  echo "   GTK/Qt apps: "im-config -n none" then log out and in (otherwise GTK_IM_MODULE=ibus"
  echo "   stops them from opening the keyboard by themselves; the button works everywhere)."
}

uninstall_all() {
  if [[ -x "$APP_DIR/$BIN" ]]; then
    "$APP_DIR/$BIN" quit 2>/dev/null || true
    "$APP_DIR/$BIN" panel remove 2>/dev/null || true
  fi
  if command -v systemctl >/dev/null 2>&1; then
    systemctl --user disable --now "$SERVICE" 2>/dev/null || true
  fi
  rm -f "$UNIT_DIR/$SERVICE"
  # The link is only removed if it points to us.
  if [[ -L "$LINK_DIR/$BIN" && "$(readlink "$LINK_DIR/$BIN")" == "$APP_DIR/$BIN" ]]; then
    rm -f "$LINK_DIR/$BIN"
  fi
  rm -f "$APP_DIR/$BIN" "$APP_DIR/$BIN.new" "$APP_DIR/VERSION"
  rmdir "$APP_DIR" "$LEGACY_DIR" 2>/dev/null || true
  rm -f "$DESKTOP_DIR/$APP_ID.desktop" "$DESKTOP_DIR/$APP_ID.PanelButton.desktop"
  command -v systemctl >/dev/null 2>&1 && systemctl --user daemon-reload || true
  update-desktop-database "$DESKTOP_DIR" 2>/dev/null || true
  say "On-screen keyboard uninstalled."
  echo "   Settings (osk_* keys of ~/.config/cosmic-tablet-mode/config.json) are kept."
}

panel=no ; autostart=no ; action=install
for a in "$@"; do
  case "$a" in
    --panel)               panel=yes ;;
    --autostart)           autostart=yes ;;
    ""|--install)          action=install ;;
    uninstall|--uninstall) action=uninstall ;;
    --help|-h)             sed -n '2,27p' "$0" | sed 's/^# \{0,1\}//' ; exit 0 ;;
    *)                     die "unknown argument: $a (see --help)" ;;
  esac
done

case "$action" in
  install)   install_all "$panel" "$autostart" ;;
  uninstall) uninstall_all ;;
esac
