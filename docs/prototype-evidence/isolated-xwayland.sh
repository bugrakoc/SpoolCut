#!/usr/bin/env bash
# Launch a test command inside an isolated KWin Xwayland session.
set -euo pipefail
root="$PWD/work"
scratch=$(mktemp -d "$root/xwayland.XXXXXXXX")
chmod 700 "$scratch"
export XDG_RUNTIME_DIR="$scratch"
export XDG_CACHE_HOME="$scratch/cache" XDG_CONFIG_HOME="$scratch/config" XDG_DATA_HOME="$scratch/data"
unset DISPLAY WAYLAND_DISPLAY XAUTHORITY
export SPOOLCUT_XWAYLAND_LOG="$scratch/graphics.txt"
launcher="$scratch/session.sh"
python3 - "$launcher" "$@" <<'PY'
from pathlib import Path
import shlex
import sys
path = Path(sys.argv[1])
command = shlex.join(sys.argv[2:])
path.write_text(
    '#!/bin/bash\nset -eu\n'
    'test -n "${DISPLAY:-}"\n'
    'glxinfo -B > "$SPOOLCUT_XWAYLAND_LOG"\n'
    'cat "$SPOOLCUT_XWAYLAND_LOG"\n'
    'if ! grep -q "Accelerated: yes" "$SPOOLCUT_XWAYLAND_LOG"; then\n'
    '    echo "The isolated Xwayland context did not expose an accelerated GPU"\n'
    '    exit 77\n'
    'fi\n'
    f'exec {command}\n',
    encoding="utf-8",
)
path.chmod(0o700)
PY
kwin_wayland --virtual --xwayland --socket spoolcut-xwayland --width 1280 --height 800 \
    --no-lockscreen --no-global-shortcuts --no-kactivities --exit-with-session "$launcher"
