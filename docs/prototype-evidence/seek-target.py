#!/usr/bin/env python3
"""Time X11 seek response to verified settled target patches."""
import argparse
import ctypes as C
import hashlib
import json
import os
from pathlib import Path
import statistics
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "prototypes/egui/scripts"))
from bench import X11, launch, terminate, wait_for_picture


def measure_zoom(x11, window, size):
    """Time Ctrl+wheel to a changed timeline patch with the mouse stationary."""
    _, height = size
    y = height - 100

    def patch():
        image = x11.x11.XGetImage(x11.display, window, 440, height - 158, 400, 124, C.c_ulong(-1), 2)
        if not image:
            raise RuntimeError("Could not read the timeline pixels")
        try:
            return tuple(x11.x11.XGetPixel(image, x, row)
                         for x in range(0, 400, 11) for row in range(0, 124, 3))
        finally:
            x11.x11.XDestroyImage(image)

    x11.command("mousemove", "--window", window, 640, y, check=True)
    time.sleep(0.7)
    samples = []
    for _ in range(5):
        previous = patch()
        began = time.monotonic()
        x11.command("keydown", "--delay", "0", "ctrl", "click", "--delay", "0", "4",
                    "keyup", "--delay", "0", "ctrl", check=True)
        deadline = began + 2.0
        while patch() == previous:
            if time.monotonic() > deadline:
                return {"error": "Ctrl+wheel did not change the sampled timeline", "partial_ms": samples}
            time.sleep(0.01)
        samples.append(round(1000 * (time.monotonic() - began), 2))
        time.sleep(0.3)
    return {"samples_ms": samples, "median_ms": statistics.median(samples),
            "range_ms": [min(samples), max(samples)]}


def measure(x11, executable, size, project, env, log):
    process, _ = launch(executable, env, log, [project])
    try:
        window = x11.window(process)
        x11.command("windowsize", window, *size, check=True)
        if wait_for_picture(x11, window, timeout=30) is None:
            raise RuntimeError("Project did not display its first frame")
        x11.command("windowfocus", window, check=True)
        def step(key):
            x11.command("key", "--delay", 0, key, check=True)

        start_patch = x11.pixels(window)
        expected = []
        for _ in range(5):
            previous = x11.pixels(window)
            step("Right")
            if wait_for_picture(x11, window, still=previous, timeout=3) is None:
                raise RuntimeError("Could not capture a target on the reference pass")
            time.sleep(0.22)
            expected.append(x11.pixels(window))
        if len(set(expected)) != 5 or start_patch in expected:
            raise RuntimeError("Target patches did not uniquely identify the five keyframes")
        for _ in expected:
            previous = x11.pixels(window)
            step("Left")
            if wait_for_picture(x11, window, still=previous, timeout=3) is None:
                raise RuntimeError("Could not reset the playhead to the earlier keyframe")
            time.sleep(0.12)
        if x11.pixels(window) != start_patch:
            raise RuntimeError("Return seek did not restore the starting frame")
        first_change = []
        target_response = []
        for target in expected:
            previous = x11.pixels(window)
            started = time.monotonic()
            step("Right")
            changed = None
            while True:
                picture = x11.pixels(window)
                elapsed = 1000 * (time.monotonic() - started)
                if picture != previous and changed is None:
                    changed = elapsed
                if picture == target:
                    first_change.append(round(changed, 2))
                    target_response.append(round(elapsed, 2))
                    break
                if elapsed >= 5000:
                    raise RuntimeError("Seek never displayed the settled target patch")
                time.sleep(0.01)
            time.sleep(0.25)
        return {
            "first_change_ms": first_change,
            "verified_target_ms": target_response,
            "target_median_ms": statistics.median(target_response),
            "target_range_ms": [min(target_response), max(target_response)],
            "pointer_zoom": measure_zoom(x11, window, size),
        }
    finally:
        terminate(process)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--slint", type=Path, required=True)
    parser.add_argument("--prototype", type=Path, required=True)
    parser.add_argument("--fixture", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--xdotool", default="xdotool")
    for editor in ("qt", "slint", "egui"):
        parser.add_argument(f"--{editor}-size", nargs=2, type=int, default=(1100, 675))
    args = parser.parse_args()
    env = dict(os.environ, QT_QPA_PLATFORM="xcb", SPOOLCUT_QT_PREVIEW="software",
               SPOOLCUT_QT_TEST_AUDIO_NULL="1", SPOOLCUT_SLINT_GUI="software",
               SPOOLCUT_SLINT_VIDEO="software", SPOOLCUT_SLINT_MUTE="1",
               SPOOLCUT_EGUI_GUI="opengl", SPOOLCUT_EGUI_VIDEO="software",
               SPOOLCUT_EGUI_MUTE="1", LIBGL_ALWAYS_SOFTWARE="1", LP_NUM_THREADS="2")
    env.pop("WAYLAND_DISPLAY", None)
    x11 = X11(args.xdotool)
    fixture = args.fixture.resolve()
    with fixture.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    args.output.mkdir(parents=True, exist_ok=True)
    results = {"fixture": fixture.name, "fixture_sha256": digest,
               "condition": "Paused 65-second project; software video; CPU decoding; null audio",
               "resolution": "10 ms polling; first captured patch identical to that keyframe's settled patch"}
    with tempfile.TemporaryDirectory(dir=args.output) as directory:
        project = Path(directory).resolve() / "seek-test.spoolcut.json"
        project.write_text(json.dumps({
            "timeline_fps": {"mode": "automatic", "rate": "24/1"},
            "sources": {"sample": str(fixture)},
            "clips": [{"source": "sample", "in_pts": 0, "out_pts": 1560000}],
        }), encoding="utf-8")
        for label, executable, size in (
            ("qt", args.baseline, args.qt_size), ("slint", args.slint, args.slint_size),
            ("egui", args.prototype, args.egui_size),
        ):
            with (args.output / f"{label}.log").open("w") as log:
                results[label] = measure(x11, executable.resolve(), size, project, env, log)
    (args.output / "seek.json").write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
