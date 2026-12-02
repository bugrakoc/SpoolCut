#!/usr/bin/env python3
"""Check the relocated package's verified exporter and destination protection."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def verify(package):
    command = [str(package.resolve())]
    if package.suffix == ".AppImage":
        command.append("--appimage-extract-and-run")
    media = Path(__file__).resolve().parents[1] / "tests/media"
    expected = {media / file: sha for sha, file in (
        line.split() for line in (media / "SHA256SUMS").read_text().splitlines())}
    if any(digest(file) != sha for file, sha in expected.items()):
        raise RuntimeError("Source fixture hash mismatch")
    with tempfile.TemporaryDirectory(prefix="spoolcut-slint-v2-export-") as directory:
        scratch = Path(directory)
        project = scratch / "Allowlisted clips.spoolcut.json"
        project.write_text(json.dumps({
            "sources": {"a": str(media / "export-a.mp4"), "b": str(media / "export-b.mp4")},
            "clips": [{"source": "a", "in_pts": 24000, "out_pts": 72000},
                      {"source": "b", "in_pts": 0, "out_pts": 48000}],
        }), encoding="utf-8")
        output = scratch / "Joined ü.mp4"
        export = [*command, "--export", str(project), str(output)]
        first = subprocess.run(export, capture_output=True, text=True, timeout=90)
        if first.returncode or "96 copied packets and decoded frames" not in first.stdout:
            raise RuntimeError(first.stdout + first.stderr)
        output_hash = digest(output)
        retry = subprocess.run(export, capture_output=True, text=True, timeout=45)
        if retry.returncode == 0 or digest(output) != output_hash:
            raise RuntimeError("The tested export did not preserve the existing destination")
        if any(digest(file) != sha for file, sha in expected.items()):
            raise RuntimeError("The export changed a source")
        print(json.dumps({"verified": first.stdout.strip(), "output_sha256": output_hash,
                          "sources_preserved": True, "existing_destination_preserved": True}))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("package", type=Path)
    verify(parser.parse_args().package)
