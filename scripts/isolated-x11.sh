#!/usr/bin/env bash
# Requires Xvfb. Override its path to reuse a local extracted package.
set -euo pipefail
cd "${SPOOLCUT_EGUI_WORK:-$PWD}"
scratch=$(mktemp -d "$PWD/work/x11.XXXXXXXX")
chmod 700 "$scratch"
"${XVFB:-Xvfb}" -displayfd 3 -screen 0 1280x800x24 -nolisten tcp 3>"$scratch/display" >"$scratch/xvfb.log" 2>&1 &
server=$!
trap 'kill "$server" 2>/dev/null || true; wait "$server" 2>/dev/null || true' EXIT
# Xvfb chooses an unused display number; wait for its displayfd handshake.
for (( attempt=0; attempt<100; attempt++ )); do
    test ! -s "$scratch/display" || break
    sleep .1
done
test -s "$scratch/display" || { cat "$scratch/xvfb.log"; exit 1; }
unset WAYLAND_DISPLAY
export DISPLAY=:"$(cat "$scratch/display")"
export XDG_CONFIG_HOME="$scratch/config" XDG_CACHE_HOME="$scratch/cache" XDG_DATA_HOME="$scratch/data"
exec_status=0
"$@" || exec_status=$?
exit "$exec_status"
