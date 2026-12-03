#!/usr/bin/env python3
"""Sample the first second after native Space input on the retimed fixture."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import sys
import tempfile
import time

scripts = Path(__file__).resolve().parents[2] / "prototypes/egui/scripts"
sys.path.insert(0, str(scripts))
from bench import X11, launch, terminate, wait_for_picture
from importlib.util import module_from_spec, spec_from_file_location

spec = spec_from_file_location("keyboard", scripts / "verify-package-keyboard.py")
keyboard = module_from_spec(spec)
spec.loader.exec_module(keyboard)


def measure(x11, executable, project, env):
    with tempfile.TemporaryFile() as log:
        process, _ = launch(executable, env, log, [project])
        try:
            window = x11.window(process)
            x11.command("windowsize", window, 1100, 675, check=True)
            initial = wait_for_picture(x11, window, timeout=15)
            assert initial, "No visible preview before Space"
            x11.key(window, "space")
            began = time.monotonic()
            samples = []
            for index in range(25):
                time.sleep(max(0, began + index / 25 - time.monotonic()))
                pixels = x11.pixels(window)
                try:
                    position = keyboard.playhead_time(x11, window)
                except RuntimeError:
                    position = None
                digest = hashlib.sha256(repr(pixels).encode()).hexdigest()[:12]
                samples.append(dict(seconds=time.monotonic()-began, timeline_seconds=position,
                                    picture=digest, changed=pixels != initial))
            return samples
        finally:
            terminate(process)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("fixture", type=Path)
    parser.add_argument("executable", nargs="+", type=Path)
    parser.add_argument("--xdotool", default="xdotool")
    args = parser.parse_args()
    env = dict(os.environ, SPOOLCUT_EGUI_GUI="opengl", SPOOLCUT_EGUI_VIDEO="software",
               SPOOLCUT_EGUI_MUTE="1", LIBGL_ALWAYS_SOFTWARE="1", LP_NUM_THREADS="2")
    x11 = X11(args.xdotool)
    with tempfile.TemporaryDirectory() as directory:
        project = Path(directory) / "retimed.spoolcut.json"
        project.write_text(json.dumps({
            "timeline_fps": {"mode": "manual", "rate": "30/1"},
            "sources": {"sample": str(args.fixture.resolve())},
            "clips": [{"source": "sample", "in_pts": 0, "out_pts": 48000},
                      {"source": "sample", "in_pts": 24000, "out_pts": 96000}],
        }))
        for executable in args.executable:
            print(json.dumps(dict(executable=str(executable),
                                  samples=measure(x11, executable.resolve(), project, env))))


if __name__ == "__main__":
    main()
