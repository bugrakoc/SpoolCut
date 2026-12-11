#!/usr/bin/env python3
"""Measure the extracted editor on isolated X11. Units are seconds and KiB."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import time

from bench import X11, launch, sample_phase, terminate, wait_for_picture


def memory(pid):
    """Attribute file mappings by path. Private anonymous pages have no owner label."""
    groups = {}
    mapping = None
    for line in Path(f"/proc/{pid}/smaps").read_text().splitlines():
        if re.match(r"^[0-9a-f]+-[0-9a-f]+ ", line):
            fields = line.split(maxsplit=5)
            path = fields[5] if len(fields) == 6 else ""
            name = Path(path).name.lower()
            if not path or path.startswith("["):
                group = "anonymous_or_special"
            elif "llvm" in name:
                group = "llvm_file"
            elif "/dri/" in path or "gallium" in name or re.match(r"lib(gl|egl|gbm|drm)", name):
                group = "graphics_file"
            elif re.match(r"lib(mpv|av|sw|zimg|placebo)", name):
                group = "media_file"
            elif "spoolcut-desktop" in name:
                group = "editor_file"
            else:
                group = "other_file"
            mapping = groups.setdefault(group, {})
        elif mapping is not None and line.startswith(
            ("Size:", "Rss:", "Pss:", "Private_Clean:", "Private_Dirty:", "Swap:")
        ):
            field, size, _ = line.split()
            mapping[field[:-1]] = mapping.get(field[:-1], 0) + int(size)
    return groups


# Reuse the black-box X11 harness for repeated warm-process measurements.
def warm(config, x, env, runs):
    for run in range(config.runs):
        with (config.output / f"run-{run}.log").open("w") as log:
            process, start = launch(config.executable, env, log)
            record = {"run": run, "samples": []}
            runs.append(record)
            try:
                window = x.window(process)
                record["window_s"] = time.monotonic() - start
                x.command("windowsize", window, 1065, 631, check=True)
                if run == 0:
                    time.sleep(1)
                    record["empty_memory_kib"] = memory(process.pid)
                    sample_phase(x, window, process, 3, "idle_empty",
                                 lambda **sample: record["samples"].append(sample))
            finally:
                terminate(process)

        with (config.output / f"media-{run}.log").open("w") as log:
            process, start = launch(config.executable, env, log, [config.fixture])
            try:
                window = x.window(process)
                record["media_window_s"] = time.monotonic() - start
                x.command("windowsize", window, 1065, 631, check=True)
                pixels = wait_for_picture(x, window, timeout=40)
                if pixels is None:
                    raise RuntimeError("No first preview picture")
                record["picture_s"] = time.monotonic() - start
                record["picture_bounds"] = x.video_bounds(window, 1065, 631)
                if run < config.playback_runs:
                    time.sleep(1)
                    record["loaded_memory_kib"] = memory(process.pid)
                    def emit(**sample):
                        record["samples"].append(sample)
                    sample_phase(x, window, process, 3, "idle_loaded", emit)
                    x.key(window, "space")
                    if wait_for_picture(x, window, still=pixels) is None:
                        raise RuntimeError("Playback did not change the preview")
                    time.sleep(1)
                    record["playing_memory_kib"] = memory(process.pid)
                    sample_phase(x, window, process, config.seconds, "playback", emit)
                    x.key(window, "space")
                    sample_phase(x, window, process, 3, "idle_after", emit)
                    record["paused_memory_kib"] = memory(process.pid)
            finally:
                terminate(process)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("fixture", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--xdotool", default="xdotool")
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--playback-runs", type=int, default=2)
    parser.add_argument("--seconds", type=float, default=12)
    args = parser.parse_args()
    args.executable = args.executable.resolve()
    args.fixture = args.fixture.resolve()
    args.output.mkdir(parents=True, exist_ok=False)
    env = dict(os.environ, SPOOLCUT_EGUI_GUI="opengl", SPOOLCUT_EGUI_VIDEO="software",
               SPOOLCUT_EGUI_MUTE="1", LIBGL_ALWAYS_SOFTWARE="1", LP_NUM_THREADS="2")
    with args.fixture.open("rb") as data:
        sha256 = hashlib.file_digest(data, "sha256").hexdigest()
    runs = []
    try:
        warm(args, X11(args.xdotool), env, runs)
    finally:
        (args.output / "profile.json").write_text(
            json.dumps(dict(executable=str(args.executable), fixture=args.fixture.name, sha256=sha256,
                            client=[1065, 631], display=env.get("DISPLAY"),
                            git_head=subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip(),
                            runs=runs), indent=2) + "\n", encoding="utf-8"
        )


if __name__ == "__main__":
    main()
