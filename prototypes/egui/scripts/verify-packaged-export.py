#!/usr/bin/env python3
"""Verify joined stream-copy output through the relocated package entry point."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("package", type=Path)
    args = parser.parse_args()
    executable = args.package.resolve()
    command = [str(executable)]
    if executable.suffix == ".AppImage":
        command.append("--appimage-extract-and-run")
    media = Path(__file__).resolve().parents[1] / "tests/media"
    with tempfile.TemporaryDirectory(prefix="spoolcut-egui-export-") as directory:
        paths = Path(directory)
        project = paths / "Allowlisted clips.spoolcut.json"
        project.write_text(json.dumps({
            "sources": {"a": str(media / "export-a.mp4"), "b": str(media / "export-b.mp4")},
            "clips": [
                {"source": "a", "in_pts": 24000, "out_pts": 72000},
                {"source": "b", "in_pts": 0, "out_pts": 48000},
            ],
        }), encoding="utf-8")
        output = paths / "Joined ü.mp4"
        args = [*command, "--export", str(project), str(output)]
        exported = subprocess.run(args, check=True, capture_output=True, text=True, timeout=90)
        if "96 copied packets" not in exported.stdout or not output.is_file():
            raise RuntimeError(exported.stdout + exported.stderr)
        with output.open("rb") as file:
            digest = hashlib.file_digest(file, "sha256").hexdigest()
        retry = subprocess.run(args, capture_output=True, text=True, timeout=45)
        with output.open("rb") as file:
            if retry.returncode == 0 or hashlib.file_digest(file, "sha256").hexdigest() != digest:
                raise RuntimeError("Package overwrote the verified destination")
        print(json.dumps({"export": exported.stdout.strip(), "sha256": digest, "no_clobber": True}))


if __name__ == "__main__":
    main()
