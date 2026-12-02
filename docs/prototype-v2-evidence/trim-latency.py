#!/usr/bin/env python3
"""Compare first-clip trim commit latency on a native Slint X11 window."""
import argparse
import ctypes as C
import json
import os
from pathlib import Path
import statistics
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "prototypes/slint/scripts"))
from bench import X11, launch, terminate, wait_for_picture


def clip_edge(x11, window):
    api = x11.x11
    image = api.XGetImage(x11.display, window, 18, 559, 1064, 1, C.c_ulong(-1), 2)
    if not image:
        raise RuntimeError("Could not read the clip row")
    try:
        # The first clip has a distinct border at both ends. The second
        # clip starts at the first clip's exclusive timeline end.
        border = {0xF2BD65, 0x718DB7}
        return [x for x in range(10, 1064) if api.XGetPixel(image, x, 0) & 0xFFFFFF in border]
    finally:
        api.XDestroyImage(image)


def wait_edge(x11, window, expected, started):
    while time.monotonic() - started < 2:
        if any(abs(x - expected) <= 3 for x in clip_edge(x11, window)):
            return round((time.monotonic() - started) * 1000, 2)
        time.sleep(0.01)
    raise RuntimeError(f"Expected clip boundary near {expected}, read {clip_edge(x11, window)}")


def measure(x11, executable, project):
    env = dict(os.environ, SPOOLCUT_SLINT_GUI="software", SPOOLCUT_SLINT_VIDEO="software",
               SPOOLCUT_SLINT_MUTE="1", SLINT_SCALE_FACTOR="1")
    env.pop("WAYLAND_DISPLAY", None)
    with tempfile.TemporaryFile() as log:
        app, _ = launch(executable.resolve(), env, log, [project])
        try:
            window = x11.window(app)
            x11.command("windowsize", window, 1100, 675, check=True)
            if not wait_for_picture(x11, window, timeout=12):
                raise RuntimeError("No paused fixture picture")
            x11.command("windowfocus", window, check=True)
            result = []
            for _ in range(5):
                wait_edge(x11, window, 532, time.monotonic())
                x11.command("mousemove", "--window", window, 548, 559, "mousedown", 1, check=True)
                x11.command("mousemove", "--window", window, 284, 559, check=True)
                started = time.monotonic()
                x11.command("mouseup", 1, check=True)
                result.append(wait_edge(x11, window, 266, started))
                x11.command("key", "ctrl+z", check=True)
                time.sleep(0.25)
            return {"samples_ms": result, "median_ms": statistics.median(result)}
        finally:
            terminate(app)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("v1", "v2", "fixture"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--xdotool", default="xdotool")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="spoolcut-v2-trim-") as directory:
        project = Path(directory) / "Repeated source.spoolcut.json"
        project.write_text(json.dumps({"timeline_fps": {"mode": "automatic", "rate": "24/1"},
                                       "sources": {"sample": str(args.fixture.resolve())},
                                       "clips": [{"source": "sample", "in_pts": 0, "out_pts": 96000}] * 2}))
        x11 = X11(args.xdotool)
        print(json.dumps({"v1": measure(x11, args.v1, project), "v2": measure(x11, args.v2, project)}, indent=2))
