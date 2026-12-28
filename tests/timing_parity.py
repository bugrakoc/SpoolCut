#!/usr/bin/env python3
"""Compare direct exports with a separately built rc.4 CLI on identical inputs."""
from fractions import Fraction
import os
from pathlib import Path
import sys
import tempfile
from unittest.mock import patch

from stream_copy import cli_json, clip, copy_export, packets, probe, run, save_project, video_fixture


def compare(output, reference):
    def timing(path):
        data = probe(path, "-show_entries", "stream=time_base,codec_name,level:format=duration")
        stream, = data["streams"]
        return stream, Fraction(data["format"]["duration"])

    stream, end = timing(output)
    previous, old_end = timing(reference)
    assert stream == previous, (stream, previous)
    tick = Fraction(stream["time_base"])
    # The reference rounds at intermediate segment boundaries. Allow one
    # container tick plus one microsecond and compare actual endpoints too.
    tolerance = tick + Fraction(1, 1_000_000)
    assert abs(end - old_end) <= tolerance, (output, end, old_end)
    for a, b in zip(packets(output, "v:0"), packets(reference, "v:0"), strict=True):
        assert a["data_hash"] == b["data_hash"], output
        # Matroska stores presentation times. Its inferred DTS is not authoritative.
        for key in (("pts",) if output.suffix == ".mkv" else ("pts", "dts")):
            assert abs(a[key] - b[key]) * tick <= tolerance, (output, key, a, b)
    print(f"{output.name} matched rc.4", flush=True)


def check(root, app, baseline):
    project = root / "edit.json"
    regular = root / "regular.mp4"
    variable = root / "variable.mp4"
    native = root / "native.mp4"
    video_fixture(regular, "avc", "25")
    video_fixture(variable, "avc", "25", vfr=True)
    # Move the source origin and change its tick rate without touching payloads.
    shifted = root / "shifted.mp4"
    run("ffmpeg", "-v", "error", "-copyts", "-itsoffset", "3.125", "-i", regular,
        "-c", "copy", "-avoid_negative_ts", "disabled", "-movie_timescale", "1000000",
        "-video_track_timescale", "90000", shifted)
    shifted_cuts = cli_json(baseline, "inspect", shifted)["safe_in_pts"]
    assert shifted_cuts[0] > 0
    points = cli_json(baseline, "inspect", variable)["safe_in_pts"]
    cuts = cli_json(baseline, "inspect", regular)["safe_in_pts"]
    # Derive a compatible native-rate source once, using only the reference.
    save_project(project, {"c": regular.name}, [clip("c", *cuts[:2])], fps=30)
    copy_export(baseline, project, native)
    end = cli_json(baseline, "inspect", native)["video_end_pts"]
    guard = root / "no-segments"
    guard.write_text("""#!/bin/sh
for arg do
    case "$arg" in
        concat|*.ffconcat) exit 90 ;;
        *.mp4|*.mov|*.mkv) test -f "$arg" || exit 91 ;;
    esac
done
exec ffmpeg "$@"
""")
    guard.chmod(0o755)
    short = Path(__file__).resolve().parents[1] / "fixtures/short-tail.mp4"
    for name, sources, clips, rate in [
        ("fixed", {"c": regular.name, "d": shifted.name},
         [clip("c", *cuts[2:4]), clip("d", *shifted_cuts[:2]), clip("c", *cuts[2:4])],
         Fraction(30000, 1001)),
        ("mixed", {"v": variable.name, "n": native.name},
         [clip("v", *points[1:3]), clip("n", 0, end), clip("v", *points[:2])], 30),
        ("tail", {"s": str(short)}, [clip("s", 0, 71500)], 30),
    ]:
        save_project(project, sources, clips, fps=rate)
        for ext in ("mp4", "mov", "mkv"):
            output = root / f"{name}.{ext}"
            reference = root / f"{name}-rc4.{ext}"
            copy_export(baseline, project, reference)
            with patch.dict(os.environ, SPOOLCUT_EGUI_FFMPEG=str(guard)):
                copy_export(app, project, output)
            compare(output, reference)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="timing-parity-") as directory:
        check(Path(directory), Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())
