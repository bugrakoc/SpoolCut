"""Exhaust a bounded test VHDX only after the direct writer creates its output."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time

import psutil


def run(app, root, project):
    destination = root / "result.mp4"
    filler = root / "fill"
    with subprocess.Popen([app, "export", project, destination, "--video-only"],
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE) as parent:
        try:
            deadline = time.monotonic() + 90
            while True:
                assert parent.poll() is None, parent.communicate()
                assert time.monotonic() < deadline, "no staged output"
                output = next(root.glob(".spoolcut-*/.spoolcut-*/output.mp4"), None)
                if output is not None:
                    break
                time.sleep(0.002)
            worker, = psutil.Process(parent.pid).children()
            assert worker.name().lower() == "spoolcut-export.exe"
            worker.suspend()
            try:
                size = output.stat().st_size
                # Reserve blocks in this volume only. The hard cap also
                # bounds the write if free space changes during the check.
                free = shutil.disk_usage(root).free
                assert 32 * 1024**2 < free <= 128 * 1024**2
                with filler.open("xb") as stream:
                    stream.truncate(free - 128 * 1024)
                remaining = shutil.disk_usage(root).free
                assert remaining < 1024**2
            finally:
                worker.resume()
            _, err = parent.communicate(timeout=90)
            print(app.name, size, "bytes staged,", remaining, "free,", err.decode(errors="replace"))
            assert parent.returncode == 1 and not destination.exists()
            assert not list(root.glob(".spoolcut-*"))
        finally:
            if parent.poll() is None:
                parent.kill()
            filler.unlink(missing_ok=True)


if __name__ == "__main__":
    binaries, volume = map(Path, sys.argv[1:])
    if os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted" or shutil.disk_usage(volume).total > 128 * 1024**2:
        raise RuntimeError("Expected the hosted runner's disposable test volume")
    with tempfile.TemporaryDirectory(dir=volume) as directory:
        root = Path(directory)
        project = root / "repeat.json"
        project.write_text(json.dumps({
            "sources": {"a": str(Path(__file__).resolve().parent / "media/export-a.mp4")},
            "clips": [dict(source="a", in_pts=0, out_pts=72000)] * 300,
        }))
        for name in ("spoolcut-cli.exe", "SpoolCut.exe"):
            run(binaries.resolve() / name, root, project)
