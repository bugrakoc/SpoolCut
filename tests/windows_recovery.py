"""Exercise one editor session on the isolated Windows Actions desktop."""
import ctypes as c
from ctypes import wintypes as w
import json
import os
from pathlib import Path
import runpy
import shutil
import subprocess
import sys
import tempfile
import time

import psutil


def wait_for(predicate, timeout):
    deadline = time.monotonic() + timeout
    while not predicate():
        if time.monotonic() >= deadline:
            raise TimeoutError(predicate)
        time.sleep(0.025)


def exercise(root, binaries, desktop):
    project = root / "editor.json"
    source = root / "clip.mp4"
    shutil.copyfile(Path(__file__).parent / "media/export-a.mp4", source)
    project.write_text(json.dumps({
        "sources": {"a": str(source)},
        "clips": [{"source": "a", "in_pts": 0, "out_pts": 48000}],
    }))
    marker = root / "blocked"
    shim = root / "probe.exe"
    subprocess.run(["rustc", Path(__file__).parent / "helpers/probe.rs", "-o", shim], check=True)
    env = dict(os.environ, SPOOLCUT_EGUI_GUI="software", SPOOLCUT_EGUI_VIDEO="software",
               SPOOLCUT_EGUI_MUTE="1", SPOOLCUT_EGUI_FFPROBE=str(shim),
               MARKER=str(marker), REAL_PROBE=str(binaries / "ffprobe.exe"))
    with subprocess.Popen([binaries / "SpoolCut.exe", project], env=env) as editor:
        window = None
        try:
            window = desktop.locate(editor)
            time.sleep(3)
            user = desktop.user
            scale = user.GetDpiForWindow(window) / 96
            rect = w.RECT()
            assert user.GetClientRect(window, c.byref(rect))
            width, height = rect.right / scale, rect.bottom / scale
            print("Client", width, height, scale, flush=True)

            def click(x, y):
                point = w.POINT(round(x * scale), round(y * scale))
                # Address the editor client directly. A hosted desktop
                # can deny foreground activation after mounting the VHD.
                coords = point.x | (point.y << 16)
                for message, buttons in [(0x0200, 0), (0x0201, 1), (0x0202, 0)]:
                    assert user.PostMessageW(window, message, buttons, coords)
                    time.sleep(0.15)
                time.sleep(0.4)

            def export():
                click(width - 54, 46)
                time.sleep(5)
                # The fixed footer follows the clamped export viewport.
                click(width / 2 - 73, height / 2 + min(520, height - 150) / 2 + 16)
                wait_for(marker.exists, 30)

            export()
            tool = psutil.Process(int(marker.read_text()))
            worker = tool.parent()
            assert worker.name().lower() == "spoolcut-export.exe"
            assert editor.pid in [p.pid for p in worker.parents()]
            start = time.monotonic()
            worker.kill()
            wait_for(lambda: not tool.is_running() and not list(root.glob(".spoolcut-*")), 5)
            assert not list(root.glob("SpoolCut-export.*"))
            print("Editor recovery seconds", time.monotonic() - start, flush=True)
            marker.unlink()
            time.sleep(1)
            click(50, 200)  # Dismiss the completed queue report.
            click(160, height - 96)
            export()
            marker.unlink()
            wait_for(lambda: list(root.glob("SpoolCut-export.*")), 30)
            output, = root.glob("SpoolCut-export.*")
            assert editor.poll() is None and output.stat().st_size > 0
            print("Retry published", output.name, output.stat().st_size)
        finally:
            if window:
                desktop.user.PostMessageW(window, 0x0010, 0, 0)
            try:
                editor.wait(timeout=5)
            except subprocess.TimeoutExpired:
                subprocess.run(["taskkill", "/T", "/F", "/PID", str(editor.pid)], check=False)


if __name__ == "__main__":
    if os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
        raise RuntimeError("Requires an isolated hosted desktop")
    api = runpy.run_path("scripts/verify-windows-clipboard.py")
    with tempfile.TemporaryDirectory() as directory:
        exercise(Path(directory), Path(sys.argv[1]).resolve(), api["Desktop"]())
