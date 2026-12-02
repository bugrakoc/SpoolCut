#!/usr/bin/env python3
"""Sequential, black-box Linux comparison on one existing or isolated X11 display."""
import argparse
import csv
import ctypes as C
import hashlib
import json
import os
from pathlib import Path
import platform
import signal
import subprocess
import time


class X11:
    def __init__(self, tool):
        self.tool = tool
        self.x11 = C.CDLL("libX11.so.6")
        self.x11.XOpenDisplay.argtypes = (C.c_char_p,)
        self.x11.XOpenDisplay.restype = C.c_void_p
        self.x11.XGetImage.argtypes = (
            C.c_void_p, C.c_ulong, C.c_int, C.c_int, C.c_uint, C.c_uint, C.c_ulong, C.c_int,
        )
        self.x11.XGetImage.restype = C.c_void_p
        self.x11.XGetPixel.argtypes = (C.c_void_p, C.c_int, C.c_int)
        self.x11.XGetPixel.restype = C.c_ulong
        self.x11.XDestroyImage.argtypes = (C.c_void_p,)
        self.display = self.x11.XOpenDisplay(None)
        if not self.display:
            raise RuntimeError("An X11 display is required")

    def command(self, *args, **options):
        return subprocess.run(
            [self.tool, *map(str, args)], text=True, capture_output=True, timeout=5, **options,
        )

    def window(self, process, limit=15):
        end = time.monotonic() + limit
        while time.monotonic() < end and process.poll() is None:
            result = self.command("search", "--onlyvisible", "--pid", process.pid)
            if result.returncode == 0:
                for window in result.stdout.splitlines():
                    name = self.command("getwindowname", window).stdout
                    if "SpoolCut" in name:
                        return int(window)
            time.sleep(0.015)
        raise RuntimeError(f"SpoolCut window did not appear, process status {process.poll()}")

    def pixels(self, window):
        # Sample a small fixed patch in the common preview region. Five-point
        # rows avoid relying on a screenshot tool's process startup timing.
        image = self.x11.XGetImage(self.display, window, 380, 100, 460, 250, C.c_ulong(-1), 2)
        if not image:
            raise RuntimeError("Cannot sample the editor window")
        try:
            return tuple(self.x11.XGetPixel(image, x, y) for x in range(20, 460, 37) for y in range(10, 250, 27))
        finally:
            self.x11.XDestroyImage(image)

    def key(self, window, key):
        self.command("windowfocus", window, check=True)
        self.command("key", "--delay", 0, key, check=True)


def proc_data(pid):
    try:
        fields = (Path("/proc") / str(pid) / "stat").read_text().rsplit(")", 1)[1].split()
        return int(fields[1]), int(fields[11]) + int(fields[12]), int(fields[21])
    except (FileNotFoundError, PermissionError, ProcessLookupError):
        return None


def tree_sample(root):
    all_stats = {}
    descendants = {root}
    for path in Path("/proc").iterdir():
        if path.name.isdigit():
            pid = int(path.name)
            record = proc_data(pid)
            if record:
                all_stats[pid] = record
    while True:
        children = {pid for pid, stat in all_stats.items() if stat[0] in descendants}
        if children <= descendants:
            break
        descendants |= children
    ticks = rss = pss = 0
    for pid in descendants & all_stats.keys():
        _, used, pages = all_stats[pid]
        ticks += used
        rss += pages * os.sysconf("SC_PAGE_SIZE") // 1024
        if pss is not None:
            try:
                fields = Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines()
                pss += next(int(line.split()[1]) for line in fields if line.startswith("Pss:"))
            except (OSError, StopIteration):
                pss = None
    return ticks, rss, pss


def wait_for_picture(x, window, still=None, timeout=5.0):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        pixels = x.pixels(window)
        if len(set(pixels)) >= 8 and (still is None or still != pixels):
            return pixels
        time.sleep(0.012)
    return None


def terminate(process):
    if process.poll() is None:
        os.killpg(process.pid, signal.SIGTERM)
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            os.killpg(process.pid, signal.SIGKILL)
            process.wait()


def launch(executable, env, log, args=()):
    start = time.monotonic()
    process = subprocess.Popen(
        [executable, *map(str, args)], stdout=log, stderr=subprocess.STDOUT,
        env=env, start_new_session=True,
    )
    return process, start


def sample_phase(x, window, process, length, name, emit):
    start = last = time.monotonic()
    previous = tree_sample(process.pid)
    previous_image = x.pixels(window)
    while time.monotonic() - start < length:
        time.sleep(max(0.0, min(1.0, length - (time.monotonic() - start))))
        now = time.monotonic()
        sample = tree_sample(process.pid)
        picture = x.pixels(window)
        cpu = 100.0 * (sample[0] - previous[0]) / (now - last) / os.sysconf("SC_CLK_TCK")
        emit(
            phase=name, seconds=round(now - start, 5), cpu_pct_one_core=round(cpu, 4),
            rss_kib=sample[1], pss_kib=sample[2], changed_preview=(picture != previous_image),
        )
        previous, last, previous_image = sample, now, picture


def compare(args):
    x = X11(args.xdotool)
    args.output.mkdir(parents=True, exist_ok=True)
    env = os.environ.copy()
    env.pop("WAYLAND_DISPLAY", None)
    env["QT_QPA_PLATFORM"] = "xcb"
    env["SPOOLCUT_QT_PREVIEW"] = env["SPOOLCUT_SLINT_VIDEO"] = args.renderer
    env["SPOOLCUT_SLINT_GUI"] = "software" if args.renderer == "software" else "opengl"
    env.update(SPOOLCUT_QT_TEST_AUDIO_NULL="1", SPOOLCUT_SLINT_MUTE="1", SLINT_SCALE_FACTOR="1")
    env.pop("APPIMAGE", None)
    env.pop("APPDIR", None)
    revision = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()
    fixture = args.fixture.resolve()
    with fixture.open("rb") as media:
        sha = hashlib.file_digest(media, "sha256").hexdigest()
    candidates = [("qt-0.6.0", args.baseline.resolve(), (1047, 653)),
                  ("slint-v2", args.prototype.resolve(), (1100, 675))]
    if args.slint_v1:
        candidates.insert(1, ("slint-v1", args.slint_v1.resolve(), (1100, 675)))
    target = args.project.resolve() if args.project else fixture
    metadata = {
        "revision": revision, "baseline_revision": "2ac7a1f6f5ed00416d2cc334ffa0a5cf7ec6fbe6",
        "fixture": fixture.name, "fixture_sha256": sha, "platform": platform.platform(),
        "renderer": args.renderer, "display": env.get("DISPLAY"), "decode": "cpu",
        "run_count": args.runs, "play_runs": args.play_runs, "play_seconds": args.play_seconds,
        "candidate": str(args.prototype), "baseline": str(args.baseline),
        "start_condition": "first X11 visible window with the expected PID and title",
        "first_run_cache": "OS caches uncontrolled",
        "slint_v1_revision": "757196c4f4fc5f36b8ac8af3cc886180dc25b220",
        "launchers": {label: str(path) for label, path, _ in candidates},
        "client_sizes": {label: size for label, _, size in candidates},
        "playback_geometry": "771 x 353 preview target, using the V1 matched Qt/Slint client size calibration",
        "audio": "libmpv null output",
        "project": str(target) if args.project else None,
        "playback_check": "sampled differences in a small common preview patch",
    }
    (args.output / "conditions.json").write_text(json.dumps(metadata, indent=2) + "\n", encoding="utf-8")
    rows = []
    for trial in range(max(args.runs + 1, args.play_runs)):
        order = candidates[trial % len(candidates):] + candidates[:trial % len(candidates)]
        for label, executable, size in order:
            def emit(**row):
                rows.append({"candidate": label, "run": trial, **row})

            if trial <= args.runs:
                with (args.output / f"{label}-startup-{trial}.log").open("w") as log:
                    process, start = launch(executable, env, log)
                    try:
                        window = x.window(process)
                        emit(phase="startup", milliseconds=round((time.monotonic() - start) * 1000, 4))
                        if trial == 0:
                            x.command("windowsize", window, *size, check=True)
                            sample_phase(x, window, process, args.idle_seconds, "idle_empty", emit)
                    finally:
                        terminate(process)
            with (args.output / f"{label}-playback-{trial}.log").open("w") as log:
                process, start = launch(executable, env, log, [target])
                try:
                    window = x.window(process)
                    x.command("windowsize", window, *size, check=True)
                    picture = wait_for_picture(x, window, timeout=40.0)
                    if picture is None:
                        raise RuntimeError("No video picture after import")
                    emit(phase="first_preview", milliseconds=round((time.monotonic() - start) * 1000, 4))
                    if trial < args.play_runs:
                        sample_phase(x, window, process, args.idle_seconds, "idle_loaded", emit)
                        x.key(window, "space")
                        if wait_for_picture(x, window, still=picture, timeout=6.0) is None:
                            raise RuntimeError("Space did not start video playback")
                        sample_phase(x, window, process, args.play_seconds, "playback", emit)
                except (RuntimeError, subprocess.SubprocessError) as error:
                    emit(phase="error", detail=str(error))
                finally:
                    terminate(process)
    fields = ("candidate", "run", "phase", "milliseconds", "seconds", "cpu_pct_one_core",
              "rss_kib", "pss_kib", "changed_preview", "detail")
    with (args.output / "measurements.csv").open("w", newline="") as result:
        writer = csv.DictWriter(result, fieldnames=fields)
        writer.writeheader()
        writer.writerows(rows)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--prototype", type=Path, required=True)
    parser.add_argument("--slint-v1", type=Path)
    parser.add_argument("--baseline", type=Path, required=True, help="AppRun from the extracted 0.6.0 release")
    parser.add_argument("--fixture", type=Path, required=True)
    parser.add_argument("--project", type=Path)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--xdotool", default="xdotool")
    parser.add_argument("--renderer", choices=("opengl", "software"), default="software")
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--play-seconds", type=float, default=60)
    parser.add_argument("--play-runs", type=int, default=1)
    parser.add_argument("--idle-seconds", type=float, default=8)
    compare(parser.parse_args())
