"""Reject malformed and trailing frames with relocated command entry points."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


def check(binaries, root):
    windows = os.name == "nt"
    worker = "spoolcut-export.exe" if windows else "spoolcut-export"
    apps = ("spoolcut-cli.exe", "SpoolCut.exe") if windows else ("spoolcut", "spoolcut-desktop")
    env = dict(os.environ)
    if windows:
        env["PATH"] = str(binaries) + os.pathsep + env["PATH"]
    elif (binaries / "ffprobe").exists():
        env.update(LD_LIBRARY_PATH=str(binaries.parent / "lib"),
                   SPOOLCUT_EGUI_FFPROBE=str(binaries / "ffprobe"))
    result = subprocess.run([binaries / worker], input=b"", capture_output=True, env=env, timeout=15)
    env["HELLO"] = result.stdout.splitlines()[0].decode()
    frame = json.loads(env["HELLO"])
    assert frame["message"] == "ready"
    frame["message"] = {"complete": {"report": "", "message": "", "promotion": None}}
    subprocess.run(["rustc", Path(__file__).parent / "helpers/peer.rs", "-o", root / worker], check=True)
    project = root / "test.json"
    project.write_text(json.dumps({
        "sources": {"a": str(Path(__file__).resolve().parent / "media/export-a.mp4")},
        "clips": [{"source": "a", "in_pts": 0, "out_pts": 24000}],
    }))
    dest = root / "test.mp4"
    for app in apps:
        shutil.copy2(binaries / app, root / app)
        for extra, reason in [({}, b"Invalid export message"),
                              ({"COMPLETE": json.dumps(frame)}, b"trailing export message")]:
            result = subprocess.run([root / app, "export", project, dest, "--video-only"],
                                    env=env | extra, capture_output=True, timeout=30)
            assert result.returncode == 1 and reason in result.stderr, result
            assert not dest.exists() and not list(root.glob(".spoolcut-*"))
            print(app, reason.decode())


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        check(Path(sys.argv[1]).resolve(), Path(directory))
