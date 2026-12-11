#!/usr/bin/env python3
"""Measure native Right-key response to a changed preview sample on X11."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import statistics
import tempfile
import time

from bench import X11, launch, terminate, wait_for_picture


def measure(x11, executable, size, project, env, log):
    process, _ = launch(executable, env, log, [project])
    try:
        window = x11.window(process)
        x11.command("windowsize", window, *size, check=True)
        if wait_for_picture(x11, window, timeout=30) is None:
            raise RuntimeError("Project did not display its first frame")
        x11.command("windowfocus", window, check=True)
        # Measure elapsed time to a changed composed sample after native key
        # delivery, rather than timing the internal seek command itself.
        samples = []
        for _ in range(5):
            time.sleep(0.35)
            previous = x11.pixels(window)
            started = time.monotonic()
            x11.command("key", "--delay", 0, "Right", check=True)
            while x11.pixels(window) == previous:
                if time.monotonic() - started >= 5:
                    raise RuntimeError("Right key did not change the sampled preview")
                time.sleep(0.01)
            samples.append(round(1000 * (time.monotonic() - started), 2))
        return {"samples_ms": samples, "median_ms": statistics.median(samples),
                "range_ms": [min(samples), max(samples)]}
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
               "resolution": "10 ms polling, X11 key delivery and pixel sampling included"}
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
