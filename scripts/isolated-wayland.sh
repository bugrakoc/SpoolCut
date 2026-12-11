#!/usr/bin/env bash
# Start a private KWin virtual output with no connection to the user's display.
set -euo pipefail
cd "${SPOOLCUT_EGUI_WORK:-$PWD}"
scratch=$(mktemp -d "$PWD/work/wayland.XXXXXXXX")
chmod 700 "$scratch"
export XDG_RUNTIME_DIR="$scratch" XDG_CONFIG_HOME="$scratch/config"
export XDG_CACHE_HOME="$scratch/cache" XDG_DATA_HOME="$scratch/data"
unset DISPLAY WAYLAND_DISPLAY
kwin_wayland --virtual --socket spoolcut-wayland --width 1280 --height 800 \
    --no-lockscreen --no-global-shortcuts --no-kactivities >"$scratch/kwin.log" 2>&1 &
server=$!
trap 'kill "$server" 2>/dev/null || true; wait "$server" 2>/dev/null || true' EXIT
# Wait for the private socket before running the client; never fall back
# to the existing desktop if the compositor fails to start.
for (( attempt=0; attempt<100; attempt++ )); do
    test ! -S "$scratch/spoolcut-wayland" || break
    sleep .1
done
test -S "$scratch/spoolcut-wayland" || { cat "$scratch/kwin.log"; exit 1; }
export WAYLAND_DISPLAY=spoolcut-wayland
"$@"
