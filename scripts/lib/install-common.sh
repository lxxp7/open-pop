#!/usr/bin/env bash
# Shared helpers for the crates/*/dist/install.sh scripts. Sourced, never executed.
# Expects DIST_DIR (the sourcing script's own folder) to be set by the caller.
#
# Provides: CRATE_DIR, REPO_DIR, POP_TOOLS_HOME (validated), arch,
# say, warn, die, q, tool_version.

CRATE_DIR="$(cd "$DIST_DIR/.." && pwd)"
REPO_DIR="$(cd "$CRATE_DIR/../.." && pwd)"

# Single layout: ~/pop-tools/apps/<tool key> (base: $POP_TOOLS_HOME).
POP_TOOLS_HOME="${POP_TOOLS_HOME:-$HOME/pop-tools}"
case "$POP_TOOLS_HOME" in
  /?*) ;;
  *) echo "!! POP_TOOLS_HOME must be an absolute path: $POP_TOOLS_HOME" >&2; exit 1 ;;
esac

arch="$(uname -m)"

say()  { printf '==> %s\n' "$*"; }
warn() { printf '!! %s\n' "$*" >&2; }
die()  { warn "$*"; exit 1; }
# Value of an Exec=/ExecStart= field: quoted if the path has spaces.
q()    { case "$1" in *[[:space:]]*) printf '"%s"' "$1" ;; *) printf '%s' "$1" ;; esac; }

# Version for the VERSION marker: first `version = "x.y.z"` line of the [package]
# section of the crate's Cargo.toml (ignores `version.workspace = true`). Falls back to
# `<bin> --version` ($1) when installing from a lone binary, without a source tree.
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
