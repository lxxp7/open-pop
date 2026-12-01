#!/usr/bin/env bash
# Installer for the Pop!_OS / COSMIC tools (Rust).
#
#   ./install.sh                      interactive menu
#   ./install.sh --all                install everything
#   ./install.sh organizer osk        install only those
#   ./install.sh --list               list the tools
#   ./install.sh --dry-run ...        show what would be done, without doing anything
#
# A tool is installed if a binary is available (variable <TOOL>_BIN,
# crates/<c>/dist/bin/<arch>/, or target/release/) or if cargo is present.
#
# Each tool is installed in ~/pop-tools/apps/<tool> (base: $POP_TOOLS_HOME) and
# its launchers in ~/.local/share/applications, without sudo.
# To install, update and remove afterwards: cosmic-pop-manager.
set -uo pipefail

SRC_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# key | display name | description | crate | binary | binary variable
# Crate, binary and variable must match manifest.json ("rust" block):
# the test crates/pop-manager/tests/manifest.rs checks it.
TOOLS=(
  "pop-manager|Pop Manager|Installs, updates and removes the other tools (recommended)|crates/pop-manager|cosmic-pop-manager-gui|POPMANAGER_BIN"
  "organizer|Application Organizer|Grid with pages and folders, uninstall, .deb install, system updates|crates/organizer|cosmic-app-organizer|ORGANIZER_BIN"
  "tablet-mode|Tablet Mode|Automatic screen rotation (convertible PCs only)|crates/tabletd|cosmic-tabletd|TABLETD_BIN"
  "update-center|Update Center|APT + Flatpak in a single window, with notifications|crates/update-center|cosmic-update-center|UPDATECENTER_BIN"
  "maintenance|Maintenance|Disk cleanup: cache, logs, orphaned packages|crates/maintenance|cosmic-maintenance|MAINTENANCE_BIN"
  "widgets|Desktop Widgets|Audio spectrum, clock, gauges and sticky notes on the wallpaper|crates/widgets|cosmic-widgets|WIDGETS_BIN"
  "osk|On-screen Keyboard|Touch keyboard that opens on text fields (tablet mode) or from a bar button|crates/osk|pop-osk|OSK_BIN"
  "session-trim|Resource Optimizer|See where memory goes and reclaim it: COSMIC components, services, shutdown after inactivity|crates/session-trim|cosmic-resources|RESOURCES_BIN"
)

c_bold=$'\033[1m'; c_dim=$'\033[2m'; c_ok=$'\033[32m'; c_err=$'\033[31m'; c_warn=$'\033[33m'; c_off=$'\033[0m'
ARCH="$(uname -m)"
DRY=0
ALL_MODE=0

# Fills T_KEY T_NAME T_DESC T_CRATE T_BIN T_ENV for key $1; fails if unknown.
find_tool() {
  local t
  for t in "${TOOLS[@]}"; do
    IFS='|' read -r T_KEY T_NAME T_DESC T_CRATE T_BIN T_ENV <<< "$t"
    [[ "$T_KEY" == "$1" ]] && return 0
  done
  return 1
}

# Binary source of the current tool (find_tool already called):
#   "env:<path>", "prebuilt:<path>", "cargo", or nothing (unavailable).
tool_source() {
  [[ -n "$T_CRATE" ]] || return 0
  local envval="${!T_ENV:-}"
  if [[ -n "$envval" && -x "$envval" ]]; then echo "env:$envval"; return; fi
  local p
  for p in "$SRC_DIR/$T_CRATE/dist/bin/$ARCH/$T_BIN" "$SRC_DIR/target/release/$T_BIN"; do
    if [[ -x "$p" ]]; then echo "prebuilt:$p"; return; fi
  done
  if command -v cargo >/dev/null 2>&1; then echo "cargo"; fi
  return 0
}

# Fails (message on stderr) if there is neither a binary nor cargo.
check_src() {
  [[ -n "$(tool_source)" ]] && return 0
  echo "${c_err}!! $T_KEY: neither a release binary nor cargo.${c_off}" >&2
  echo "   Install rustup, or put the binary in $T_CRATE/dist/bin/$ARCH/$T_BIN, or set $T_ENV." >&2
  return 1
}

describe_source() {
  local src; src="$(tool_source)"
  case "$src" in
    env:*)      echo "binary provided by $T_ENV" ;;
    prebuilt:*) echo "release binary ready" ;;
    cargo)      echo "build with cargo" ;;
    *)          echo "unavailable" ;;
  esac
}

list_tools() {
  echo "${c_bold}Available tools:${c_off}"
  local t
  for t in "${TOOLS[@]}"; do
    find_tool "${t%%|*}"
    printf "  ${c_bold}%-14s${c_off} %s\n" "$T_KEY" "$T_NAME"
    printf "                 ${c_dim}%s${c_off}\n" "$T_DESC"
    printf "                 ${c_dim}source: %s${c_off}\n" "$(describe_source)"
  done
}

install_one() {
  local key="$1"
  if ! find_tool "$key"; then
    echo "${c_err}!! Unknown tool: $key${c_off}"; return 1
  fi
  check_src || return 1
  local script="$SRC_DIR/$T_CRATE/dist/install.sh" envprefix="" src
  src="$(tool_source)"
  # A binary already found (ready release) is passed as is to the crate's
  # installer; otherwise the installer builds with cargo.
  [[ "$src" == prebuilt:* ]] && envprefix="$T_ENV=${src#prebuilt:}"
  if [[ ! -f "$script" ]]; then
    echo "${c_err}!! Installer not found for $key: $script${c_off}"; return 1
  fi
  echo
  echo "${c_bold}==> $T_NAME${c_off}"
  if (( DRY )); then
    echo "    [dry run] ${envprefix:+$envprefix }bash $script"
    return 0
  fi
  if [[ -n "$envprefix" ]]; then
    env "$envprefix" bash "$script"
  else
    bash "$script"
  fi
  local rc=$?
  if (( rc == 0 )); then
    echo "${c_ok}    installed ✓${c_off}"; return 0
  fi
  echo "${c_err}    failed${c_off}"; return 1
}

interactive() {
  echo "${c_bold}Pop!_OS tools: installation${c_off}"
  echo
  local i=1 keys=() t
  for t in "${TOOLS[@]}"; do
    find_tool "${t%%|*}"
    printf "  ${c_bold}%d)${c_off} %-28s ${c_dim}%s${c_off}\n" "$i" "$T_NAME" "$T_DESC"
    keys+=("$T_KEY"); ((i++))
  done
  echo
  echo "  Enter the numbers separated by spaces (e.g. 1 4)"
  echo "  ${c_dim}\"a\" to install everything, Enter to cancel${c_off}"
  printf "> "
  read -r answer
  [[ -z "$answer" ]] && { echo "Cancelled."; exit 0; }
  local chosen=()
  if [[ "$answer" == "a" || "$answer" == "A" ]]; then
    chosen=("${keys[@]}")
  else
    local n
    for n in $answer; do
      if [[ "$n" =~ ^[0-9]+$ ]] && (( n >= 1 && n <= ${#keys[@]} )); then
        chosen+=("${keys[$((n-1))]}")
      else
        echo "${c_dim}  (ignored: $n)${c_off}"
      fi
    done
  fi
  [[ ${#chosen[@]} -eq 0 ]] && { echo "Nothing to install."; exit 0; }
  run_install "${chosen[@]}"
}

run_install() {
  local ok=0 fail=0 key
  for key in "$@"; do
    if install_one "$key"; then ((ok++)); else ((fail++)); fi
  done
  echo
  local what="installed"; (( DRY )) && what="simulated"
  echo "${c_bold}Done:${c_off} ${c_ok}$ok $what${c_off}$( ((fail)) && echo ", ${c_err}$fail failed${c_off}")"
  (( DRY )) || echo "${c_dim}The tools appear in your application library.${c_off}"
  (( fail == 0 ))
}

ACTION=""; KEYS=()
for a in "$@"; do
  case "$a" in
    --dry-run|-n) DRY=1 ;;
    --list|-l)    ACTION=list ;;
    --all|-a)     ACTION=all ;;
    --help|-h)    awk 'NR > 1 { if (!/^#/) exit; sub(/^# ?/, ""); print }' "$0"; exit 0 ;;
    -*)           echo "Unknown option: $a (see --help)" >&2; exit 2 ;;
    *)            KEYS+=("$a") ;;
  esac
done

case "$ACTION" in
  list) list_tools ;;
  all)  ALL_MODE=1; _keys=(); for t in "${TOOLS[@]}"; do _keys+=("${t%%|*}"); done
        run_install "${_keys[@]}" ;;
  *)    if (( ${#KEYS[@]} )); then run_install "${KEYS[@]}"; else interactive; fi ;;
esac
