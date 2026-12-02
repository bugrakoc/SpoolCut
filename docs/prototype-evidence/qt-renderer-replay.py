#!/usr/bin/env python3
"""Measure the released Qt libmpv renderer after programmatic unpause."""
import argparse
import json
import os
from pathlib import Path
import re
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "prototypes/egui/scripts"))
from bench import X11, launch, terminate


def replay(args):
    x11 = X11(args.xdotool) if args.backend == "xcb" else None
    env = dict(os.environ, QT_QPA_PLATFORM=args.backend, SPOOLCUT_QT_PREVIEW="opengl",
               SPOOLCUT_QT_TEST_AUDIO_NULL="1", SPOOLCUT_QT_COUNTER_AUTOPLAY="1",
               LD_PRELOAD=str(args.observer.resolve()))
    if x11:
        env.pop("WAYLAND_DISPLAY", None)
    env.pop("LIBGL_ALWAYS_SOFTWARE", None)
    env.pop("GALLIUM_DRIVER", None)
    args.output.mkdir(parents=True, exist_ok=True)
    raw = args.output / "qt-replay.log"
    with raw.open("w") as log:
        arguments = ["-qwindowgeometry", "1047x653", args.fixture.resolve()]
        process, _ = launch(args.baseline.resolve(), env, log, arguments)
        try:
            if x11:
                window = x11.window(process)
                x11.command("windowsize", window, 1047, 653, check=True)
            deadline = time.monotonic() + 15.0
            start = None
            while start is None and process.poll() is None:
                match = re.search(r"qt_counter_start monotonic=([\d.]+)", raw.read_text(errors="replace"))
                if match:
                    start = float(match.group(1))
                elif time.monotonic() > deadline:
                    raise RuntimeError("Unexpected Qt preview startup timeout")
                else:
                    time.sleep(0.025)
            if start is None:
                raise RuntimeError("Qt exited before playback")
            time.sleep(max(0.0, start + 9.03 - time.monotonic()))
        finally:
            terminate(process)
    data = []
    for line in raw.read_text(errors="replace").splitlines():
        if line.startswith("qt_mpv_sample"):
            row = dict(re.findall(r"(\w+)=([\w.\-+]+)", line))
            if start <= float(row["monotonic"]) <= start + 9.03:
                data.append(row)
    if len(data) < 10 or float(data[-1]["position"]) < 7.0:
        raise RuntimeError("Qt did not present enough of the timed playback window")
    report = {
        "duration_seconds": 9,
        "backend": args.backend,
        "num_counter_samples": len(data),
        "last_source_position_s": float(data[-1]["position"]),
        "presentation_drop_count": max(int(row["video_drop"]) for row in data),
        "decoder_drop_count": max(int(row["decoder_drop"]) for row in data),
        "max_abs_avsync_seconds": max(abs(float(row["avsync"])) for row in data
                                      if float(row["avsync"]) != -1),
        "viewports": sorted({row["viewport"] for row in data}),
        "startup": "programmatic unpause through the existing libmpv session",
    }
    (args.output / "qt-replay.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("baseline", "observer", "fixture", "output"):
        parser.add_argument(f"--{key}", type=Path, required=True)
    parser.add_argument("--xdotool", default="xdotool")
    parser.add_argument("--backend", choices=("xcb", "wayland"), default="xcb")
    replay(parser.parse_args())
