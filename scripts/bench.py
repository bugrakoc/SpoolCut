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
import statistics
import subprocess
import time


# Black-box input and framebuffer observations avoid relying on editor
# internals when comparing the separate implementations.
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

    def video_bounds(self, window, width, height):
        # Approximate the colored 16:9 image on the first testsrc2 frame.
        # The black letterbox and neutral desktop chrome are excluded.
        left, top = 300, 80
        bottom = min(height - 120, 590)
        image = self.x11.XGetImage(
            self.display, window, left, top, width - left, bottom - top, C.c_ulong(-1), 2,
        )
        if not image:
            return ()
        try:
            counts_x, counts_y = {}, {}
            for y in range(0, bottom - top, 4):
                for x in range(0, width - left, 4):
                    pixel = self.x11.XGetPixel(image, x, y)
                    r, g, b = (pixel >> 16) & 255, (pixel >> 8) & 255, pixel & 255
                    if max(r, g, b) - min(r, g, b) >= 70:
                        counts_x[x] = counts_x.get(x, 0) + 1
                        counts_y[y] = counts_y.get(y, 0) + 1
            xs = [x for x, n in counts_x.items() if n >= 6]
            ys = [y for y, n in counts_y.items() if n >= 12]
            return (left + min(xs), top + min(ys), max(xs) - min(xs) + 4, max(ys) - min(ys) + 4) if xs and ys else ()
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


# Include descendants so decoder/helper process resource use is counted.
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


# A visible pixel sample is a readiness proxy, not proof of exact PTS.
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
    env["SPOOLCUT_QT_PREVIEW"] = env["SPOOLCUT_SLINT_VIDEO"] = env["SPOOLCUT_EGUI_VIDEO"] = args.renderer
    env["SPOOLCUT_SLINT_GUI"] = "software" if args.renderer == "software" else "opengl"
    env["SPOOLCUT_EGUI_GUI"] = "opengl"  # root process owns the window under test
    env.update(SPOOLCUT_QT_TEST_AUDIO_NULL="1", SPOOLCUT_SLINT_MUTE="1", SPOOLCUT_EGUI_MUTE="1")
    env.update(LIBGL_ALWAYS_SOFTWARE="1", LP_NUM_THREADS=str(args.mesa_threads))
    env.pop("APPIMAGE", None)
    env.pop("APPDIR", None)
    revision = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()
    fixture = args.fixture.resolve()
    with fixture.open("rb") as media:
        sha = hashlib.file_digest(media, "sha256").hexdigest()
    metadata = {
        "revision": revision, "baseline_revision": "2ac7a1f6f5ed00416d2cc334ffa0a5cf7ec6fbe6",
        "fixture": fixture.name, "fixture_sha256": sha, "platform": platform.platform(),
        "renderer": args.renderer, "display": env.get("DISPLAY"), "decode": "cpu",
        "run_count": args.runs, "play_seconds": args.play_seconds,
        "candidate": str(args.prototype), "baseline": str(args.baseline),
        "slint": str(args.slint), "slint_revision": "757196c4f4fc5f36b8ac8af3cc886180dc25b220",
        "audio": "null output for all three candidates", "mesa_threads": args.mesa_threads,
        "start_condition": "first X11 visible window with the expected PID and title",
        "first_run_cache": "OS caches uncontrolled",
        "client_sizes": {"qt": args.qt_size, "slint": args.slint_size, "egui": args.egui_size},
        "playback_check": "sampled differences in a small common preview patch",
    }
    (args.output / "conditions.json").write_text(json.dumps(metadata, indent=2) + "\n", encoding="utf-8")
    rows = []
    candidates = (
        ("qt-0.6.0", args.baseline.resolve(), args.qt_size),
        ("rust-slint", args.slint.resolve(), args.slint_size),
        ("rust-egui", args.prototype.resolve(), args.egui_size),
    )
    for label, executable, size in candidates:
        for run in range(args.runs + 1 if args.runs else 0):
            with (args.output / f"{label}-startup-{run}.log").open("w") as log:
                process, start = launch(executable, env, log)
                try:
                    x.window(process)
                    rows.append({"candidate": label, "run": run, "phase": "startup",
                                 "milliseconds": round((time.monotonic() - start) * 1000, 4)})
                finally:
                    terminate(process)
        with (args.output / f"{label}-playback.log").open("w") as log:
            target = args.project.resolve() if args.project else fixture
            playback_env = env.copy()
            if label == "qt-0.6.0" and args.qt_telemetry:
                playback_env["LD_PRELOAD"] = str(args.qt_telemetry.resolve())
            process, start = launch(executable, playback_env, log, [target])

            def emit(**row):
                rows.append({"candidate": label, "run": 0, **row})

            try:
                window = x.window(process)
                x.command("windowsize", window, *size, check=True)
                picture = wait_for_picture(x, window, timeout=40.0)
                if picture is None:
                    raise RuntimeError("No video picture after import")
                emit(phase="first_preview", milliseconds=round((time.monotonic() - start) * 1000, 4))
                emit(phase="video_bounds", detail=" ".join(map(str, x.video_bounds(window, *size))))
                sample_phase(x, window, process, args.idle_seconds, "idle_loaded", emit)
                x.key(window, "space")
                if wait_for_picture(x, window, still=picture, timeout=6.0) is None:
                    raise RuntimeError("Space did not start video playback")
                sample_phase(x, window, process, args.play_seconds, "playback", emit)
            except (RuntimeError, subprocess.SubprocessError) as error:
                emit(phase="error", detail=str(error))
            finally:
                terminate(process)
    summary = {}
    for label, _, _ in candidates:
        phases = {}
        for phase in ("startup", "first_preview", "idle_loaded", "playback"):
            data = [row for row in rows if row["candidate"] == label and row["phase"] == phase]
            measures = {}
            for metric in ("milliseconds", "cpu_pct_one_core", "rss_kib", "pss_kib"):
                values = [row[metric] for row in data if row.get(metric) is not None]
                if phase == "startup" and values:
                    measures["first_observed_ms"] = values.pop(0)
                if values:
                    measures[metric] = {"median": statistics.median(values), "range": [min(values), max(values)]}
            if phase == "playback":
                measures["changed_preview"] = sum(row.get("changed_preview", False) for row in data)
                measures["samples"] = len(data)
            phases[phase] = measures
        summary[label] = phases
    (args.output / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    fields = ("candidate", "run", "phase", "milliseconds", "seconds", "cpu_pct_one_core",
              "rss_kib", "pss_kib", "changed_preview", "detail")
    with (args.output / "measurements.csv").open("w", newline="") as result:
        writer = csv.DictWriter(result, fieldnames=fields)
        writer.writeheader()
        writer.writerows(rows)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--prototype", type=Path, required=True, help="egui editor launcher")
    parser.add_argument("--slint", type=Path, required=True, help="exact Slint distribution AppRun")
    parser.add_argument("--project", type=Path, help="open a shared project instead of the bare fixture")
    parser.add_argument("--qt-telemetry", type=Path, help="optional Qt-only libmpv counter interposer")
    for editor in ("qt", "slint", "egui"):
        parser.add_argument(f"--{editor}-size", nargs=2, type=int, default=(1100, 675),
                            metavar=("WIDTH", "HEIGHT"))
    parser.add_argument("--mesa-threads", type=int, default=2)
    parser.add_argument("--baseline", type=Path, required=True, help="AppRun from the extracted 0.6.0 release")
    parser.add_argument("--fixture", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--xdotool", default="xdotool")
    parser.add_argument("--renderer", choices=("opengl", "software"), default="software")
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--play-seconds", type=float, default=60)
    parser.add_argument("--idle-seconds", type=float, default=8)
    compare(parser.parse_args())
