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
    parser.add_argument("fixture", type=Path, help="Generated avc-aac-ntsc.mp4")
    args = parser.parse_args()
    executable = args.package.resolve()
    command = [str(executable)]
    if executable.suffix == ".AppImage":
        command.extend(["--appimage-extract-and-run", "--cli"])
    media = args.fixture.resolve()
    with tempfile.TemporaryDirectory(prefix="spoolcut-egui-export-") as directory:
        paths = Path(directory)
        reference = json.loads(subprocess.run(
            [*command, "inspect", str(media)], check=True, capture_output=True, text=True, timeout=90,
        ).stdout)
        # Use the packaged inspector's safe cuts to build a nonadjacent join.
        cuts = [*reference["safe_in_pts"], reference["video_end_pts"]]
        assert reference["video_codec"] == "h264" and reference["audio_codec"] == "aac"
        project = paths / "Camera cuts.spoolcut.json"
        project.write_text(json.dumps({
            "sources": {"camera": str(media)},
            "clips": [
                {"source": "camera", "in_pts": cuts[1], "out_pts": cuts[2]},
                {"source": "camera", "in_pts": cuts[3], "out_pts": cuts[4]},
            ],
        }), encoding="utf-8")
        plan = json.loads(subprocess.run(
            [*command, "plan", str(project)], check=True, capture_output=True, text=True, timeout=90,
        ).stdout)
        assert len(plan["clips"]) == 2 and all(clip["audio_packets"]["end"] > clip["audio_packets"]["start"]
                                                   for clip in plan["clips"])
        output = paths / "Joined ü.mkv"
        args = [*command, "export", str(project), str(output)]
        subprocess.run(args, check=True, capture_output=True, text=True, timeout=120)
        if not output.is_file():
            raise RuntimeError("Packaged export did not publish output")
        with output.open("rb") as file:
            digest = hashlib.file_digest(file, "sha256").hexdigest()
        # An existing destination must survive a rejected repeat export
        # byte-for-byte, not merely remain present.
        retry = subprocess.run(args, capture_output=True, text=True, timeout=45)
        with output.open("rb") as file:
            if retry.returncode == 0 or hashlib.file_digest(file, "sha256").hexdigest() != digest:
                raise RuntimeError("Package overwrote the verified destination")
        print(json.dumps({"duration_us": plan["duration_us"], "sha256": digest, "no_clobber": True}))


if __name__ == "__main__":
    main()
