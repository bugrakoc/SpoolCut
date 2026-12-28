"""Compare the relocated packages with identical inputs and reversed cuts."""
from fractions import Fraction
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def read(*args):
    return subprocess.check_output(args, timeout=120)


def observe(path):
    probe = json.loads(read("ffprobe", "-v", "error", "-show_packets", "-show_data_hash",
                            "sha256", "-show_streams", "-show_format", "-show_chapters",
                            "-of", "json", path))
    assert not probe["chapters"]
    tags = {k.lower(): v for k, v in probe["format"].get("tags", {}).items()}
    assert not tags.keys() & {"title", "artist", "comment"}
    result = {}
    for stream in probe["streams"]:
        kind = stream["codec_type"]
        assert kind not in result
        packets = [p for p in probe["packets"] if p["stream_index"] == stream["index"]]
        result[kind] = [(p.get("pts"), p.get("dts"), p.get("duration"), p["data_hash"])
                        for p in packets]
        result[kind + "_format"] = stream["codec_name"], stream["time_base"]
        if kind == "audio":
            pcm = read("ffmpeg", "-v", "error", "-i", path, "-map", "0:a", "-f", "s24le", "-")
            # The direct writer uses 1024-sample PCM chunks. The reference
            # can repacketize them. Check each clock against sample offsets.
            if stream["codec_name"] == "pcm_s24le":
                tick = Fraction(stream["time_base"])
                samples = 0
                for packet in packets:
                    assert packet["pts"] == packet["dts"]
                    assert abs(packet["pts"] * tick - Fraction(samples, 48000)) <= tick / 2
                    samples += int(packet["size"]) // (3 * stream["channels"])
                assert samples == 96000
            result["decoded"] = (len(pcm) // (3 * stream["channels"]), hashlib.sha256(pcm).hexdigest())
    return result


def check(root, bins):
    source = root / "fixture.mp4"
    read("ffmpeg", "-v", "error", "-i", Path(__file__).parent / "media/export-a.mp4",
         "-f", "lavfi", "-i", "sine=frequency=880:sample_rate=48000:duration=3",
         "-c:v", "copy", "-video_track_timescale", "24000", "-c:a", "aac", source)
    project = root / "cuts.json"
    project.write_text(json.dumps({
        "sources": {"a": str(source)},
        "clips": [dict(source="a", in_pts=start, out_pts=start + 24000) for start in (24000, 0)],
    }))
    commands = [b / "spoolcut-cli.exe" if os.name == "nt" else b.parent / "AppRun" for b in bins]
    commands = [[exe] if os.name == "nt" else [exe, "--cli"] for exe in commands]
    plans = [json.loads(read(*cmd, "plan", project)) for cmd in commands]
    assert plans[0]["clips"] == plans[1]["clips"] and all(p["duration_us"] == 2000000 for p in plans)
    original = observe(source)
    for ext, flags in [("mp4", ["--video-only"]), ("mkv", ["--copy"]),
                       ("mkv", []), ("wav", ["--audio-only-pcm"])]:
        outputs = []
        for index, cmd in enumerate(commands):
            path = root / f"{index}.{ext}"
            read(*cmd, "export", project, path, *flags)
            outputs.append(observe(path))
            path.unlink()
        ref, actual = outputs
        for field in ref.keys() | actual.keys():
            if field == "audio" and ref["audio_format"][0] == "pcm_s24le":
                print("PCM packets", len(ref[field]), len(actual[field]))
                continue
            assert ref.get(field) == actual.get(field), (ext, flags, field)
        for kind in ("video", "audio"):
            if kind not in actual or (kind == "audio" and flags != ["--copy"]):
                continue
            ranges = [clip[kind + "_packets"] for clip in plans[1]["clips"]]
            expected = [p[3] for r in ranges for p in original[kind][r["start"]:r["end"]]]
            assert [p[3] for p in actual[kind]] == expected, kind
        if ext == "wav" or not flags:
            assert actual["decoded"][0] == 96000
        print(ext, flags, len(actual.get("video", [])), actual.get("decoded"), flush=True)


if __name__ == "__main__":
    bins = [Path(arg).resolve() for arg in sys.argv[1:]]
    if os.name == "nt":
        os.environ["PATH"] = str(bins[1]) + os.pathsep + os.environ["PATH"]
    with tempfile.TemporaryDirectory() as directory:
        check(Path(directory), bins)
