#!/usr/bin/env python3
"""Sample native X11 resize, trim and visible playback in the extracted editor."""
import argparse
import ctypes as C
import hashlib
import json
import os
from pathlib import Path
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "prototypes/egui/scripts"))
from bench import X11, launch, terminate, tree_sample, wait_for_picture


def settle(x11, window):
    picture = wait_for_picture(x11, window, timeout=20)
    if picture is None:
        raise RuntimeError("The inspected clip never produced a picture")
    return picture


def read_track(x11, window):
    image = x11.x11.XGetImage(x11.display, window, 10, 564, 630, 48, C.c_ulong(-1), 2)
    if not image:
        raise RuntimeError("Cannot sample the timeline")
    try:
        return tuple(x11.x11.XGetPixel(image, x, y) for x in range(0, 630, 8) for y in (1, 12, 25))
    finally:
        x11.x11.XDestroyImage(image)


def interactions(args, x11, env, directory):
    project = directory / "repeat.spoolcut.json"
    project.write_text(json.dumps({
        "timeline_fps": {"mode": "manual", "rate": "30/1"},
        "sources": {"source": str(args.vfr.resolve())},
        "clips": [{"source": "source", "in_pts": 0, "out_pts": 48000},
                  {"source": "source", "in_pts": 24000, "out_pts": 96000}],
    }))
    with (args.output / "interaction.log").open("w") as log:
        process, _ = launch(args.app.resolve(), env, log, [project])
        try:
            window = x11.window(process)
            x11.command("windowsize", window, 1100, 675, check=True)
            settle(x11, window)
            time.sleep(.35)
            resource_samples = [dict(stage="loaded", rss_pss_kib=tree_sample(process.pid)[1:])]
            resize, trim = [], []
            for width, height in [(1065, 631), (1100, 675)] * 5:
                initial = x11.pixels(window)
                started = time.monotonic()
                x11.command("windowsize", window, width, height, check=True)
                if wait_for_picture(x11, window, initial, timeout=3) is None:
                    raise RuntimeError("Resize left the sampled area unchanged")
                resize.append(dict(size=[width, height], observed_ms=(time.monotonic() - started) * 1000))
                time.sleep(.25)
                if width == 1100:
                    resource_samples.append(dict(stage="restored_size",
                                                 rss_pss_kib=tree_sample(process.pid)[1:]))
            for index in range(5):
                x11.command("mousemove", "--window", window, 12, 579, "mousedown", 1, check=True)
                x11.command("mousemove", "--window", window, 24, 579, check=True)
                time.sleep(.12)
                x11.command("mousemove", "--window", window, 229, 579, check=True)
                time.sleep(.15)
                before = read_track(x11, window)
                started = time.monotonic()
                x11.command("mouseup", 1, check=True)
                while read_track(x11, window) == before:
                    if time.monotonic() - started > 2:
                        raise RuntimeError("Native trim commit did not update the timeline")
                    time.sleep(.01)
                trim.append((time.monotonic() - started) * 1000)
                time.sleep(.25)
                x11.key(window, "ctrl+z")
                time.sleep(.3)
                resource_samples.append(dict(stage="trim_undo", run=index,
                                             rss_pss_kib=tree_sample(process.pid)[1:]))
            return dict(resize=resize, trim_commit_ms=trim,
                        resource_samples=resource_samples)
        finally:
            terminate(process)


def progression(args, x11, env):
    with (args.output / "playback.log").open("w") as log:
        process, _ = launch(args.app.resolve(), env, log, [args.avc.resolve()])
        try:
            window = x11.window(process)
            x11.command("windowsize", window, 1065, 631, check=True)
            initial = settle(x11, window)
            x11.key(window, "space")
            picture = wait_for_picture(x11, window, initial)
            if picture is None:
                raise RuntimeError("Visible playback did not start")
            start = last_change = time.monotonic()
            rows = []
            for index in range(240):
                delay = start + index / 12 - time.monotonic()
                if delay > 0:
                    time.sleep(delay)
                fresh = x11.pixels(window)
                now = time.monotonic()
                changed = fresh != picture
                same_s = now - last_change
                rows.append(dict(seconds=now - start, changed=changed, since_change_s=same_s,
                                 patch=hashlib.sha256(repr(fresh).encode()).hexdigest()[:16]))
                if changed:
                    picture, last_change = fresh, now
            return rows
        finally:
            terminate(process)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for field in ("app", "vfr", "avc", "output"):
        parser.add_argument(field, type=Path)
    parser.add_argument("--xdotool", default="xdotool")
    parser.add_argument("--interaction-only", action="store_true")
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=False)
    env = dict(os.environ, SPOOLCUT_EGUI_GUI="opengl", SPOOLCUT_EGUI_VIDEO="software",
               SPOOLCUT_EGUI_MUTE="1", LIBGL_ALWAYS_SOFTWARE="1", LP_NUM_THREADS="2")
    x11 = X11(args.xdotool)
    if not args.interaction_only:
        rows = progression(args, x11, env)
        (args.output / "visible-playback.json").write_text(json.dumps(rows, indent=2) + "\n")
    with tempfile.TemporaryDirectory() as directory:
        data = interactions(args, x11, env, Path(directory))
    (args.output / "interaction.json").write_text(json.dumps(data, indent=2) + "\n")


if __name__ == "__main__":
    main()
