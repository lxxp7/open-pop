#!/usr/bin/env bash
# Instant toggle of the application organizer (applet mode).
# If a resident instance is already running, send it Activate over D-Bus
# (near instant, no process start) -> it shows / hides.
# Otherwise, start it resident (it stays in memory for the next times).

ID=com.github.cosmicapporganizer.rs.Applet
OBJ=/com/github/cosmicapporganizer/rs/Applet
HERE="$(dirname "$(readlink -f "$0")")"
BIN="$HERE/cosmic-app-organizer"

if gdbus call --session --dest "$ID" --object-path "$OBJ" \
      --method org.freedesktop.Application.Activate "@a{sv} {}" >/dev/null 2>&1; then
    exit 0
fi

# gtk4-layer-shell possibly built into ~/.local (binary built with
# `--features layer-shell`, see README): expose it to the dynamic loader so
# the app becomes an overlay surface, out of the taskbar / Alt-Tab.
for d in "$HOME/.local/lib" "$HOME/.local/lib/x86_64-linux-gnu"; do
    if [ -e "$d/libgtk4-layer-shell.so" ]; then
        export LD_LIBRARY_PATH="$d${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
    fi
done

[ -x "$BIN" ] || BIN=cosmic-app-organizer   # fallback: binary on the PATH
exec env ORGANIZER_APPLET=1 "$BIN"
