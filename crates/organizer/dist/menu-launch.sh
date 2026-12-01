#!/usr/bin/env bash
# System menu of the organizer: target of Super+Space.
# Opens, then quits with its window (zero idle cost). If Super+Space is
# pressed while the menu is already open, GApplication forwards the activation
# to the existing instance, which closes (toggle): nothing to do here.

HERE="$(dirname "$(readlink -f "$0")")"
BIN="$HERE/cosmic-app-organizer"

# gtk4-layer-shell possibly built into ~/.local (binary built with
# `--features layer-shell`): expose it to the dynamic loader so the menu
# becomes a centered overlay surface, out of the taskbar / Alt-Tab.
#
# This setting only concerns the menu: the original value is stored in
# ORGANIZER_MENU_LD_RESTORE ("unset" or "set:<value>") so the menu hands it
# back to the applications it launches (otherwise they would load our
# libgtk4-layer-shell too).
if [ "${LD_LIBRARY_PATH+set}" = set ]; then
    ld_was="set:$LD_LIBRARY_PATH"
else
    ld_was="unset"
fi
for d in "$HOME/.local/lib" "$HOME/.local/lib/x86_64-linux-gnu"; do
    if [ -e "$d/libgtk4-layer-shell.so" ]; then
        export LD_LIBRARY_PATH="$d${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
        export ORGANIZER_MENU_LD_RESTORE="$ld_was"
    fi
done

[ -x "$BIN" ] || BIN=cosmic-app-organizer   # fallback: binary on the PATH

# Not found anywhere: say why Super+Space does nothing, instead of a silent
# "exit 127" (stderr + desktop notification if available).
if ! command -v "$BIN" >/dev/null 2>&1; then
    msg="cosmic-app-organizer binary not found (neither in $HERE nor on the PATH). Reinstall with dist/install.sh --menu."
    echo "menu-launch.sh: $msg" >&2
    if command -v notify-send >/dev/null 2>&1; then
        notify-send -a "System menu" -u normal "System menu unavailable" "$msg" || true
    fi
    exit 127
fi
exec "$BIN" --menu
