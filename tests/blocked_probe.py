#!/usr/bin/env python3
"""Kill only the real worker during staged hash verification (requires psutil)."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time

import psutil


def check(root, app, env, scenario):
    marker = root / "blocked"
    dest = root / "result.mp4"
    project = root / "test.json"
    project.write_text(json.dumps({
        "sources": {"a": str(Path(__file__).resolve().parent / "media/export-a.mp4")},
        "clips": [{"source": "a", "in_pts": 0, "out_pts": 24000}],
    }))
    args = [app, "export", project, dest, "--video-only"]
    with subprocess.Popen(args, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as parent:
        try:
            deadline = time.monotonic() + 30
            while not marker.exists():
                if parent.poll() is not None:
                    raise AssertionError(parent.communicate())
                assert time.monotonic() < deadline, "verification never blocked"
                time.sleep(0.02)
            tool = psutil.Process(int(marker.read_text()))
            worker = tool.parent()
            assert worker.ppid() == parent.pid and worker.name().startswith("spoolcut-export")
            start = time.monotonic()
            if scenario == "parent":
                parent.kill()
            elif scenario == "race":
                dest.write_bytes(b"other")
                marker.unlink()
            elif scenario == "verification":
                tool.kill()
            else:
                worker.kill()
            _, err = parent.communicate(timeout=5)
            assert parent.returncode == 1 or scenario == "parent", err
            for process in (tool, worker):
                while process.is_running():
                    try:
                        if process.status() == psutil.STATUS_ZOMBIE:
                            break
                    except psutil.NoSuchProcess:
                        break
                    assert time.monotonic() - start < 5, "descendant survived"
                    time.sleep(0.01)
            elapsed = time.monotonic() - start
            if scenario == "race":
                assert dest.read_bytes() == b"other"
                dest.unlink()
            assert elapsed < 5 and not dest.exists(), err
            if scenario != "parent":
                assert not list(root.glob(".spoolcut-*")), err
            print(app.name, scenario, round(elapsed, 3), "seconds", flush=True)
        finally:
            if parent.poll() is None:
                parent.kill()
            marker.unlink(missing_ok=True)
    if scenario != "worker":
        return
    subprocess.run(args, env=env | {"SPOOLCUT_EGUI_FFPROBE": env["REAL_PROBE"]},
                   check=True, capture_output=True, timeout=30)
    dest.unlink()


if __name__ == "__main__":
    binaries = Path(sys.argv[1]).resolve()
    windows = os.name == "nt"
    apps = ("spoolcut-cli.exe", "SpoolCut.exe") if windows else ("spoolcut", "spoolcut-desktop")
    probe = binaries / ("ffprobe.exe" if windows else "ffprobe")
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        shim = root / ("probe.exe" if windows else "probe")
        subprocess.run(["rustc", Path(__file__).parent / "helpers" / "probe.rs", "-o", shim], check=True)
        env = dict(os.environ, SPOOLCUT_EGUI_FFPROBE=str(shim),
                   REAL_PROBE=str(probe) if probe.exists() else shutil.which("ffprobe"))
        if not windows and probe.exists():
            env["LD_LIBRARY_PATH"] = str(binaries.parent / "lib")
        baseline = sys.argv[2:] == ["--baseline"]
        for name in apps:
            for scenario in (("worker",) if baseline else ("worker", "verification", "race", "parent")):
                case = root / name / scenario
                case.mkdir(parents=True)
                try:
                    check(case, binaries / name, env | {"MARKER": str(case / "blocked")}, scenario)
                except subprocess.TimeoutExpired as error:
                    if not baseline or error.timeout != 5:
                        raise
                    print(name, "baseline exceeded five seconds", flush=True)
