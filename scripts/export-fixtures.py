#!/usr/bin/env python3
"""Regenerate the two shipped export samples using the released 0.6.0 FFmpeg."""
import hashlib
import os
from pathlib import Path
import subprocess

root = Path(__file__).resolve().parents[1] / "tests" / "media"
ffmpeg = os.environ.get("SPOOLCUT_EGUI_FFMPEG", "ffmpeg")
# Shared codec configuration and one-second closed GOPs, but distinct
# picture payloads, make repeated-instance packet order observable.
for name, transform in (("export-a.mp4", "null"), ("export-b.mp4", "hflip")):
    subprocess.run([
        ffmpeg, "-v", "error", "-y", "-filter_threads", "1", "-f", "lavfi", "-i",
        "testsrc2=size=128x72:rate=24:duration=3", "-vf", transform, "-c:v", "libx264",
        "-preset", "ultrafast", "-threads", "1", "-g", "24", "-keyint_min", "24",
        "-sc_threshold", "0", "-bf", "0", "-x264-params", "open-gop=0",
        "-video_track_timescale", "24000", str(root / name),
    ], check=True)
    print(hashlib.sha256((root / name).read_bytes()).hexdigest(), name)
