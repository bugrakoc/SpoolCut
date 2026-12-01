#!/usr/bin/env python3
"""Exercise native X11 keyboard delivery and VFR playback in the AppImage."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

from bench import X11, launch, terminate, wait_for_picture


def check(app, fixture, scratch, xdotool):
    required = ("libxkbcommon.so.0", "libxkbcommon-x11.so.0", "libxcb-xkb.so.1")
    for library in required:
        if not (app / "lib" / library).is_file():
            raise RuntimeError(f"Missing packaged keyboard library: {library}")

    project = scratch / "VFR keyboard test.spoolcut.json"
    project.write_text(json.dumps({
        "timeline_fps": {"mode": "manual", "rate": "30/1"},
        "sources": {"sample": str(fixture)},
        "clips": [
            {"source": "sample", "in_pts": 0, "out_pts": 48000},
            {"source": "sample", "in_pts": 24000, "out_pts": 96000},
        ],
    }), encoding="utf-8")
    env = dict(os.environ, SPOOLCUT_SLINT_GUI="software", SPOOLCUT_SLINT_VIDEO="software",
               SPOOLCUT_SLINT_MUTE="1")
    env.pop("WAYLAND_DISPLAY", None)
    x11 = X11(xdotool)
    with tempfile.TemporaryFile() as log:
        process, _ = launch(app / "AppRun", env, log, [project])
        try:
            window = x11.window(process)
            prior = wait_for_picture(x11, window, timeout=8)
            if prior is None:
                raise RuntimeError("Timed out displaying the retimed VFR project")
            x11.key(window, "space")
            started = time.monotonic()
            samples = []
            # The join is at 1.6 seconds. Keep sampling the second instance.
            for target in (0.55, 1.2, 2.0, 2.7, 3.35):
                time.sleep(max(0.0, started + target - time.monotonic()))
                if process.poll() is not None:
                    raise RuntimeError(f"Packaged editor exited after Space: {process.returncode}")
                frame = x11.pixels(window)
                if frame == prior:
                    raise RuntimeError(f"Preview failed to advance by {target} seconds")
                samples.append({"elapsed_seconds": round(time.monotonic() - started, 3), "changed_preview": True})
                prior = frame
            print(json.dumps({"event": "packaged_x11_keyboard_and_vfr_passed", "samples": samples}))
        except Exception:
            log.seek(0)
            print(log.read().decode(errors="replace")[-4096:])
            raise
        finally:
            terminate(process)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("appimage_or_appdir", type=Path)
    parser.add_argument("fixtures", type=Path)
    parser.add_argument("--xdotool", default="xdotool")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="spoolcut-x11-keyboard-") as directory:
        scratch = Path(directory)
        app = args.appimage_or_appdir.resolve()
        if app.is_file():
            subprocess.run([app, "--appimage-extract"], cwd=scratch, stdout=subprocess.DEVNULL, check=True)
            app = scratch / "squashfs-root"
        check(app, args.fixtures.resolve() / "vfr-avc.mp4", scratch, args.xdotool)


if __name__ == "__main__":
    main()
