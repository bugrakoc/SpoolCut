#!/usr/bin/env python3
"""Sample either editor through a shared 650-second synthetic project."""
import argparse
import csv
import importlib.util
import os
from pathlib import Path
import time

repository = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("paired", repository / "prototypes/slint/scripts/bench.py")
paired = importlib.util.module_from_spec(spec)
spec.loader.exec_module(paired)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("project", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--xdotool", default="xdotool")
    parser.add_argument("--editor", choices=("qt", "slint"), required=True)
    args = parser.parse_args()
    x11 = paired.X11(args.xdotool)
    args.output.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, QT_QPA_PLATFORM="xcb", SPOOLCUT_QT_PREVIEW="software",
               SPOOLCUT_QT_TEST_AUDIO_NULL="1")
    for setting in ("WAYLAND_DISPLAY", "APPIMAGE", "APPDIR"):
        env.pop(setting, None)

    env.update(SPOOLCUT_SLINT_GUI="software", SPOOLCUT_SLINT_VIDEO="software", SPOOLCUT_SLINT_MUTE="1")
    with (args.output / f"{args.editor}-soak.log").open("w") as log, (args.output / f"{args.editor}-soak.csv").open("w", newline="") as raw:
        writer = csv.DictWriter(raw, fieldnames=[
            "phase", "seconds", "cpu_pct_one_core", "rss_kib", "pss_kib", "changed_preview",
        ])
        writer.writeheader()
        process, start = paired.launch(args.executable.resolve(), env, log, [args.project.resolve()])
        try:
            window = x11.window(process)
            x11.command("windowsize", window, 1100, 675, check=True)
            picture = paired.wait_for_picture(x11, window, timeout=60)
            if picture is None:
                raise RuntimeError("No video picture after opening the soak fixture")
            print(f"First sampled picture after {time.monotonic() - start:.3f}s", flush=True)
            x11.key(window, "space")
            if paired.wait_for_picture(x11, window, still=picture, timeout=8) is None:
                raise RuntimeError("Space did not start playback")

            def emit(**row):
                writer.writerow(row)
                raw.flush()

            paired.sample_phase(x11, window, process, 600, "playback", emit)
        finally:
            paired.terminate(process)


if __name__ == "__main__":
    main()
