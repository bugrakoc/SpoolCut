#!/usr/bin/env python3
"""Drive the magnetic timeline with native X11 input on an isolated display."""

import argparse
import ctypes
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

from bench import X11, terminate


def eventually(check, description, timeout=12):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if check():
            return
        time.sleep(0.1)
    raise AssertionError(description)


def verify(executable, fixtures, xdotool):
    root = Path(__file__).resolve().parents[1]
    x = X11(xdotool)
    with tempfile.TemporaryDirectory(prefix="spoolcut-timeline-") as directory:
        scratch = Path(directory)
        project = scratch / "Timeline.spoolcut.json"
        source_a = scratch / "source-a.mp4"
        shutil.copyfile(root / "tests/media/export-a.mp4", source_a)
        initial = [
            {"source": "a", "in_pts": 0, "out_pts": 72000},
            {"source": "b", "in_pts": 24000, "out_pts": 72000},
            {"source": "a", "in_pts": 0, "out_pts": 48000},
        ]
        project.write_text(json.dumps({
            "timeline_fps": {"mode": "automatic", "rate": "24/1"},
            "sources": {
                "a": str(source_a),
                "b": str(root / "tests/media/export-b.mp4"),
                "missing": str(scratch / "missing.mp4"),
                "pcm": str(fixtures / "hevc-pcm.mov"),
            },
            "clips": initial,
            "playhead": [1001, 30000],
        }), encoding="utf-8")
        env = dict(os.environ, SPOOLCUT_EGUI_GUI="opengl", SPOOLCUT_EGUI_VIDEO="software",
                   SPOOLCUT_EGUI_MUTE="1", LIBGL_ALWAYS_SOFTWARE="1", LP_NUM_THREADS="2")
        env.pop("WAYLAND_DISPLAY", None)
        for kind in ("CONFIG", "CACHE", "DATA"):
            env[f"XDG_{kind}_HOME"] = str(scratch / kind.lower())
        log = scratch / "desktop.log"
        with log.open("wb") as output:
            process = subprocess.Popen([executable, project], env=env, stdout=output,
                                       stderr=subprocess.STDOUT, start_new_session=True)
        try:
            window = x.window(process)

            def command(*args):
                x.command(*args, check=True)

            def move(point):
                command("mousemove", "--window", window, *point)

            def begin(origin, target):
                move(origin)
                command("mousedown", 1)
                time.sleep(0.1)
                move(target)
                time.sleep(0.24)

            def release():
                command("mouseup", 1)
                time.sleep(0.22)

            def pixels(left, top, width, height):
                image = x.x11.XGetImage(x.display, window, left, top, width, height, -1, 2)
                if not image:
                    raise RuntimeError("Cannot read the timeline from the native window")
                try:
                    return tuple(x.x11.XGetPixel(image, px, py)
                                 for px in range(0, width, 3) for py in range(0, height, 2))
                finally:
                    x.x11.XDestroyImage(image)

            # Inspect saved project cuts as the transaction oracle; pixel
            # changes alone cannot prove correct committed edit history.
            def check(expected, event):
                last_write = project.stat().st_mtime_ns
                command("key", "ctrl+s")
                eventually(lambda: project.stat().st_mtime_ns != last_write, f"{event}: save")
                actual = json.loads(project.read_text(encoding="utf-8"))["clips"]
                assert actual == expected, (event, actual, expected)
                print(f"PASS {event}", flush=True)

            def undo():
                command("key", "ctrl+z")
                time.sleep(0.25)
                check(initial, "single undo")

            # Observe displacement before button release, independently of
            # the subsequent persisted edit assertions.
            def assert_live(before):
                assert pixels(8, 486, 1080, 52) != before, "the held edit did not change the timeline"

            command("windowsize", window, 1100, 675)
            command("windowmove", window, 25, 25)
            command("windowfocus", window)
            eventually(lambda: len(set(pixels(24, 507, 426, 16))) > 100, "visible video thumbnails")
            print("PASS visible video thumbnails", flush=True)

            def click(point, button=1):
                move(point)
                command("click", button)
                time.sleep(0.25)

            def sources():
                return set(json.loads(project.read_text(encoding="utf-8"))["sources"])

            # An off-frame rational must survive the initial paused preview.
            check(initial, "restore timeline cursor without modifying cuts")
            assert json.loads(project.read_text(encoding="utf-8"))["playhead"] == [1001, 30000]

            # Split inside the first clip at its first safe boundary and
            # verify that both halves retain the original outer cuts.
            click((165, 460))
            command("key", "s")
            check([dict(initial[0], out_pts=24000), dict(initial[0], in_pts=24000),
                   *initial[1:]], "internal keyframe split")
            undo()

            # Select disjoint instances right-to-left. Save checks distinguish
            # timeline order from click order and aggregate undo from per-clip undo.
            click((905, 590))
            command("keydown", "ctrl")
            click((230, 590))
            command("keyup", "ctrl")
            command("key", "ctrl+d")
            check(initial + initial[::2], "duplicate disjoint selection")
            undo()
            before = pixels(8, 486, 1080, 52)
            begin((230, 594), (1009, 594))
            assert_live(before)
            release()
            check([initial[1], initial[0], initial[2]], "drag disjoint selection as one group")
            undo()
            click((230, 590))
            command("keydown", "shift")
            click((600, 590))
            command("keyup", "shift")
            command("key", "Delete")
            check(initial[2:], "delete selected range")
            undo()

            # Read the paused clock via a saved marker. Reverse starts at
            # the second join and must move toward the first without an edit.
            from fractions import Fraction
            click((905, 590))
            command("key", "j")
            time.sleep(0.75)
            command("key", "k")
            command("key", "m")
            check(initial, "reverse and pause preserve source cuts")
            marker = json.loads(project.read_text(encoding="utf-8"))["markers"][0]
            reverse = Fraction(marker["position"])
            assert 0 < reverse < 5, marker
            undo()
            assert "markers" not in json.loads(project.read_text(encoding="utf-8"))
            command("key", "l")
            time.sleep(0.8)
            command("key", "k")
            command("key", "m")
            check(initial, "forward playback preserves source cuts")
            marker = json.loads(project.read_text(encoding="utf-8"))["markers"][0]
            assert Fraction(marker["position"]) > reverse, marker
            undo()

            # Keep a different instance selected before using the context
            # menu. Verify the right-clicked cut disappeared from disk JSON.
            click((600, 590))
            click((220, 550), 3)
            click((250, 566))
            check(initial[1:], "context menu removes the targeted instance")
            undo()
            click((600, 590))
            command("key", "Delete")
            check([initial[0], initial[2]], "timeline Delete removes one clip")
            undo()

            # A bin selection must supersede the previous timeline target.
            click((600, 590))
            click((60, 107))
            command("key", "Delete")
            time.sleep(0.35)
            command("key", "Escape")
            time.sleep(0.25)
            check(initial, "cancel referenced media removal")
            command("key", "Delete")
            time.sleep(0.35)
            click((450, 387))
            check([initial[1]], "confirm removal of repeated media")
            assert sources() == {"b", "missing", "pcm"} and source_a.is_file()
            undo()
            assert "a" in sources()
            command("key", "ctrl+y")
            time.sleep(0.25)
            check([initial[1]], "redo removes bin record and all its cuts")
            assert "a" not in sources()
            undo()

            click((60, 166), 3)
            click((96, 182))
            check(initial, "unused missing source needs no confirmation")
            assert "missing" not in sources()
            undo()
            assert "missing" in sources()

            reordered = initial[1:] + initial[:1]
            before = pixels(8, 486, 1080, 52)
            begin((230, 594), (1009, 594))
            assert_live(before)
            release()
            check(reordered, "reorder preserves repeated-instance cuts")
            undo()
            command("key", "ctrl+y")
            time.sleep(0.25)
            check(reordered, "single redo")
            undo()

            for origin, target, edits in [
                ((467, 595), (325, 595), {"out_pts": 48000}),
                ((12, 595), (165, 595), {"in_pts": 24000}),
            ]:
                before = pixels(8, 486, 1080, 52)
                begin(origin, target)
                assert_live(before)
                release()
                trimmed = [dict(initial[0], **edits), *initial[1:]]
                check(trimmed, f"live ripple trim {edits}")
                undo()

            begin((230, 594), (1012, 594))
            command("key", "Escape")
            release()
            check(initial, "Escape cancels reorder")
            command("key", "ctrl+y")
            time.sleep(0.25)
            check(trimmed, "cancelled reorder preserves redo")
            undo()

            before = pixels(8, 486, 1080, 52)
            begin((55, 137), (449, 595))
            assert_live(before)
            release()
            check([initial[0], dict(initial[1], in_pts=0), *initial[1:]], "magnetic bin insertion")
            undo()

            for origin, event in [((50, 199), "reject incompatible audio"), ((50, 169), "reject missing source")]:
                begin(origin, (449, 595))
                release()
                check(initial, event)

            begin((55, 137), (449, 595))
            command("key", "Escape")
            release()
            check(initial, "Escape cancels bin gesture")

            begin((230, 594), (465, 594))
            move((465, 410))
            release()
            check(initial, "outside release cancels reorder")

            # Transfer native focus while capture is held, then restore it
            # before release to prove the gesture cannot resume implicitly.
            begin((230, 594), (1000, 594))
            x.x11.XDefaultRootWindow.argtypes = (ctypes.c_void_p,)
            x.x11.XDefaultRootWindow.restype = ctypes.c_ulong
            command("windowfocus", x.x11.XDefaultRootWindow(x.display))
            time.sleep(0.25)
            command("windowfocus", window)
            release()
            check(initial, "focus loss cancels held edit")

            move((142, 439))
            command("click", 1)
            time.sleep(0.25)
            ruler = pixels(10, 456, 490, 16)
            begin((330, 594), (1088, 594))
            eventually(lambda: pixels(10, 456, 490, 16) != ruler, "edge scroll moves the ruler")
            time.sleep(0.8)
            release()
            check(reordered, "edge autoscroll tracks the pointer at fixed zoom")

            # Replace a timeline source without making the path disappear.
            # A native play request must no longer display cached media.
            def blank_preview():
                # Stay above the centered recovery text in the shorter preview.
                return all(pixel & 0xFFFFFF == 0 for pixel in pixels(395, 105, 240, 90))

            eventually(lambda: not blank_preview(), "preview visible before replacement")
            original = scratch / "original.mp4"
            replacement = scratch / "replacement.mp4"
            os.link(source_a, original)
            shutil.copyfile(root / "tests/media/export-b.mp4", replacement)
            os.replace(replacement, source_a)
            command("key", "space")
            eventually(blank_preview, "preview rejected the replaced source")
            check(reordered, "same-path replacement preserves committed cuts")

            os.replace(original, source_a)
            command("key", "space")
            time.sleep(2.2)  # Allow a source refresh after restoring the original inode.
            assert blank_preview(), "changed source resumed without relinking"
            check(reordered, "restored source still requires relinking")
        except Exception:
            print(log.read_text(errors="replace"), flush=True)
            raise
        finally:
            terminate(process)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("desktop", type=Path)
    parser.add_argument("fixtures", type=Path)
    parser.add_argument("--xdotool", default="xdotool")
    args = parser.parse_args()
    verify(args.desktop.resolve(), args.fixtures.resolve(), args.xdotool)
