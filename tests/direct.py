#!/usr/bin/env python3
"""Linux direct-remux regressions. Run after scripts/fixtures.py fixtures."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def packets(path, stream="v:0"):
    return json.loads(subprocess.check_output([
        "ffprobe", "-v", "error", "-show_packets", "-show_data_hash", "sha256",
        "-select_streams", stream, "-of", "json", path,
    ]))["packets"]


def check(app, root):
    # A normal probe observes the private directory before publication.
    # Reject concat/segment creation even if the worker later removes it.
    probe = root / "probe"
    probe.write_text("""#!/usr/bin/env python3
import json, os, subprocess, sys
from pathlib import Path
args = sys.argv[1:]
path = Path(args[-1])
if path.parent.name.startswith(".spoolcut-") and "-show_packets" in args:
    allowed = {path}
    if os.environ.get("TRACK"):
        allowed.add(path.parent / "track.raw")
    assert set(path.parent.iterdir()) == allowed, list(path.parent.iterdir())
    Path(os.environ["OBSERVED"]).touch()
    if os.environ.get("CORRUPT"):
        data = json.loads(subprocess.check_output(["ffprobe", *args]))
        data["packets"][-1]["data_hash"] = "wrong"
        print(json.dumps(data))
        sys.exit()
os.execvp("ffprobe", ["ffprobe", *args])
""")
    mux = root / "mux"
    mux.write_text("""#!/bin/sh
for arg do
  case "$arg" in
    *.ffconcat|*.mp4|*.mov|*.mkv) test -f "$arg" || exit 90 ;;
    concat) exit 91 ;;
  esac
done
exec ffmpeg "$@"
""")
    for tool in (probe, mux):
        tool.chmod(0o755)
    observed = root / "observed"
    env = dict(os.environ, SPOOLCUT_EGUI_FFPROBE=str(probe),
               SPOOLCUT_EGUI_FFMPEG=str(mux), OBSERVED=str(observed))
    project = root / "cuts.json"
    for name, sources, mode in [
        ("joined", [ROOT / f"tests/media/export-{key}.mp4" for key in "ab"], ["--video-only"]),
        ("reordered", [ROOT / "fixtures/cfr-avc.mp4"] * 2, ["--copy"]),
    ]:
        # Begin mid-source, switch inputs, then repeat the first cut.
        clips = [("a", 24000), ("b", 0), ("a", 24000)]
        project.write_text(json.dumps({
            "sources": dict(zip("ab", map(str, sources))),
            "clips": [dict(source=k, in_pts=t, out_pts=t + 24000) for k, t in clips],
        }))
        a, b = map(packets, sources)
        selected = a[24:48] + b[:24] + a[24:48]
        for ext in ("mp4", "mov", "mkv"):
            output = root / f"{name}.{ext}"
            observed.unlink(missing_ok=True)
            args = [app, "export", project, output, *mode]
            subprocess.run(args, check=True, env=env, timeout=90)
            assert observed.exists() and not list(root.glob(".spoolcut-*"))
            actual = packets(output)
            assert [p["data_hash"] for p in actual] == [p["data_hash"] for p in selected]
            for i, packet in enumerate(actual):
                local = int(selected[i]["pts"]) - clips[i // 24][1]
                expected = i // 24 + local / 24000
                assert abs(float(packet["pts_time"]) - expected) <= 0.001
            if name == "joined" and ext == "mp4":
                assert [(int(p["pts"]), int(p["dts"]), int(p["duration"])) for p in actual] == [
                    (t, t, round((i + 1) * 1e6 / 24) - t)
                    for i in range(72) for t in [round(i * 1e6 / 24)]
                ]
            output.unlink()
        result = subprocess.run(args, capture_output=True, env=dict(env, CORRUPT="1"), timeout=90)
        assert result.returncode == 1 and b"payload or framing changed" in result.stderr, result
        assert not output.exists() and not list(root.glob(".spoolcut-*"))

    # Both fixtures contain 48 kHz mono audio. Reverse two seconds so
    # the first AAC frame is delayed and the join has a real gap.
    def pcm(path):
        return subprocess.check_output([
            "ffmpeg", "-v", "error", "-i", path, "-map", "0:a", "-f", "s24le", "-",
        ])

    replacement = root / "replacement.wav"
    subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i",
                    "sine=frequency=330:sample_rate=44100:duration=2",
                    "-c:a", "pcm_s24le", replacement], check=True)
    for name, source, flags, ext in [
        ("aac", "avc-aac.mp4", ["--copy"], "mkv"),
        ("delayed", "avc-aac.mp4", ["--copy"], "mp4"),
        ("pcm", "hevc-pcm.mov", ["--copy"], "mov"),
        ("default", "avc-aac.mp4", [], "mkv"),
        ("replacement", "avc-aac.mp4", ["--replace", replacement], "mkv"),
        ("rendered", "avc-aac.mp4", ["--encode-pcm"], "mov"),
        ("smooth", "avc-aac.mp4", ["--pcm", "--smooth-audio-cuts"], "mov"),
    ]:
        source = ROOT / "fixtures" / source
        project.write_text(json.dumps({
            "sources": {"a": str(source)},
            "clips": [dict(source="a", in_pts=t, out_pts=t + 24000) for t in (24000, 0)],
        }))
        output = root / f"{name}.{ext}"
        observed.unlink(missing_ok=True)
        subprocess.run([app, "export", project, output, *flags], check=True, timeout=90,
                       env=env if "--copy" in flags else dict(env, TRACK="1"))
        assert observed.exists() and not list(root.glob(".spoolcut-*"))
        video = packets(source)
        assert [p["data_hash"] for p in packets(output)] == [
            p["data_hash"] for p in video[24:48] + video[:24]
        ]
        if name in ("aac", "delayed"):
            original = packets(source, "a:0")
            expected = [(p["data_hash"], p["pts"] - t + i * 48000)
                        for i, t in enumerate((48000, 0)) for p in original
                        if t <= p["pts"] and p["pts"] + 1024 <= t + 48000]
            actual = packets(output, "a:0")
            assert [p["data_hash"] for p in actual] == [h for h, _ in expected]
            assert not actual[0].get("side_data_list")
            for packet, (_, sample) in zip(actual, expected):
                assert abs(float(packet["pts_time"]) * 48000 - sample) <= (25 if ext == "mkv" else 0.1)
        elif name == "replacement":
            assert pcm(output) == pcm(replacement)
        elif name in ("default", "pcm", "smooth"):
            raw = pcm(source)
            size = 48000 * 3
            expected = raw[size:2*size] + raw[:size]
            actual = pcm(output)
            if name == "smooth":
                assert actual[size-3:size+3] == bytes(6)
                assert actual[:size-720] == expected[:size-720]
                assert actual[size+720:] == expected[size+720:]
            else:
                assert actual == expected


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="direct ü ") as directory:
        check(Path(sys.argv[1]).resolve(), Path(directory))
    print("Direct video, AAC, PCM, staging and verification rejection passed")
