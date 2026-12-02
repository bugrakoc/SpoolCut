#!/usr/bin/env python3
"""Sample numbered video and an independent timeline clock on a native X11 window."""

import argparse
import ctypes as C
import hashlib
import json
import os
from pathlib import Path
import tempfile
import time

from bench import X11, launch, terminate, wait_for_picture


def row(x11, window, left, top, width):
    api = x11.x11
    image = api.XGetImage(x11.display, window, left, top, width, 1, C.c_ulong(-1), 2)
    if not image:
        raise RuntimeError("Could not sample window pixels")
    try:
        return [api.XGetPixel(image, x, 0) & 0xffffff for x in range(width)]
    finally:
        api.XDestroyImage(image)


def sample(x11, window, width, height):
    # Slint's default retained panel geometry, with scale forced to 1.
    preview_left, preview_top = 319, 58
    preview_width, preview_height = width - 329, height - 322
    visible_width = min(preview_width, preview_height * 16 / 9)
    visible_height = visible_width * 9 / 16
    video_x = preview_left + (preview_width - visible_width) / 2
    video_y = preview_top + (preview_height - visible_height) / 2
    stripe = row(x11, window, 0, round(video_y + visible_height * 28 / 180), width)
    identity = sum(1 << bit for bit in range(7)
                   if stripe[round(video_x + visible_width * (88 + 20 * bit) / 320)] > 0xaaaaaa)
    center = row(x11, window, round(video_x), round(video_y + visible_height * 0.58), round(visible_width))
    patch = hashlib.sha256(b"".join(pixel.to_bytes(3, "big") for pixel in center[::8])).hexdigest()[:12]

    ruler = row(x11, window, 18, height - 129, width - 36)
    cursor = next((index for index, pixel in enumerate(ruler) if pixel == 0xf3b65d), None)
    if cursor is None:
        raise RuntimeError("No visible timeline clock")
    # The project fits at the initial 1100px width. Resizing the window
    # changes the available track width while keeping that timeline scale.
    return identity, cursor * 24 / 1064, patch


def scan(x11, window, size, seconds, name, playing):
    started = time.monotonic()
    rows = []
    changed_at = None
    unchanged_clock = None
    stalls = []
    while time.monotonic() - started < seconds:
        serial, clock, patch = sample(x11, window, *size)
        elapsed = time.monotonic() - started
        if not rows or serial != rows[-1]["frame"]:
            changed_at, unchanged_clock = elapsed, clock
        elif playing and clock - unchanged_clock >= 0.25 and elapsed - changed_at >= 0.5:
            stalls.append(round(elapsed - changed_at, 3))
        rows.append({"wall_s": round(elapsed, 4), "frame": serial, "timeline_s": round(clock, 4),
                     "picture_patch": patch})
        time.sleep(max(0, started + len(rows) / 12 - time.monotonic()))
    frames = {item["frame"] for item in rows}
    advance = rows[-1]["timeline_s"] - rows[0]["timeline_s"]
    # Keep the trace even when a regression fails the test.
    print(json.dumps({"phase": name, "samples": rows, "freeze_samples_s": stalls,
                      "distinct_picture_patches": len({item["picture_patch"] for item in rows})}), flush=True)
    if playing:
        agreeing = sum(abs((item["frame"] - round(item["timeline_s"] * 24) + 48) % 96 - 48) <= 5
                       for item in rows)
        if (advance < seconds * 0.65 or len(frames) < 5 or max(frames) >= 96 or stalls
                or agreeing < len(rows) * 0.8):
            raise RuntimeError(f"{name}: clock advanced {advance:.3f}s, {len(frames)} frame identities, freezes={stalls}")
    elif abs(advance) > 0.03 or len(frames) != 1:
        raise RuntimeError(f"{name}: paused clock or picture changed")
    return rows


def check(args, scratch):
    fixture = args.fixture.resolve()
    with fixture.open("rb") as source:
        digest = hashlib.file_digest(source, "sha256").hexdigest()
    if args.manifest:
        manifest = json.loads(args.manifest.read_text())
        entry = next(item for item in manifest["fixtures"] if item["path"] == fixture.name)
        if digest != entry["sha256"]:
            raise RuntimeError(f"Unexpected numbered fixture digest {digest}")
    print(json.dumps({"fixture_sha256": digest, "video_renderer": args.renderer}))
    project = scratch / "Numbered motion.spoolcut.json"
    project.write_text(json.dumps({
        "timeline_fps": {"mode": "automatic", "rate": "24/1"},
        "sources": {"numbered": str(fixture)},
        "clips": [{"source": "numbered", "in_pts": 0, "out_pts": 96000}] * 6,
    }), encoding="utf-8")
    env = dict(os.environ, SPOOLCUT_SLINT_GUI=args.renderer, SPOOLCUT_SLINT_VIDEO=args.renderer,
               SLINT_SCALE_FACTOR="1", SPOOLCUT_SLINT_MUTE="1")
    env.pop("WAYLAND_DISPLAY", None)
    x11 = X11(args.xdotool)
    size = (1100, 675)
    with tempfile.TemporaryFile() as log:
        process, _ = launch(args.executable.resolve(), env, log, [project])
        try:
            window = x11.window(process)
            x11.command("windowsize", window, *size, check=True)
            if wait_for_picture(x11, window, timeout=12.0) is None:
                raise RuntimeError("Numbered footage did not produce a picture")
            x11.key(window, "space")
            untouched = scan(x11, window, size, 13.5, "untouched_three_joins", True)
            if untouched[-1]["timeline_s"] < 12:
                raise RuntimeError("Untouched playback did not cross three joins")
            x11.command("mousemove", "--window", window, 15, 75, check=True)
            scan(x11, window, size, 1.0, "pointer_without_resize", True)
            for width, height in ((1050, 625), (980, 600), (1060, 650)):
                x11.command("windowsize", window, width, height, check=True)
                time.sleep(0.11)
            size = (1060, 650)
            scan(x11, window, size, 1.0, "after_resize_stops", True)
            x11.key(window, "space")
            time.sleep(0.2)
            paused = scan(x11, window, size, 0.65, "paused", False)
            size = (1100, 675)
            x11.command("windowsize", window, *size, check=True)
            time.sleep(0.2)
            resized = scan(x11, window, size, 0.65, "paused_after_resize", False)
            if resized[0]["frame"] != paused[-1]["frame"]:
                raise RuntimeError("Paused picture changed after resizing")
            x11.key(window, "space")
            scan(x11, window, size, 1.0, "resumed", True)
            if args.window_manager:
                x11.command("windowminimize", window, check=True)
                time.sleep(0.7)
                x11.command("windowactivate", "--sync", window, check=True)
                time.sleep(0.3)
                scan(x11, window, size, 1.0, "restored", True)
            x11.key(window, "space")
            x11.command("mousemove", "--window", window, 150, size[1] - 165, check=True)
            x11.command("click", 1, check=True)
            time.sleep(0.35)
            _, clock, _ = sample(x11, window, *size)
            if not 1.0 <= clock <= 5.0:
                raise RuntimeError(f"Native ruler seek failed: {clock}")
            x11.key(window, "space")
            scan(x11, window, size, 1.0, "seek_and_resume", True)
        except Exception:
            log.seek(0)
            print(log.read().decode(errors="replace")[-4096:])
            raise
        finally:
            terminate(process)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("fixture", type=Path)
    parser.add_argument("--manifest", type=Path)
    parser.add_argument("--renderer", choices=("software", "opengl"), default="software")
    parser.add_argument("--xdotool", default="xdotool")
    parser.add_argument("--window-manager", action="store_true", help="exercise minimize and restore with an X11 window manager")
    with tempfile.TemporaryDirectory(prefix="spoolcut-repaint-") as directory:
        check(parser.parse_args(), Path(directory))
