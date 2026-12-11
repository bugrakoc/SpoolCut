#!/usr/bin/env python3
"""Generate comparable synthetic footage and record exact commands and hashes."""
from pathlib import Path
import argparse
import hashlib
import json
import os
import subprocess


def generate(root, benchmark=False):
    root.mkdir(parents=True, exist_ok=True)
    ffmpeg = os.environ.get("SPOOLCUT_EGUI_FFMPEG", "ffmpeg")
    records = []

    def make(name, options):
        command = [
            ffmpeg, "-hide_banner", "-loglevel", "error", "-y",
            "-filter_threads", "1", "-filter_complex_threads", "1", *options, name,
        ]
        subprocess.run(command, cwd=root, check=True)
        with (root / name).open("rb") as source:
            records.append({"path": name, "command": command, "sha256": hashlib.file_digest(source, "sha256").hexdigest()})

    def video(size, rate, duration, pattern="testsrc2"):
        return ["-f", "lavfi", "-i", f"{pattern}=size={size}:rate={rate}:duration={duration}"]

    def avc(gop, bframes, timescale=24000):
        return ["-c:v", "libx264", "-threads", "1", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
                "-g", str(gop), "-keyint_min", str(gop), "-sc_threshold", "0", "-bf", str(bframes),
                "-x264-params", "open-gop=0", "-video_track_timescale", str(timescale)]

    def hevc(size, duration):
        return [*video(size, 24, duration), "-f", "lavfi", "-i", f"sine=frequency=440:sample_rate=48000:duration={duration}",
                "-c:v", "libx265", "-preset", "ultrafast", "-pix_fmt", "yuv420p10le",
                "-x265-params", "pools=none:frame-threads=1:keyint=24:min-keyint=24:scenecut=0:open-gop=0:bframes=2:log-level=error",
                "-tag:v", "hvc1", "-c:a", "pcm_s24le", "-video_track_timescale", "24000"]

    make("cfr-avc.mp4", [*video("192x108", 24, 4), *avc(24, 2)])
    # Drop selected pictures without filling the missing timestamps to create
    # a variable cadence rather than a resampled constant-rate stream.
    make("vfr-avc.mp4", [*video("192x108", 24, 4), "-vf", r"select=not(eq(mod(n\,12)\,5))",
                        "-fps_mode", "vfr", *avc(22, 2)])
    make("avc-aac.mp4", [*video("320x180", 24, 4), "-f", "lavfi", "-i", "sine=frequency=880:sample_rate=48000:duration=4",
                        *avc(24, 2), "-c:a", "aac"])
    make("avc-aac-ntsc.mp4", [*video("320x180", "30000/1001", "4.004"),
                             "-f", "lavfi", "-i", "sine=frequency=880:sample_rate=48000:duration=4.004",
                             *avc(30, 2, timescale=30000), "-c:a", "aac"])
    make("hevc-pcm.mov", hevc("320x180", 4))
    # Alter only the last packet duration to exercise an irregular tail.
    short_source = Path(__file__).resolve().parents[1] / "tests/media/export-a.mp4"
    make("short-tail.mp4", ["-i", str(short_source), "-c", "copy", "-bsf:v",
                           "setts=duration=if(eq(N\\,71)\\,500\\,DURATION)", "-video_track_timescale", "24000"])
    make("avc-aac.mkv", ["-i", "avc-aac.mp4", "-c", "copy"])
    if benchmark:
        make("bench-1080p-avc-aac.mp4", [
            *video("1920x1080", 24, 65), "-f", "lavfi", "-i",
            "sine=frequency=880:sample_rate=48000:duration=65", *avc(24, 2), "-c:a", "aac",
        ])
        make("bench-4k-hevc-pcm.mov", hevc("3840x2160", 12))
        make("bench-1080p-hevc-pcm.mov", hevc("1920x1080", 12))
    version = subprocess.check_output([ffmpeg, "-version"], text=True).splitlines()[0]
    (root / "manifest.json").write_text(json.dumps({"ffmpeg": version, "fixtures": records}, indent=2) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--benchmark", action="store_true")
    args = parser.parse_args()
    generate(args.directory, args.benchmark)
