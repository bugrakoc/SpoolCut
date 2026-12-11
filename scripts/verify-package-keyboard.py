#!/usr/bin/env python3
"""Exercise native X11 keyboard delivery and VFR playback in the AppImage."""

import argparse
import ctypes as C
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

from bench import X11, launch, terminate, wait_for_picture


def playhead_time(x11, window):
    # The fitted 4-second project fills the ruler of the 1100 x 675 client.
    track_left, track_width = 8, 1084
    screenshot = x11.x11.XGetImage(x11.display, window, 0, 539, 1100, 1, C.c_ulong(-1), 2)
    if not screenshot:
        raise RuntimeError("Cannot read the timeline playhead")
    try:
        # The solid red cap is clipped at the left edge at timeline zero.
        points = [x for x in range(1100)
                  if x11.x11.XGetPixel(screenshot, x, 0) & 0xffffff == 0xf5866f]
        if len(points) >= 3 and points[-1] - points[0] < 12:
            return 4 * ((points[0] + points[-1]) / 2 - track_left) / track_width
    finally:
        x11.x11.XDestroyImage(screenshot)
    raise RuntimeError("Timeline playhead is not visible")


def check(app, fixture, scratch, xdotool):
    # Keyboard support depends on the dynamically loaded XKB companion as
    # well as its core library; check the relocated package before UI input.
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
    env = dict(os.environ, SPOOLCUT_EGUI_GUI="opengl", SPOOLCUT_EGUI_VIDEO="software",
               SPOOLCUT_EGUI_MUTE="1", LIBGL_ALWAYS_SOFTWARE="1")
    env.pop("WAYLAND_DISPLAY", None)
    x11 = X11(xdotool)
    with tempfile.TemporaryFile() as log:
        process, _ = launch(app / "AppRun", env, log, [project])
        try:
            window = x11.window(process)
            x11.command("windowsize", window, 1100, 675, check=True)
            prior = wait_for_picture(x11, window, timeout=8)
            if prior is None:
                raise RuntimeError("Timed out displaying the retimed VFR project")
            if playhead_time(x11, window) > 0.01:
                raise RuntimeError("Project did not open paused at the start")
            x11.key(window, "space")
            started = time.monotonic()
            samples = []
            # The join is at 1.6 s. At 1.2 s and 2.0 s the two instances
            # display the same source frame. Use distinct source times.
            for target in (0.55, 1.10, 2.48, 2.96, 3.55):
                time.sleep(max(0.0, started + target - time.monotonic()))
                if process.poll() is not None:
                    raise RuntimeError(f"Packaged editor exited after Space: {process.returncode}")
                position = playhead_time(x11, window)
                frame = x11.pixels(window)
                sample = {"elapsed_seconds": round(time.monotonic() - started, 3),
                          "timeline_seconds": round(position, 3), "changed_preview": frame != prior}
                previous = samples[-1] if samples else None
                samples.append(sample)
                before_join = target < 1.6
                if (position < 1.6) != before_join or frame == prior:
                    raise RuntimeError(f"Retimed preview did not reach its expected clip: {samples}")
                if previous is None and abs(position - sample["elapsed_seconds"]) > 0.2:
                    raise RuntimeError(f"Space did not advance playback promptly: {samples}")
                if previous and (previous["timeline_seconds"] < 1.6) == before_join:
                    media_elapsed = position - previous["timeline_seconds"]
                    wall_elapsed = sample["elapsed_seconds"] - previous["elapsed_seconds"]
                    if abs(media_elapsed - wall_elapsed) > 0.17:
                        raise RuntimeError(f"Rate changed within an edited clip: {samples}")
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
