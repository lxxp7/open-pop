#!/usr/bin/env bash
# Installs the Application Organizer for the current user, without sudo.
#   ./install.sh                 binary + .desktop launchers (COSMIC library)
#   ./install.sh --panel         + top bar button (next to the native one)
#   ./install.sh --super         + Super key -> organizer (replaces AppLibrary)
#   ./install.sh --menu          + Super+Space -> system menu (cosmic-app-organizer --menu)
#   ./install.sh --panel --super --menu   everything
#   ./install.sh uninstall       remove what this script installed
#   ./install.sh --help
# Priority for locating the binary:
#   1. $ORGANIZER_BIN (explicit path)
#   2. crates/organizer/dist/bin/<arch>/cosmic-app-organizer  (release binary)
#   3. target/release/cosmic-app-organizer                    (existing build)
#   4. cargo build --release                                  (fallback, needs cargo)
set -euo pipefail

DIST_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
CRATE_DIR="$(cd "$DIST_DIR/.." && pwd)"
REPO_DIR="$(cd "$CRATE_DIR/../.." && pwd)"

BIN="cosmic-app-organizer"
APP_ID="com.github.cosmicapporganizer.rs"
INSTALL_DIR_NAME="cosmic-app-organizer-rs"

# Single layout: ~/pop-tools/apps/<tool key> (base: $POP_TOOLS_HOME).
TOOL_KEY="organizer"
POP_TOOLS_HOME="${POP_TOOLS_HOME:-$HOME/pop-tools}"
case "$POP_TOOLS_HOME" in
  /?*) ;;
  *) echo "!! POP_TOOLS_HOME must be an absolute path: $POP_TOOLS_HOME" >&2; exit 1 ;;
esac
APP_DIR="$POP_TOOLS_HOME/apps/$TOOL_KEY"
LEGACY_DIR="$HOME/.local/share/$INSTALL_DIR_NAME"
DESKTOP_DIR="$HOME/.local/share/applications"

arch="$(uname -m)"

say()  { printf '==> %s\n' "$*"; }
warn() { printf '!! %s\n' "$*" >&2; }
die()  { warn "$*"; exit 1; }
# Value of an Exec=/ExecStart= field: quoted if the path has spaces.
q()    { case "$1" in *[[:space:]]*) printf '"%s"' "$1" ;; *) printf '%s' "$1" ;; esac; }

# Version to write in the VERSION marker: the one from crates/organizer/Cargo.toml
# (source of truth for update detection). Falls back to `<bin> --version`
# when installing from a lone binary, outside the source tree.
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
  if [[ -n "${ORGANIZER_BIN:-}" ]]; then
    [[ -x "$ORGANIZER_BIN" ]] || die "ORGANIZER_BIN=$ORGANIZER_BIN not found or not executable"
    printf '%s\n' "$ORGANIZER_BIN"; return
  fi
  local prebuilt="$DIST_DIR/bin/$arch/$BIN"
  [[ -x "$prebuilt" ]] && { printf '%s\n' "$prebuilt"; return; }
  local built="$REPO_DIR/target/release/$BIN"
  [[ -x "$built" ]] && { printf '%s\n' "$built"; return; }
  if command -v cargo >/dev/null 2>&1; then
    say "No release binary: compiling (cargo build --release)…" >&2
    ( cd "$REPO_DIR" && cargo build --release -p "$BIN" ) >&2
    [[ -x "$built" ]] || die "the build did not produce $built"
    printf '%s\n' "$built"; return
  fi
  die "no binary found and 'cargo' is missing: install rustup or provide \$ORGANIZER_BIN"
}

check_runtime() {
  command -v gdbus >/dev/null 2>&1 \
    || warn "gdbus not found: the quick toggle (applet mode) will be a plain launch"
}

legacy_notice() {
  if [[ -d "$LEGACY_DIR" && ! -L "$LEGACY_DIR" ]]; then
    warn "old installation in $LEGACY_DIR: \"cosmic-pop-manager relocate\" moves it into $POP_TOOLS_HOME"
  fi
}

install_all() {
  local with_panel="$1" with_super="$2" with_menu="$3"
  check_runtime
  local src; src="$(locate_binary)"
  say "Binary: $src"

  mkdir -p "$APP_DIR" "$DESKTOP_DIR"
  legacy_notice
  install -m 0755 "$src" "$APP_DIR/$BIN"
  install -m 0755 "$DIST_DIR/organizer-launch.sh" "$APP_DIR/organizer-launch.sh"
  install -m 0755 "$DIST_DIR/menu-launch.sh" "$APP_DIR/menu-launch.sh"
  say "Installed: $APP_DIR/$BIN"

  local ver; ver="$(tool_version "$APP_DIR/$BIN")"
  if [[ -n "$ver" ]]; then
    printf '%s\n' "$ver" > "$APP_DIR/VERSION"
    say "Version: $ver"
  else
    warn "version not found (VERSION marker not written)"
  fi

  say "Launcher (COSMIC library, normal window): $APP_ID.desktop"
  sed "s|__EXEC__|$(q "$APP_DIR/$BIN")|" \
      "$DIST_DIR/$APP_ID.desktop" > "$DESKTOP_DIR/$APP_ID.desktop"

  say "Applet target (quick toggle, resident): $APP_ID.Applet.desktop"
  sed "s|__EXEC_APPLET__|$(q "$APP_DIR/organizer-launch.sh")|" \
      "$DIST_DIR/$APP_ID.Applet.desktop" > "$DESKTOP_DIR/$APP_ID.Applet.desktop"

  say "System menu (on demand): $APP_ID.Menu.desktop"
  sed "s|__EXEC_MENU__|$(q "$APP_DIR/menu-launch.sh")|" \
      "$DIST_DIR/$APP_ID.Menu.desktop" > "$DESKTOP_DIR/$APP_ID.Menu.desktop"

  say "Applet (top bar button): $APP_ID.PanelButton.desktop"
  cp "$DIST_DIR/$APP_ID.PanelButton.desktop" "$DESKTOP_DIR/"

  update-desktop-database "$DESKTOP_DIR" 2>/dev/null || true

  if [[ "$with_panel" == "yes" ]]; then
    say "Adding the button to the top bar…"
    "$APP_DIR/$BIN" panel add || warn "failed to add the button (see above)"
  fi
  if [[ "$with_super" == "yes" ]]; then
    say "Redirecting the Super key…"
    "$APP_DIR/$BIN" shortcut add || warn "Super shortcut failed (see above)"
  fi
  if [[ "$with_menu" == "yes" ]]; then
    say "Super+Space shortcut -> system menu…"
    "$APP_DIR/$BIN" shortcut menu-add || warn "Super+Space shortcut failed (see above)"
  fi

  say "Done."
  echo "   Direct launch: $APP_DIR/$BIN"
  if [[ "$with_panel" == "yes" ]]; then
    echo "   Apply the button: pkill cosmic-panel   (it restarts by itself)"
  fi
  if [[ "$with_panel" != "yes" ]]; then
    echo "   Top bar button (next to the native one): $APP_DIR/$BIN panel add && pkill cosmic-panel"
  fi
  if [[ "$with_super" != "yes" ]]; then
    echo "   Super key -> organizer          : $APP_DIR/$BIN shortcut add"
  fi
  echo "   System menu (on demand)         : $APP_DIR/menu-launch.sh"
  if [[ "$with_menu" != "yes" ]]; then
    echo "   Super+Space -> system menu      : $APP_DIR/$BIN shortcut menu-add"
  fi
  # (a trailing "[[ ... ]] && echo" that fails would make the script exit with an
  # error after a successful install, when --menu is given)
}

uninstall_all() {
  # Remove the button + shortcut first while the binary is still there (both
  # operations are idempotent and only touch our own entry).
  # (the binary at the old location is used until "relocate" has run)
  local live="$APP_DIR"; [[ -x "$live/$BIN" ]] || live="$LEGACY_DIR"
  if [[ -x "$live/$BIN" ]]; then
    "$live/$BIN" panel remove 2>/dev/null || true
    "$live/$BIN" shortcut remove 2>/dev/null || true
    "$live/$BIN" shortcut menu-remove 2>/dev/null || true
  fi
  for d in "$APP_DIR" "$LEGACY_DIR"; do
    if [[ "$d" == "$LEGACY_DIR" && -L "$d" ]]; then rm -f "$d"; continue; fi
    rm -f "$d/$BIN" "$d/organizer-launch.sh" "$d/menu-launch.sh" "$d/VERSION"
    rmdir "$d" 2>/dev/null || true
  done
  rm -f "$DESKTOP_DIR/$APP_ID.desktop" \
        "$DESKTOP_DIR/$APP_ID.Applet.desktop" \
        "$DESKTOP_DIR/$APP_ID.Menu.desktop" \
        "$DESKTOP_DIR/$APP_ID.PanelButton.desktop"
  update-desktop-database "$DESKTOP_DIR" 2>/dev/null || true
  say "Uninstalled. Config ~/.config/cosmic-app-organizer/ kept."
}

panel=no ; super=no ; menu=no ; action=install
for a in "$@"; do
  case "$a" in
    --panel)               panel=yes ;;
    --super)               super=yes ;;
    --menu)                menu=yes ;;
    ""|--install)          action=install ;;
    uninstall|--uninstall) action=uninstall ;;
    --help|-h)             sed -n '2,/^set /p' "$0" | sed '$d; s/^# \{0,1\}//' ; exit 0 ;;
    *)                     die "unknown argument: $a (see --help)" ;;
  esac
done

case "$action" in
  install)   install_all "$panel" "$super" "$menu" ;;
  uninstall) uninstall_all ;;
esac
