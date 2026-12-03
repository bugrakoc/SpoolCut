#!/usr/bin/env python3
"""Sequential X11 playback of the shared project, with sampled image/resource evidence."""
import argparse
import csv
import json
import os
from pathlib import Path
import statistics
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "prototypes/egui/scripts"))
from bench import X11, launch, sample_phase, terminate, wait_for_picture


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("app", type=Path)
    parser.add_argument("project", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--seconds", type=float, default=600)
    parser.add_argument("--xdotool", default="xdotool")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=False)
    x11 = X11(args.xdotool)
    env = dict(os.environ, SPOOLCUT_EGUI_GUI="opengl", SPOOLCUT_EGUI_VIDEO="software",
               SPOOLCUT_EGUI_MUTE="1", LIBGL_ALWAYS_SOFTWARE="1", LP_NUM_THREADS="2")
    fields = ("phase", "seconds", "cpu_pct_one_core", "rss_kib", "pss_kib", "changed_preview")
    rows = []
    with (args.out / "app.log").open("w") as log, (args.out / "soak.csv").open("w") as out:
        writer = csv.DictWriter(out, fieldnames=fields)
        writer.writeheader()
        def emit(**row):
            rows.append(row)
            writer.writerow(row)
            out.flush()

        process, start = launch(args.app.resolve(), env, log, [args.project.resolve()])
        try:
            window = x11.window(process)
            x11.command("windowsize", window, 1065, 631, check=True)
            pixels = wait_for_picture(x11, window, timeout=40)
            if pixels is None:
                raise RuntimeError("No loaded project picture")
            picture_ms = (time.monotonic() - start) * 1000
            bounds = x11.video_bounds(window, 1065, 631)
            sample_phase(x11, window, process, 5, "idle_loaded", emit)
            x11.key(window, "space")
            if wait_for_picture(x11, window, pixels) is None:
                raise RuntimeError("Playback did not start")
            sample_phase(x11, window, process, args.seconds, "playback", emit)
            x11.key(window, "space")
            sample_phase(x11, window, process, 5, "idle_after", emit)
        finally:
            terminate(process)
    summary = {"executable": str(args.app), "project": args.project.name,
               "picture_ms": picture_ms, "picture_bounds": bounds, "seconds": args.seconds}
    for phase in ("idle_loaded", "playback", "idle_after"):
        samples = [row for row in rows if row["phase"] == phase]
        summary[phase] = dict(samples=len(samples),
                              changed=sum(row["changed_preview"] for row in samples),
                              median_cpu=statistics.median(row["cpu_pct_one_core"] for row in samples),
                              median_pss_kib=statistics.median(row["pss_kib"] for row in samples),
                              peak_rss_kib=max(row["rss_kib"] for row in samples))
    (args.out / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")


if __name__ == "__main__":
    main()
