# SPDX-License-Identifier: GPL-3.0-only
"""Verify native stream-copy behavior, packet identity and failure handling."""

import argparse
import contextlib
import json
import os
import re
import shlex
import shutil
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import time
from decimal import Decimal
from fractions import Fraction
from unittest.mock import patch


def run(*args, cwd=None, failure=None, timeout=45):
    command = [os.fspath(arg) for arg in args]
    result = subprocess.run(command, cwd=cwd, capture_output=True, timeout=timeout)
    error = result.stderr.decode("utf-8", errors="replace")
    if failure is None:
        assert result.returncode == 0, (command, result.returncode, error)
    else:
        assert result.returncode == 1 and failure in error, (command, result.returncode, error)
    return result.stdout


def copy_export(cli, project, target, **kwargs):
    """Stream-copy parity scenarios request the original compressed packets."""
    return run(cli, "export", project, target, "--copy", **kwargs)


def fixture(path, codec, variant, time_scale, *, open_gop=False, sample_rate=48000):
    avc = codec in {"avc", "vfr"}
    rate = "25" if avc else "30000/1001"
    encoder, tag = ("libx264", "avc1") if avc else ("libx265", "hvc1")
    args = [
        "-nostdin", "-v", "error", "-f", "lavfi", "-i", f"testsrc2=size=96x64:rate={rate}:duration=3",
        "-f", "lavfi", "-i", f"sine=frequency={440 + 440 * variant}:sample_rate={sample_rate}:duration=3",
        "-c:v", encoder, "-tag:v", tag, "-threads:v", "1",
    ]
    options = f"keyint=16:min-keyint=16:scenecut=0:open-gop={int(open_gop)}:bframes={0 if codec == 'vfr' else 2}"
    if not avc:
        options += ":pools=none:frame-threads=1:log-level=error"
    args += ["-x264-params" if avc else "-x265-params", options]
    video_filter = f"trim=end_frame=64,hue=h={variant * 90}"
    if codec == "vfr":
        video_filter += ",setpts=N+floor((N+8)/16)"
    if codec == "main10":
        args += ["-pix_fmt", "yuv420p10le", "-profile:v", "main10"]
    run(
        "ffmpeg", *args, "-fps_mode", "vfr", "-vf", video_filter, "-c:a", "aac", "-ac", "2",
        "-video_track_timescale", str(time_scale), "-movflags", "+faststart", path,
    )


def probe(path, *args):
    return json.loads(run("ffprobe", "-v", "error", *args, "-of", "json", "-i", path))


def packets(path, stream):
    return probe(
        path, "-select_streams", stream, "-show_packets", "-show_data_hash", "sha256",
        "-show_entries", "packet=pts,pts_time,dts,duration,flags,data_hash",
    )["packets"]


def frames(path, *, threads="1", timeout=45):
    decoded = run(
        "ffmpeg", "-nostdin", "-v", "error", "-xerror", "-threads", threads, "-i", path,
        "-map", "0:v:0", "-fps_mode", "passthrough", "-threads", "1", "-f", "framemd5", "-", timeout=timeout,
    )
    return [line.rsplit(b",", 1)[-1].strip() for line in decoded.splitlines() if not line.startswith(b"#")]


def cli_json(cli, *args, cwd=None):
    return json.loads(run(cli, *args, cwd=cwd))


def save_project(path, sources, clips, *, fps=None):
    data = {"sources": sources, "clips": clips}
    if fps is not None:
        fps = Fraction(fps)
        data["timeline_fps"] = {"mode": "manual", "rate": f"{fps.numerator}/{fps.denominator}"}
    path.write_text(json.dumps(data, ensure_ascii=False), encoding="utf-8")


def clip(source, start, end):
    return {"source": source, "in_pts": start, "out_pts": end}


def selected(items, bounds):
    return items[bounds["start"]:bounds["end"]]


# Compare decoded pictures as well as compressed packet hashes and clocks.
# The expected selection is independently assembled from source fixtures.
def verify_output(output, plan, source_packets, expected_frames, aligned):
    frame_hashes = frames(output)
    assert frame_hashes == expected_frames, output
    actual = [packets(output, stream) for stream in ("v:0", "a:0")]
    offsets = [0, 0]
    av_offsets = []
    for entry in plan["clips"]:
        video, audio = source_packets[entry["source"]]
        selected_video = selected(video, entry["video_packets"])
        selected_audio = selected(audio, entry["audio_packets"])
        start = Decimal(entry["timeline_start_us"]) / 1_000_000
        duration = Decimal(entry["duration_us"]) / 1_000_000
        source_start = Decimal(selected_video[0]["pts_time"])
        video_start = Decimal(actual[0][offsets[0]]["pts_time"])
        audio_start = Decimal(actual[1][offsets[1]]["pts_time"])
        assert "K" in actual[0][offsets[0]]["flags"]
        assert abs(video_start - start) < Decimal("0.001")
        if aligned:
            assert abs(audio_start - video_start) < Decimal("0.001")
        av_offsets.append(audio_start - video_start)
        aac_frame = Decimal(1024) / 48000
        assert start - Decimal("0.001") <= audio_start < start + aac_frame + Decimal("0.001")

        for stream, expected in enumerate((selected_video, selected_audio)):
            count = len(expected)
            copied = actual[stream][offsets[stream]:offsets[stream] + count]
            assert len(copied) == count
            if stream == 1:
                assert Decimal(copied[-1]["pts_time"]) + aac_frame <= start + duration + Decimal("0.001")
            for before, after in zip(expected, copied, strict=True):
                assert before["data_hash"] == after["data_hash"], (output, entry, before, after)
                delta = Decimal(after["pts_time"]) - (Decimal(before["pts_time"]) - source_start + start)
                assert abs(delta) <= Decimal("0.001001"), (output, entry, before, after)
            offsets[stream] += count

    # Reject unselected trailing packets, not just mismatches in the prefix.
    assert offsets == list(map(len, actual))
    info = probe(output, "-show_entries", "format=duration:stream=profile:stream_disposition=default")
    assert len(info["streams"]) == 2
    assert all(stream["disposition"]["default"] == 1 for stream in info["streams"])
    duration = Decimal(info["format"]["duration"])
    assert abs(duration - Decimal(plan["duration_us"]) / 1_000_000) <= Decimal("0.002")
    print(f"{output.name}: {len(frame_hashes)} frames, packets {offsets}, {duration} s, A/V offsets {av_offsets}")
    return frame_hashes, actual, info, av_offsets


def sequence(case, root, cli, core_tests):
    # Distinct payloads, same decoder configuration. Include apostrophe, Unicode, space and leading dash.
    a = root / "A's kamera görüntüsü.mp4"
    b = root / "-B camera file.mp4"
    scales = (30000, 90000) if case in {"hevc", "main10"} else (12800, 12800)
    fixture(a, case, 0, scales[0])
    fixture(b, case, 1, scales[1])
    ia, ib = [cli_json(cli, "inspect", source) for source in (a, b)]
    a_cuts, b_cuts = ia["safe_in_pts"], ib["safe_in_pts"]
    assert len(a_cuts) == len(b_cuts) == 4
    gop = 2 if case == "vfr" else 3
    end = a_cuts[3] if case == "vfr" else ia["video_end_pts"]

    project = root / "kurgu ğ.json"
    save_project(project, {"a": a.name, "b": b.name}, [
        clip("a", a_cuts[0], a_cuts[1]), clip("b", b_cuts[1], b_cuts[2]), clip("a", a_cuts[gop], end),
    ])
    elsewhere = root / "different cwd"
    elsewhere.mkdir()
    plan = cli_json(cli, "plan", project, cwd=elsewhere)
    expected_us = {"avc": 1920000, "hevc": 1601600, "main10": 1601600, "vfr": 2040000}[case]
    assert abs(plan["duration_us"] - expected_us) <= 1
    assert [entry["source"] for entry in plan["clips"]] == ["a", "b", "a"]

    if case == "avc":
        long_dir = root / "export # çığ ' space"
        for _ in range(5):
            long_dir /= "long directory component with spaces and unicode ş"
        long_dir.mkdir(parents=True)
        destination = long_dir / "birleşik video.mkv"
        if core_tests is None:
            copy_export(cli, project, destination)
        else:
            run(core_tests, project, destination)
        assert destination.is_file(), destination

    a_frames, b_frames = frames(a), frames(b)
    expected = a_frames[:16] + b_frames[16:32] + a_frames[16 * gop:16 * (gop + 1)]
    source_packets = {
        source: [packets(path, stream) for stream in ("v:0", "a:0")]
        for source, path in (("a", a), ("b", b))
    }
    output = root / f"{case}.mkv"
    copy_export(cli, project, output, cwd=elsewhere)
    summary = verify_output(output, plan, source_packets, expected, aligned=case == "avc")
    if case == "main10":
        assert summary[2]["streams"][0]["profile"] == "Main 10"


def mixed_containers(root, cli):
    for codec in ("avc", "main10", "vfr"):
        a = root / f"{codec} ü source.mp4"
        b = root / f"{codec} ü source.mkv"
        c = root / f"{codec} ü source.mov"
        fixture(a, codec, 0, 30000)
        run("ffmpeg", "-v", "error", "-i", a, "-c", "copy", b)
        fixture(c, codec, 1, 90000)
        inputs = (a, b, c)
        media = {file.name: cli_json(cli, "inspect", file) for file in inputs}
        project = root / f"{codec} mixed.json"
        save_project(project, {file.name: file.name for file in inputs}, [
            clip(a.name, *media[a.name]["safe_in_pts"][:2]),
            clip(b.name, *media[b.name]["safe_in_pts"][1:3]),
            clip(c.name, *media[c.name]["safe_in_pts"][2:4]),
        ])
        plan = cli_json(cli, "plan", project)
        source_packets = {file.name: [packets(file, stream) for stream in ("v:0", "a:0")] for file in inputs}
        expected = frames(a)[:16] + frames(b)[16:32] + frames(c)[32:48]
        for extension in ("mkv", "mp4", "mov"):
            output = root / f"{codec} mixed export.{extension}"
            copy_export(cli, project, output)
            verify_output(output, plan, source_packets, expected, aligned=False)

    aac_roundtrip(root, cli)


def aac_roundtrip(root, cli):
    source = root / "AAC source.mp4"
    fixture(source, "hevc", 0, 30000)
    cuts = cli_json(cli, "inspect", source)["safe_in_pts"]
    # A first packet at zero takes the non-fragmented ISO join path.
    # A repeated cut leaves an AAC gap at the join. The last complete
    # packet must remain visible through the output edit list.
    aligned = root / "zero offset.json"
    save_project(aligned, {"a": source.name}, [clip("a", *cuts[:2])] * 2)
    bounds = cli_json(cli, "plan", aligned)["clips"][0]["audio_packets"]
    original = selected(packets(source, "a:0"), bounds)
    assert Decimal(original[0]["pts_time"]) == 0
    for extension in ("mp4", "mov"):
        output = root / f"zero offset.{extension}"
        copy_export(cli, aligned, output)
        assert [p["data_hash"] for p in packets(output, "a:0")] == [
            p["data_hash"] for p in original
        ] * 2

    project = root / "two cuts.json"
    save_project(project, {"a": source.name},
                 [clip("a", *cuts[1:3]), clip("a", *cuts[2:4])])
    for extension in ("mkv", "mov", "mp4"):
        output = root / f"with AAC cut gap.{extension}"
        copy_export(cli, project, output)
        info = cli_json(cli, "inspect", output)
        assert info["audio_codec"] == "aac"
        assert len(info["safe_in_pts"]) == 2
        audio = packets(output, "a:0")
        assert max(Decimal(after["pts_time"]) - Decimal(before["pts_time"])
                   for before, after in zip(audio, audio[1:])) > Decimal("0.04")

        roundtrip = root / f"roundtrip {extension}.json"
        save_project(roundtrip, {"a": output.name},
                     [clip("a", info["safe_in_pts"][0], info["video_end_pts"])])
        copied = root / f"copied {extension}.mp4"
        copy_export(cli, roundtrip, copied)
        for track in ("v:0", "a:0"):
            assert [p["data_hash"] for p in packets(output, track)] == [
                p["data_hash"] for p in packets(copied, track)
            ]
        if extension == "mp4" and os.name != "nt":
            # Under a short probe, the container still provides the AAC
            # config, while FFprobe can omit the decoded profile.
            ffprobe = shutil.which("ffprobe")
            assert ffprobe
            wrapper = root / "short-probe"
            wrapper.write_text(
                f'#!/bin/sh\ncase " $* " in *" -show_streams "*) set -- -probesize 32 -analyzeduration 1 "$@";; esac\n'
                f'exec {shlex.quote(ffprobe)} "$@"\n', encoding="utf-8",
            )
            wrapper.chmod(0o755)
            previous = os.environ.get("SPOOLCUT_FFPROBE")
            os.environ["SPOOLCUT_FFPROBE"] = str(wrapper)
            try:
                assert cli_json(cli, "inspect", output)["audio_codec"] == "aac"
            finally:
                if previous is None:
                    del os.environ["SPOOLCUT_FFPROBE"]
                else:
                    os.environ["SPOOLCUT_FFPROBE"] = previous

    if os.name != "nt":
        aac_fragment_tail(root, cli, source, cuts)


def aac_fragment_tail(root, cli, source, cuts):
    probe_tool = os.environ.get("SPOOLCUT_FFPROBE") or shutil.which("ffprobe")
    # Corrupt the actual fragment after probing. Direct remuxing no longer
    # invokes an FFmpeg join command whose bitstream filter we can replace.
    ffprobe = root / "tail-ffprobe"
    ffprobe.write_text(f"#!{sys.executable}\nexecutable = {probe_tool!r}\n" + """
import json, os, subprocess, sys
from pathlib import Path

args = sys.argv[1:]
path = Path(args[-1])
staged = path.name in ('output.mp4', 'output.mov')
if (staged or path.name.startswith('full tail ')) and '-show_packets' in args:
    data = json.loads(subprocess.check_output([executable, *args]))
    audio = [p for p in data['packets'] if p['stream_index'] == 1]
    for p in audio[-1:] if staged else audio:
        p.pop('duration', None)
    if staged and os.environ.get('SPOOLCUT_TEST_SHORT_TAIL'):
        # These fixtures have one run per track and audio last in each
        # fragment. Patch its duration field or the inherited tfhd default.
        buf = bytearray(path.read_bytes())
        word = lambda i: int.from_bytes(buf[i:i+4], 'big')
        header = buf.rindex(b'tfhd') + 4
        run = buf.index(b'trun', header) + 4
        assert word(header + 4) == 2 and word(header) & 11 == 8
        flags = word(run)
        offset = header + 8
        if flags & 0x100:
            stride = 4 * (flags & 0xf00).bit_count()
            offset = run + 8 + 4 * (flags & 5).bit_count() + (word(run+4)-1) * stride
        assert word(offset) == 1024
        buf[offset:offset+4] = (512).to_bytes(4, 'big')
        path.write_bytes(buf)
    print(json.dumps(data))
    sys.exit(0)
os.execv(executable, [executable, *args])
""", encoding="utf-8")
    ffprobe.chmod(0o755)
    project = root / "fragment tail.json"
    for count, ranges in enumerate(((cuts[1:3],), (cuts[1:3], cuts[2:4])), 1):
        save_project(project, {"a": source.name}, [clip("a", *bounds) for bounds in ranges])
        plan = cli_json(cli, "plan", project)
        audio_ranges = [entry["audio_packets"] for entry in plan["clips"]]
        audio_count = sum(bounds["end"] - bounds["start"] for bounds in audio_ranges)
        for extension in ("mp4", "mov"):
            complete = root / f"full tail {count}.{extension}"
            shortened = root / f"short tail {count}.{extension}"
            with patch.dict(os.environ, SPOOLCUT_FFPROBE=str(ffprobe)):
                copy_export(cli, project, complete)
                assert len(packets(complete, "a:0")) == audio_count
                info = cli_json(cli, "inspect", complete)
                reimport = root / "fragment tail reimport.json"
                save_project(reimport, {"a": complete.name},
                             [clip("a", info["safe_in_pts"][0], info["video_end_pts"])])
                copied = root / f"copied tail {count}.{extension}"
                copy_export(cli, reimport, copied)
                for track in ("v:0", "a:0"):
                    assert [p["data_hash"] for p in packets(complete, track)] == [
                        p["data_hash"] for p in packets(copied, track)
                    ]
                with patch.dict(os.environ, SPOOLCUT_TEST_SHORT_TAIL=str(audio_count)):
                    copy_export(cli, project, shortened,
                        failure="verifying joined output: output trims the final AAC frame")
                assert not shortened.exists() and not list(root.glob(".spoolcut-*"))


def cover_art_roundtrip(root, cli):
    original = root / "cover source.mp4"
    fixture(original, "avc", 0, 25000)
    thumbnail = root / "cover.jpg"
    run("ffmpeg", "-v", "error", "-i", original, "-frames:v", "1", "-threads:v", "1", thumbnail)
    source = root / "with cover.mp4"
    run("ffmpeg", "-v", "error", "-i", original, "-i", thumbnail,
        "-map", "0:v:0", "-map", "0:a:0", "-map", "1:v:0", "-disposition:v:1", "attached_pic",
        "-c", "copy", source)
    tracks = probe(source, "-show_entries", "stream_disposition=attached_pic")["streams"]
    assert [track["disposition"]["attached_pic"] for track in tracks] == [0, 0, 1]
    cuts = cli_json(cli, "inspect", source)["safe_in_pts"]
    project = root / "with cover.json"
    save_project(project, {"a": source.name}, [clip("a", *cuts[1:3]), clip("a", *cuts[2:4])])
    plan = cli_json(cli, "plan", project)
    selected_packets = {"a": [packets(source, stream) for stream in ("v:0", "a:0")]}
    decoded = dict(zip(sorted(packet["pts"] for packet in selected_packets["a"][0]), frames(source), strict=True))
    expected = [decoded[pts] for entry in plan["clips"]
                for pts in sorted(packet["pts"] for packet in selected(selected_packets["a"][0], entry["video_packets"]))]
    for extension in ("mkv", "mov", "mp4"):
        output = root / f"trimmed without cover.{extension}"
        copy_export(cli, project, output)
        verify_output(output, plan, selected_packets, expected, aligned=False)


def pcm_samples(path):
    # Decode the packaged output as signed 24-bit PCM for a byte-exact check.
    return run("ffmpeg", "-nostdin", "-v", "error", "-xerror", "-i", path, "-map", "0:a:0",
               "-c:a", "pcm_s24le", "-f", "s24le", "-")


def pcm(root, cli):
    for codec in ("avc", "main10"):
        a = root / f"{codec} PCM ü source.mov"
        b = root / f"{codec} PCM ü source.mkv"
        encoder = ["-c:v", "libx264", "-x264-params", "keyint=17:min-keyint=17:scenecut=0:bframes=2"]
        if codec == "main10":
            encoder = ["-c:v", "libx265", "-pix_fmt", "yuv420p10le", "-x265-params",
                       "keyint=17:min-keyint=17:scenecut=0:bframes=2:open-gop=0:pools=none:frame-threads=1:log-level=error"]
        run("ffmpeg", "-nostdin", "-v", "error", "-f", "lavfi", "-i", "testsrc2=size=96x64:rate=25:duration=3",
            "-f", "lavfi", "-i", "aevalsrc=sin(1000*t)|sin(1500*t):s=48000:d=3",
            *encoder, "-threads:v", "1", "-c:a", "pcm_s24le", "-video_track_timescale", "12800", a)
        if codec == "main10":
            # Camera MOVs can fill in cadence hints in hvcC. FFmpeg clears
            # them when remuxing, while copying all parameter-set bytes.
            payload = bytearray(a.read_bytes())
            config = payload.index(b"hvcC\x01") + 4
            payload[config + 19:config + 21] = (25 * 256).to_bytes(2, "big")
            payload[config + 21] |= 0x40
            a.write_bytes(payload)
        run("ffmpeg", "-v", "error", "-i", a, "-c", "copy", b)
        ia, ib = [cli_json(cli, "inspect", path) for path in (a, b)]
        assert ia["audio_codec"] == ib["audio_codec"] == "pcm_s24le"
        project = root / f"{codec} PCM test.json"
        save_project(project, {"a": a.name, "b": b.name}, [
            clip("a", *ia["safe_in_pts"][1:3]), clip("b", *ib["safe_in_pts"][:2]),
        ])
        plan = cli_json(cli, "plan", project)
        assert [entry["pcm_samples"] for entry in plan["clips"]] == [
            {"start": 32640, "count": 32640}, {"start": 0, "count": 32640}
        ]
        audio = pcm_samples(a)
        expected_audio = audio[32640 * 6:65280 * 6] + audio[:32640 * 6]
        decoded = frames(a)
        expected_video = decoded[17:34] + decoded[:17]
        for extension in ("mkv", "mov"):
            output = root / f"{codec} PCM joined.{extension}"
            copy_export(cli, project, output)
            assert frames(output) == expected_video
            assert pcm_samples(output) == expected_audio
            metadata = probe(output, "-show_entries", "format=duration:stream=codec_name,start_time")
            assert abs(Decimal(metadata["format"]["duration"]) - Decimal("1.36")) <= Decimal("0.002")
            assert [stream["start_time"] for stream in metadata["streams"]] == ["0.000000", "0.000000"]
        output = root / f"{codec} PCM rejected.mp4"
        copy_export(cli, project, output, failure="24-bit PCM is supported in Matroska and QuickTime")
        assert not output.exists()
        assert not list(root.glob(".spoolcut-*"))

    aac = root / "AAC.mov"
    fixture(aac, "avc", 0, 12800)
    ia = cli_json(cli, "inspect", aac)
    save_project(project, {"a": aac.name, "b": b.name}, [
        clip("a", *ia["safe_in_pts"][:2]), clip("b", *ib["safe_in_pts"][:2]),
    ])
    run(cli, "plan", project, failure="(AAC-LC and PCM 24-bit)")


def video_fixture(path, codec, rate, *, vfr=False, sparse=False, constrained=False, tag=None, repeat_headers=False, level=None, bframes=2):
    tag = tag or ("avc1" if codec == "avc" else "hvc1")
    options = f"keyint=12:min-keyint=12:scenecut=0:open-gop=0:bframes={bframes}"
    if repeat_headers:
        options += ":repeat-headers=1"
    if codec == "avc":
        if constrained:
            options += ":nal-hrd=cbr:vbv-maxrate=1000:vbv-bufsize=1000:bitrate=1000"
        encoding = ["-c:v", "libx264", "-level:v", level or "4.2", "-x264-params", options]
    else:
        encoding = ["-c:v", "libx265", "-pix_fmt", "yuv420p10le", "-x265-params",
                    options + f":pools=none:frame-threads=1:log-level=error:level-idc={level or '4.1'}"]
    timing = []
    if vfr:
        # Keep the final GOP's reordered tail on consecutive ticks. Demuxers
        # can infer the last presented picture's duration from the decode gaps.
        expression = r"N+floor((min(N\,40)+1)/2)" if sparse else "N+floor((N+8)/16)"
        timing = ["-vf", f"setpts={expression}", "-fps_mode", "vfr"]
    run("ffmpeg", "-nostdin", "-v", "error", "-f", "lavfi", "-i", f"testsrc2=size=96x64:rate={rate}",
        "-frames:v", "48", "-threads", "1", *encoding, *timing, "-tag:v", tag, "-an", "-video_track_timescale", "120000", path)


def verify_video_seek(path, duration, *, threads="1", timeout=45):
    seek = ["-ss", f"{float(duration * Fraction(5, 9)):.6f}"]
    input_file = ["-i", path]
    data = []
    for order in (seek + input_file, input_file + seek):
        output = run("ffmpeg", "-nostdin", "-v", "error", "-xerror", "-threads", threads,
                     *order, "-map", "0:v:0", "-frames:v", "4", "-fps_mode", "passthrough",
                     "-threads", "1", "-f", "framemd5", "-", timeout=timeout)
        data.append([line.rsplit(b",", 1)[-1].strip()
                     for line in output.splitlines() if not line.startswith(b"#")])
    assert len(data[0]) == 4 and data[0] == data[1], (path, seek, data)


def playback_speed(root, cli):
    for codec, rate in (("avc", "30"), ("main10", "30000/1001"), ("avc", "60000/1001")):
        stem = f"{codec}-{rate.replace('/', '_')}"
        a = root / f"{stem} å.mp4"
        b = root / f"{stem} delayed.mov"
        c = root / f"{stem} ü.mkv"
        video_fixture(a, codec, rate)
        run("ffmpeg", "-v", "error", "-copyts", "-itsoffset", "3.125", "-i", a, "-c", "copy",
            "-avoid_negative_ts", "disabled", "-movie_timescale", "1000000", "-video_track_timescale", "90000", b)
        run("ffmpeg", "-v", "error", "-i", a, "-c", "copy", c)
        sources = {p.name: p.name for p in (a, b, c)}
        media = {p.name: cli_json(cli, "inspect", p) for p in (a, b, c)}
        assert not media[a.name]["audio_codec"] and media[b.name]["safe_in_pts"][0] > 0
        project = root / f"{stem}.json"
        offsets = [0, 1, 2, 3]
        files = [a, b, c, a]
        effective_rate = min(Fraction(rate) * 2, Fraction(60))
        clips = []
        for f, gop in zip(files, offsets, strict=True):
            points = media[f.name]["safe_in_pts"] + [media[f.name]["video_end_pts"]]
            assert len(points) == 5
            clips.append(clip(f.name, *points[gop:gop+2]))
        save_project(project, sources, clips, fps=effective_rate)
        plan = cli_json(cli, "plan", project)
        clock = Fraction(0)
        expected_pts = []
        hashes = []
        decoded = []
        for f, gop, entry in zip(files, offsets, plan["clips"], strict=True):
            assert abs(entry["timeline_start_us"] - round(clock * 1_000_000)) <= 1
            data = selected(packets(f, "v:0"), entry["video_packets"])
            ordered = sorted(p["pts"] for p in data)
            expected_pts.extend(clock + ordered.index(p["pts"]) / effective_rate for p in data)
            hashes.extend(p["data_hash"] for p in data)
            decoded.extend(frames(f)[12*gop:12*(gop+1)])
            clock += 12 / effective_rate
        assert abs(plan["duration_us"] - round(clock * 1_000_000)) <= 1
        for ext in ("mkv", "mp4", "mov"):
            output = root / f"{stem} export.{ext}"
            copy_export(cli, project, output)
            result = packets(output, "v:0")
            assert [p["data_hash"] for p in result] == hashes
            assert frames(output) == decoded
            tolerance = Fraction(1, 1000 if ext == "mkv" else 50000)
            for actual, pts in zip(result, expected_pts, strict=True):
                assert abs(Fraction(actual["pts_time"]) - pts) <= tolerance
            metadata = probe(output, "-show_entries", "stream=codec_type:format=duration")
            assert metadata["streams"] == [{"codec_type": "video"}]
            assert abs(Fraction(metadata["format"]["duration"]) - clock) <= tolerance
            verify_video_seek(output, clock)
            print(f"{output.name}: {len(decoded)} identical decoded frames at {effective_rate} fps")

        # A 60-to-30 or 30-to-15 remux keeps the same decoder configuration.
        # Join its now-different native rate with a compatible original clip.
        save_project(project, sources, [clips[0]], fps=Fraction(rate) / 2)
        slow = root / f"{stem} slow source.mp4"
        copy_export(cli, project, slow)
        slow_info = cli_json(cli, "inspect", slow)
        save_project(project, {**sources, slow.name: slow.name}, [
            clips[0],
            clip(slow.name, slow_info["safe_in_pts"][0], slow_info["video_end_pts"]),
        ], fps=Fraction(rate) / 2)
        joined = root / f"{stem} mixed native rates.mp4"
        copy_export(cli, project, joined)
        first = frames(a)[:12]
        assert frames(joined) == first + first

        # 2,001 half-rate cuts exercise fractional cumulative timing.
        save_project(project, sources, [clips[0]] * 2001, fps=Fraction(rate) / 2)
        total = cli_json(cli, "plan", project)["duration_us"]
        assert abs(total - round(2001 * 24 * 1_000_000 / Fraction(rate))) <= 2

    # Default copy cannot change an audio source's speed or combine audio
    # clips with video-only ones. Unsupported values fail before probing.
    with_audio = root / "avc audible.mp4"
    fixture(with_audio, "avc", 0, 12800)
    info = cli_json(cli, "inspect", with_audio)
    audio_clip = clip(with_audio.name, *info["safe_in_pts"][:2])
    sources[with_audio.name] = with_audio.name
    save_project(project, sources, [audio_clip], fps=50)
    run(cli, "plan", project, failure="video-only source")
    save_project(project, sources, [clips[0], audio_clip], fps=30)
    run(cli, "plan", project, failure="separate timelines")
    save_project(project, sources, [dict(clips[0], speed_percent=75)])
    run(cli, "plan", project, failure="speed_percent must be")

    output = root / "existing.mov"
    output.write_bytes(b"original")
    save_project(project, sources, clips)
    copy_export(cli, project, output, failure="output already exists")
    assert output.read_bytes() == b"original"
    assert not list(root.glob(".spoolcut-*"))

    for name, options, reason in (
        ("hrd.mp4", {"constrained": True}, "codec timing or HRD"),
    ):
        source = root / name
        video_fixture(source, "avc", "30", **options)
        metadata = cli_json(cli, "inspect", source)
        entry = clip(source.name, *metadata["safe_in_pts"][:2])
        save_project(project, {source.name: source.name}, [entry], fps=25)
        run(cli, "plan", project, failure=reason)

    # A low declaration can be preserved on both a slowdown and an
    # acceleration when the full selection fits its budgets.
    for codec in ("avc", "main10"):
        source = root / f"{codec}-low-level.mp4"
        video_fixture(source, codec, "25", level="2")
        metadata = cli_json(cli, "inspect", source)
        entry = clip("v", *metadata["safe_in_pts"][:2])
        save_project(project, {"v": source.name}, [entry], fps=Fraction(25, 2))
        lowered = root / f"{codec}-low-level-half.mp4"
        copy_export(cli, project, lowered)
        assert frames(lowered) == frames(source)[:12]
        save_project(project, {"v": source.name}, [entry], fps=30)
        unchanged = cli_json(cli, "plan", project)
        assert "output_video_declaration" not in unchanged, unchanged

    # The old schema migrates only when its effective rates already agree.
    source = root / "legacy.mp4"
    video_fixture(source, "avc", "25")
    metadata = cli_json(cli, "inspect", source)
    entry = clip("v", *metadata["safe_in_pts"][:2])
    half = dict(entry, speed_percent=50)
    save_project(project, {"v": source.name}, [half, half])
    before = project.read_bytes()
    migrated = cli_json(cli, "plan", project)
    assert migrated["timeline_fps"] == {"numerator": 25, "denominator": 2}
    assert migrated["clips"][0]["playback_ratio"] == "1/2"
    assert project.read_bytes() == before
    save_project(project, {"v": source.name}, [entry, half])
    run(cli, "plan", project, failure="without changing playback speed")


def rational_rates(root, cli):
    pairs = ((120, 240), (240, 240), (240, 120), (25, 30), (24, 25), (50, 30), (60, 24), (60, 25), (60, 30), (30, 60),
             ("30000/1001", 30), (30, "30000/1001"),
             ("60000/1001", 60), (60, "60000/1001"), (25, "24000/1001"),
             (25, "50000/1001"), (25, "25000/1999"))
    files = {}
    project = root / "rational.json"
    for native, target in pairs:
        if native not in files:
            source = root / ("source-" + str(native).replace("/", "_") + ".mp4")
            video_fixture(source, "avc", str(native))
            files[native] = source, cli_json(cli, "inspect", source)
        source, meta = files[native]
        rate = Fraction(native)
        nominal = meta["nominal_frame_rate"]
        assert rate == Fraction(nominal["numerator"], nominal["denominator"]), meta
        entry = clip("v", *meta["safe_in_pts"][:2])
        save_project(project, {"v": source.name}, [entry, entry], fps=target)
        plan = cli_json(cli, "plan", project)
        ratio = Fraction(target) / rate
        assert plan["clips"][0]["playback_ratio"] == f"{ratio.numerator}/{ratio.denominator}"
        output = root / ("ratio-" + str(native).replace("/", "_") + "-" + str(target).replace("/", "_") + ".mp4")
        copy_export(cli, project, output)
        assert frames(output) == frames(source)[:12] * 2
        expected = [Fraction(i) / Fraction(target) for i in range(24)]
        actual = sorted(Fraction(p["pts_time"]) for p in packets(output, "v:0"))
        assert all(abs(a - b) <= Fraction(2, 1_000_000) for a, b in zip(actual, expected, strict=True))
        if target == 240:
            # Exercise both native and conformed high-rate clocks. MKV's
            # millisecond time base quantizes the 1/240 s packet intervals.
            original = [p["data_hash"] for p in packets(source, "v:0")[:12]] * 2
            for ext in ("mp4", "mov", "mkv"):
                destination = output.with_suffix("." + ext)
                if destination != output:
                    copy_export(cli, project, destination)
                result = packets(destination, "v:0")
                assert [p["data_hash"] for p in result] == original
                times = sorted(Fraction(p["pts_time"]) for p in result)
                tolerance = Fraction(1, 1000 if ext == "mkv" else 50000)
                assert all(abs(a - b) <= tolerance for a, b in zip(times, expected, strict=True))
    source, meta = files[25]
    for rate in ("9999/1000", "50001/1000"):
        save_project(project, {"v": source.name}, [clip("v", *meta["safe_in_pts"][:2])], fps=rate)
        run(cli, "plan", project, failure="0.4× to 2×")
    a, ia = files[25]
    same_codec = root / "25 conformed to 30.mp4"
    save_project(project, {"a": a.name}, [clip("a", *ia["safe_in_pts"][:2])], fps=30)
    copy_export(cli, project, same_codec)
    ib = cli_json(cli, "inspect", same_codec)
    save_project(project, {"a": a.name, "b": same_codec.name},
                 [clip("a", *ia["safe_in_pts"][:2]), clip("b", ib["safe_in_pts"][0], ib["video_end_pts"])])
    run(cli, "plan", project, failure="without changing playback speed")



def promotion_fixture(path, size, level, *, avc=False, high=False, bitrate=11, vbv=12000, bframes=0):
    if avc:
        encoder = ["-c:v", "libx264", "-preset", "veryfast", "-level:v", level, "-x264-params",
                   "keyint=12:min-keyint=12:scenecut=0:open-gop=0:bframes=2", "-tag:v", "avc1"]
    else:
        encoder = ["-c:v", "libx265", "-preset", "ultrafast", "-pix_fmt", "yuv420p10le",
                   "-b:v", f"{bitrate}M", "-x265-params",
                   f"keyint=12:min-keyint=12:scenecut=0:open-gop=0:bframes={bframes}:pools=none:"
                   f"frame-threads=1:log-level=error:level-idc={level}:high-tier={int(high)}:"
                   f"vbv-maxrate={vbv}:vbv-bufsize={vbv}:hrd=0:info=0", "-tag:v", "hvc1"]
    pattern = f"testsrc2=size={size}:rate=25"
    if not avc:
        pattern += ",noise=alls=14:allf=t+u:all_seed=729"
    run("ffmpeg", "-nostdin", "-v", "error", "-f", "lavfi", "-i", pattern,
        "-frames:v", "24", "-threads", "2", *encoder, "-an", "-video_track_timescale", "120000", path,
        timeout=90)


def codec_headers(path, *, avc=False):
    info = probe(path, "-select_streams", "v:0", "-show_data", "-show_entries",
                 "stream=extradata,bit_rate,profile")["streams"][0]
    extra = bytes.fromhex("".join(line.split(": ", 1)[1].split("  ", 1)[0]
                                for line in info["extradata"].splitlines() if ": " in line))
    trace = subprocess.run(["ffmpeg", "-nostdin", "-v", "info", "-xerror", "-i", os.fspath(path), "-map", "0:v:0",
                            "-c", "copy", "-bsf:v", "trace_headers", "-frames:v", "1", "-f", "null", "-"],
                           capture_output=True, check=True, timeout=20).stderr.decode(errors="replace")

    def fields(name):
        return {int(x) for x in re.findall(r"\b" + name + r"\s+[01]+\s+=\s+(\d+)", trace)}

    level = extra[3 if avc else 12]
    assert fields("level_idc" if avc else "general_level_idc") == {level}, (path, trace)
    tier = (extra[1] >> 5) & 1 if not avc else 0
    if not avc:
        assert fields("general_tier_flag") == {tier}, (path, trace)
        assert len(re.findall(r"\bgeneral_level_idc\s+[01]+", trace)) == 2, path
    return level, tier, int(info.get("bit_rate", 0))


def promotion(root, cli):
    project = root / "promote.json"

    def output_for(source, target, declaration, output):
        info = cli_json(cli, "inspect", source)
        entry = clip("v", info["safe_in_pts"][0], info["video_end_pts"])
        save_project(project, {"v": source.name}, [entry], fps=target)
        plan = cli_json(cli, "plan", project)
        assert plan.get("output_video_declaration") == declaration, plan
        copy_export(cli, project, output, timeout=60)
        assert [p["data_hash"] for p in packets(output, "v:0")] == [p["data_hash"] for p in packets(source, "v:0")]
        assert frames(output, threads="2") == frames(source, threads="2")
        return info

    high = root / "main10-high5.mp4"
    promotion_fixture(high, "3840x2160", "5", high=True, bitrate=56, vbv=84000)
    level, tier, bitrate = codec_headers(high)
    assert (level, tier) == (150, 1) and 40_000_000 <= bitrate < 79_000_000, bitrate
    for rate, extension in ((48, "mov"), (50, "mp4")):
        output = root / f"main10-{rate}.{extension}"
        info = output_for(high, rate, "HEVC Level 5.1 High Tier", output)
        assert codec_headers(output)[:2] == (153, 1)

    # A promoted clip can become the native-speed first clip. It requires the
    # same hvcC as the second clip, which still has its original declaration.
    native = root / "main10-50.mp4"
    entry = cli_json(cli, "inspect", native)
    save_project(project, {"old": high.name, "native": native.name}, [
        clip("native", entry["safe_in_pts"][0], entry["video_end_pts"]),
        clip("old", info["safe_in_pts"][0], info["video_end_pts"]),
    ], fps=50)
    mixed = root / "mixed-promoted.mkv"
    copy_export(cli, project, mixed)
    assert codec_headers(mixed)[:2] == (153, 1)
    assert [p["data_hash"] for p in packets(mixed, "v:0")] == [p["data_hash"] for p in packets(high, "v:0")] * 2
    assert frames(mixed, threads="2") == frames(high, threads="2") * 2

    main = root / "main10-main4.mp4"
    promotion_fixture(main, "1920x1080", "4")
    level, tier, bitrate = codec_headers(main)
    assert (level, tier) == (120, 0) and 10_000_000 < bitrate < 12_000_000, bitrate
    higher_level = root / "level-and-tier.mp4"
    output_for(main, 50, "HEVC Level 4.1 High Tier", higher_level)
    assert codec_headers(higher_level)[:2] == (123, 1)
    tier_source = root / "main10-main41.mov"
    run("ffmpeg", "-nostdin", "-v", "error", "-i", main, "-c", "copy", "-bsf:v",
        "hevc_metadata=level=4.1", "-tag:v", "hvc1", tier_source)
    assert codec_headers(tier_source)[:2] == (123, 0)
    higher_tier = root / "tier-only.mkv"
    output_for(tier_source, 50, "HEVC Level 4.1 High Tier", higher_tier)
    assert codec_headers(higher_tier)[:2] == (123, 1)

    avc = root / "avc41.mp4"
    promotion_fixture(avc, "1920x1080", "4.1", avc=True)
    unchanged = root / "avc30.mp4"
    output_for(avc, 30, None, unchanged)
    assert codec_headers(unchanged, avc=True)[:2] == (41, 0)
    avc_mkv = root / "avc30.mkv"
    reported = json.loads(copy_export(cli, project, avc_mkv))
    assert reported == {"original_video_declarations": ["H.264 Level 4.1"], "output_video_declaration": "H.264 Level 4.2"}
    assert codec_headers(avc_mkv, avc=True)[:2] == (42, 0)
    promoted = root / "avc50.mp4"
    output_for(avc, 50, "H.264 Level 4.2", promoted)
    assert codec_headers(promoted, avc=True)[:2] == (42, 0)

    # Conflicting container versus coded parameter-set declaration. Preserve the
    # packet payload and edit only the decoder record to exercise this rejection.
    conflict = root / "conflicting.mp4"
    corrupted = bytearray(high.read_bytes())
    record = corrupted.rindex(b"hvcC") + 4
    assert corrupted[record + 12] == 150
    corrupted[record + 12] = 153
    conflict.write_bytes(corrupted)
    info = cli_json(cli, "inspect", conflict)
    save_project(project, {"v": conflict.name}, [clip("v", info["safe_in_pts"][0], info["video_end_pts"])], fps=50)
    rejected = root / "rejected.mp4"
    copy_export(cli, project, rejected, failure="conflicts with video parameter sets")
    assert not rejected.exists() and not list(root.glob(".spoolcut-*"))
    malformed = root / "malformed.mp4"
    corrupted[record + 26:record + 28] = b"\xff\xff"
    malformed.write_bytes(corrupted)
    run(cli, "inspect", malformed, failure=f"inspecting {malformed}")

def native_video_timing(root, cli):
    project = root / "native.json"
    for codec, tag in (("avc", "avc3"), ("main10", "hev1")):
        source = root / f"{tag}.mp4"
        video_fixture(source, codec, "25", tag=tag)
        meta = cli_json(cli, "inspect", source)
        assert meta["frame_timing"] == "cfr", meta
        entry = clip("v", *meta["safe_in_pts"][:2])
        save_project(project, {"v": source.name}, [entry], fps=25)
        output = root / f"{tag}.mov"
        copy_export(cli, project, output)
        assert frames(output) == frames(source)[:12]
        bad = root / f"{tag}-in-band.mp4"
        video_fixture(bad, codec, "25", tag=tag, repeat_headers=True)
        run(cli, "inspect", bad, failure="in-band parameter sets")

    cfr = root / "cfr.mp4"
    vfr = root / "vfr.mp4"
    video_fixture(cfr, "avc", "30")
    video_fixture(vfr, "avc", "30", vfr=True)
    ic, iv = [cli_json(cli, "inspect", path) for path in (cfr, vfr)]
    assert iv["frame_timing"] == "vfr" and ic["nominal_frame_rate"] == iv["nominal_frame_rate"], iv
    clips = [clip("c", *ic["safe_in_pts"][:2]), clip("v", *iv["safe_in_pts"][1:3])]
    save_project(project, {"c": cfr.name, "v": vfr.name}, clips, fps=30)
    plan = cli_json(cli, "plan", project)
    for ext in ("mp4", "mov", "mkv"):
        output = root / f"native.{ext}"
        copy_export(cli, project, output)
        assert frames(output) == frames(cfr)[:12] + frames(vfr)[12:24]
        data = {key: packets(path, "v:0") for key, path in (("c", cfr), ("v", vfr))}
        expected = []
        for entry in plan["clips"]:
            source = selected(data[entry["source"]], entry["video_packets"])
            first = Fraction(source[0]["pts_time"])
            start = Fraction(entry["timeline_start_us"], 1_000_000)
            expected.extend((p["data_hash"], start + Fraction(p["pts_time"]) - first) for p in source)
        actual = packets(output, "v:0")
        for packet, (digest, pts) in zip(actual, expected, strict=True):
            assert packet["data_hash"] == digest
            assert abs(Fraction(packet["pts_time"]) - pts) <= Fraction(1, 1000 if ext == "mkv" else 50_000)

    # Alternating incompatible periods have no dominant, supported nominal clock.
    ambiguous = root / "ambiguous.mp4"
    run("ffmpeg", "-v", "error", "-i", cfr, "-c", "copy", "-bsf:v",
        r"setts=pts=PTS+mod(PTS/4000\,2)*1000:dts=DTS:duration=DURATION", ambiguous)
    ma = cli_json(cli, "inspect", ambiguous)
    assert "nominal_frame_rate" not in ma, ma
    save_project(project, {"v": ambiguous.name}, [clip("v", *ma["safe_in_pts"][:2])], fps=30)
    run(cli, "plan", project, failure="nominal FPS is ambiguous")


# Independent rational-clock oracle for video-only retiming; do not derive
# expected PTS/DTS from the exporter's own output plan.
def verify_scaled_video(output, order, sources, frames_expected, *, camera=False):
    # Compute every timestamp directly from the source ticks and speed.
    # The only allowance is one muxer tick plus microsecond staging.
    output_base = Fraction(probe(output, "-show_entries", "stream=time_base")["streams"][0]["time_base"])
    tolerance = output_base + Fraction(2, 1_000_000)
    actual = packets(output, "v:0")
    expected = []
    clock = Fraction(0)
    for key, start, end, speed in order:
        path, base, original = sources[key]
        clip_packets = [p for p in original if start <= p["pts"] < end]
        assert clip_packets[0]["pts"] == start and "K" in clip_packets[0]["flags"], (path, start)
        first_dts = clip_packets[0]["dts"]
        expected.extend((p["data_hash"], clock + (p["pts"] - start) * base / speed,
                         clock + (p["dts"] - first_dts) * base / speed) for p in clip_packets)
        clock += (end - start) * base / speed
    for packet, (digest, pts, dts) in zip(actual, expected, strict=True):
        assert packet["data_hash"] == digest, output
        assert abs(packet["pts"] * output_base - pts) <= tolerance, (output, packet, pts)
        if output.suffix != ".mkv":
            # All segments share the same decode lead. Matroska stores only PTS.
            assert abs((packet["dts"] - actual[0]["dts"]) * output_base - dts) <= tolerance, (output, packet, dts)
    assert len({packet["pts"] for packet in actual}) == len(expected), output
    actual_end = Fraction(probe(output, "-show_entries", "format=duration")["format"]["duration"])
    assert abs(actual_end - clock) <= tolerance, (output, actual_end, clock)
    # Reconstruct presentation intervals independently of decode-order durations.
    planned = sorted(pts for _, pts, _ in expected) + [clock]
    observed = sorted(packet["pts"] * output_base for packet in actual) + [actual_end]
    for i in range(len(expected)):
        assert abs((observed[i+1] - observed[i]) - (planned[i+1] - planned[i])) <= 2 * tolerance
    assert frames(output, threads="4", timeout=240) == frames_expected, output
    if camera:
        # Compare a real seek with the already verified linear decode.
        seek = f"{float(clock * Fraction(5, 9)):.6f}"
        presented = sorted(packet["pts"] * output_base for packet in actual)
        index = next(i for i, pts in enumerate(presented) if pts >= Fraction(seek))
        output_hashes = run("ffmpeg", "-nostdin", "-v", "error", "-xerror", "-threads", "4",
                            "-ss", seek, "-i", output, "-map", "0:v:0", "-frames:v", "4", "-fps_mode", "passthrough",
                            "-threads", "1", "-f", "framemd5", "-")
        sought = [line.rsplit(b",", 1)[-1].strip() for line in output_hashes.splitlines() if not line.startswith(b"#")]
        assert len(sought) == 4 and sought == frames_expected[index:index + 4], (output, seek)
    else:
        verify_video_seek(output, clock)
    print(f"{output.name}: {len(expected)} copied packets and identical decoded frames, duration {float(actual_end):.6f}s", flush=True)


def variable_speed(root, cli, camera=None):
    project = root / "variable-speed.json"
    options = (("main10", camera),) if camera else (("avc", None), ("main10", None))
    for codec, original in options:
        source = original or root / f"{codec}-variable.mp4"
        if not original:
            video_fixture(source, codec, "25", vfr=True, tag="hev1" if codec == "main10" else "avc1")
        info = cli_json(cli, "inspect", source)
        assert info["frame_timing"] == ("irregular" if camera else "vfr"), info
        assert info["nominal_frame_rate"] == {"numerator": 25, "denominator": 1}, info
        base = Fraction(info["video_time_base"]["numerator"], info["video_time_base"]["denominator"])
        original_packets = packets(source, "v:0")
        presentation = sorted(p["pts"] for p in original_packets if "D" not in p["flags"])
        points = info["safe_in_pts"]
        # Some FFmpeg versions mark the last reordered packet in a
        # generated VFR fixture discard. Use complete interior GOPs there.
        end = info["video_end_pts"] if camera else points[-1]
        speed = Fraction(6, 5)
        decoded = frames(source, threads="4", timeout=240)
        if camera:
            presented = sorted(p["pts"] for p in original_packets)
            assert len(presented) == 1170 and Fraction(end) * base == Fraction("46.785")
            assert {Fraction(b - a) * base for a, b in zip(presented, presented[1:])} == {Fraction("0.04"), Fraction("0.035")}
            assert (end - presented[-1]) * base == Fraction("0.030")
            for rate in (40, 48, 50):
                save_project(project, {"v": str(source)}, [clip("v", points[0], end)], fps=rate)
                plan = cli_json(cli, "plan", project)
                assert Fraction(plan["clips"][0]["playback_ratio"]) == Fraction(rate, 25), plan
                assert plan["output_video_declaration"] == "HEVC Level 5.1 High Tier", plan
        else:
            save_project(project, {"v": str(source)}, [clip("v", *points[-2:])], fps=30)
            run(cli, "plan", project, failure="decode timestamps overlap the next clip")

        sources = {"v": (source, base, original_packets)}
        save_project(project, {"v": str(source)}, [clip("v", points[0], end)], fps=30)
        for ext in ("mp4", "mov", "mkv"):
            output = root / f"{codec}-retimed.{ext}"
            copy_export(cli, project, output, timeout=120)
            standalone = [frame for pts, frame in zip(presentation, decoded, strict=True)
                          if pts < end]
            verify_scaled_video(output, [("v", points[0], end, speed)], sources, standalone, camera=bool(camera))
            output.unlink()

        # Build a genuinely CFR, timeline-rate counterpart with the same
        # decoder configuration. The camera's first GOP is on a regular clock.
        native = root / f"{codec}-native.mp4"
        if camera:
            save_project(project, {"v": str(source)}, [clip("v", *points[:2])], fps=30)
            copy_export(cli, project, native)
        else:
            video_fixture(native, codec, "25")
            native_info = cli_json(cli, "inspect", native)
            cfr = root / f"{codec}-cfr.mp4"
            save_project(project, {"v": str(native)}, [clip("v", *native_info["safe_in_pts"][:2])], fps=30)
            copy_export(cli, project, cfr)
            native = cfr
        native_info = cli_json(cli, "inspect", native)
        assert native_info["frame_timing"] == "cfr", native_info
        assert native_info["nominal_frame_rate"] == {"numerator": 30, "denominator": 1}, native_info
        native_base = Fraction(native_info["video_time_base"]["numerator"], native_info["video_time_base"]["denominator"])
        sources["n"] = (native, native_base, packets(native, "v:0"))
        native_start = native_info["safe_in_pts"][0]
        native_end = native_info["video_end_pts"]
        tail_start, tail_end = (points[-1], end) if camera else points[:2]
        order = [("v", points[1], points[2], speed), ("n", native_start, native_end, 1),
                 ("v", tail_start, tail_end, speed)]
        expected_frames = []
        for key, start, stop, _ in order:
            _, _, encoded = sources[key]
            original_decoded = decoded if key == "v" else frames(native, threads="4")
            presented = sorted(p["pts"] for p in encoded if "D" not in p["flags"])
            expected_frames.extend(frame for pts, frame in zip(presented, original_decoded, strict=True)
                                   if start <= pts < stop)
        save_project(project, {key: str(path) for key, (path, _, _) in sources.items()},
                     [clip(key, start, stop) for key, start, stop, _ in order], fps=30)
        for ext in ("mp4", "mov", "mkv"):
            output = root / f"{codec}-mixed-retimed.{ext}"
            copy_export(cli, project, output, timeout=120)
            verify_scaled_video(output, order, sources, expected_frames, camera=bool(camera))


def irregular_speed(root, cli):
    cfr = root / "regular-hevc.mp4"
    source = root / "short-intervals-hevc.mp4"
    video_fixture(cfr, "main10", "25", tag="hev1", bframes=0)
    # Preserve all payloads. Move one boundary five ms earlier and shorten
    # the final packet to 30 ms in the source's 120 kHz time base.
    run("ffmpeg", "-v", "error", "-i", cfr, "-c", "copy", "-tag:v", "hev1",
        "-bsf:v", r"setts=ts=TS-gte(N\,24)*600:duration=if(eq(N\,47)\,3600\,DURATION)",
        "-video_track_timescale", "120000", source)
    info = cli_json(cli, "inspect", source)
    assert info["frame_timing"] == "irregular", info
    entry = clip("v", info["safe_in_pts"][0], info["video_end_pts"])
    project = root / "irregular-rate.json"
    save_project(project, {"v": source.name}, [entry], fps=30)
    if os.name != "nt":
        ffprobe = shutil.which("ffprobe")
        assert ffprobe
        wrapper = root / "field-order-probe"
        script = wrapper.with_suffix(".py")
        wrapper.write_text(f'#!/bin/sh\nexec {shlex.quote(sys.executable)} {shlex.quote(str(script))} "$@"\n',
                           encoding="utf-8")
        wrapper.chmod(0o755)
        script.write_text(
            "import json, os, subprocess, sys\n"
            f"result = subprocess.run([{ffprobe!r}, *sys.argv[1:]], stdout=subprocess.PIPE, check=True)\n"
            "result = json.loads(result.stdout)\n"
            "for stream in result.get('streams', []):\n"
            "    if stream.get('codec_type') == 'video':\n"
            "        stream.pop('field_order', None)\n"
            "        if os.environ.get('TEST_INTERLACED') == '1':\n"
            "            stream['field_order'] = 'tt'\n"
            "print(json.dumps(result))\n", encoding="utf-8",
        )
        with patch.dict(os.environ, SPOOLCUT_FFPROBE=str(wrapper), TEST_INTERLACED="0"):
            cli_json(cli, "plan", project)
            with patch.dict(os.environ, TEST_INTERLACED="1"):
                run(cli, "plan", project, failure="container declares field-coded video")
    expected = frames(cfr)
    encoded = {"v": (source, Fraction(1, 120000), packets(source, "v:0"))}
    for extension in ("mp4", "mkv", "mov"):
        output = root / f"short-intervals-retimed.{extension}"
        copy_export(cli, project, output)
        verify_scaled_video(output, [("v", entry["in_pts"], entry["out_pts"], Fraction(6, 5))], encoded, expected)


def broader_timing(root, cli):
    project = root / "timing.json"
    rate = Fraction(30000, 1001)
    for codec, extension in (("avc", "mov"), ("main10", "mp4")):
        iso = root / f"{codec}.{extension}"
        mkv = iso.with_suffix(".mkv")
        video_fixture(iso, codec, "25", vfr=True, sparse=True)
        run("ffmpeg", "-v", "error", "-i", iso, "-c", "copy", mkv)
        sources = {}
        cuts = {}
        decoded = {}
        for key, path in (("iso", iso), ("mkv", mkv)):
            info = cli_json(cli, "inspect", path)
            assert info["frame_timing"] == "vfr", info
            assert info["nominal_frame_rate"] == {"numerator": 25, "denominator": 1}, info
            time_base = info["video_time_base"]
            base = Fraction(time_base["numerator"], time_base["denominator"])
            encoded = packets(path, "v:0")
            presented = sorted(p["pts"] for p in encoded if "D" not in p["flags"])
            assert {base * (b - a) for a, b in zip(presented, presented[1:])} == {
                Fraction(1, 25), Fraction(2, 25),
            }
            cuts[key] = info["safe_in_pts"]
            sources[key] = (path, base, encoded)
            decoded[key] = dict(zip(presented, frames(path), strict=True))

        # Matroska stores the presentation clock. Starting after the missing
        # prefix is safe, but there is no authoritative DTS for the first GOP.
        assert "dts" not in sources["mkv"][2][0]
        save_project(project, {"mkv": mkv.name}, [clip("mkv", *cuts["mkv"][:2])], fps=rate)
        rejected = root / f"{codec}-unproven.mp4"
        copy_export(cli, project, rejected, failure="The cut has no decode timestamp")
        assert not rejected.exists()

        for fps in (Fraction(25), rate):
            order = [("iso", *cuts["iso"][:2], fps / 25), ("mkv", *cuts["mkv"][1:3], fps / 25)]
            wanted = [frame for key, start, end, _ in order
                      for pts, frame in decoded[key].items() if start <= pts < end]
            save_project(project, {key: path.name for key, (path, _, _) in sources.items()},
                         [clip(key, start, end) for key, start, end, _ in order], fps=fps)
            for ext in ("mp4", "mkv", "mov"):
                output = root / f"{codec}-{fps.numerator}-{ext}.{ext}"
                copy_export(cli, project, output)
                verify_scaled_video(output, order, sources, wanted)

        if os.name == "nt":
            continue
        # Simulate incomplete ordinary FFprobe output while retaining the
        # actual MOV/MP4 sample tables for the independent demux pass.
        ffprobe = shutil.which("ffprobe")
        assert ffprobe
        wrapper = root / "timing-probe"
        script = wrapper.with_suffix(".py")
        wrapper.write_text(f'#!/bin/sh\nexec {shlex.quote(sys.executable)} {shlex.quote(str(script))} "$@"\n',
                           encoding="utf-8")
        wrapper.chmod(0o755)
        script.write_text(
            "import json, os, subprocess, sys\n"
            f"data = subprocess.check_output([{ffprobe!r}, *sys.argv[1:]])\n"
            f"if '-show_packets' in sys.argv and sys.argv[-1] == {str(iso.resolve())!r}:\n"
            "    result = json.loads(data)\n"
            "    packets = result['packets']\n"
            "    if '-ignore_editlist' not in sys.argv:\n"
            "        packets[0].pop('dts')\n"
            "        packets[1].pop('dts')\n"
            "    elif os.environ.get('TEST_CONFLICTING_CLOCK') == '1':\n"
            "        packets[2]['dts'] -= 1\n"
            "    data = json.dumps(result).encode()\n"
            "sys.stdout.buffer.write(data)\n",
            encoding="utf-8",
        )
        start, end = cuts["iso"][:2]
        save_project(project, {"iso": iso.name}, [clip("iso", start, end)], fps=rate)
        with patch.dict(os.environ, SPOOLCUT_EGUI_FFPROBE=str(wrapper), TEST_CONFLICTING_CLOCK="1"):
            copy_export(cli, project, rejected, failure="ISO sample clock does not match")
        assert not rejected.exists()
        with patch.dict(os.environ, SPOOLCUT_EGUI_FFPROBE=str(wrapper), TEST_CONFLICTING_CLOCK="0"):
            output = root / f"{codec}-recovered.mp4"
            copy_export(cli, project, output)
        verify_scaled_video(output, [("iso", start, end, rate / 25)], sources,
                            [frame for pts, frame in decoded["iso"].items() if start <= pts < end])


def short_tail(root, cli):
    # A 25 fps stream ends with a 30 ms sample instead of a 40 ms sample.
    # The fragmented MOV probe can infer 40 ms for it again during joining.
    original = root / "nominal.mp4"
    shortened = root / "short tail.mp4"
    run(
        "ffmpeg", "-nostdin", "-v", "error",
        "-f", "lavfi", "-i", "testsrc2=size=96x64:rate=25:duration=2",
        "-f", "lavfi", "-i", "sine=sample_rate=48000:duration=2",
        "-c:v", "libx264", "-threads:v", "1",
        "-x264-params", "bframes=0:keyint=13:min-keyint=13:scenecut=0",
        "-c:a", "aac", "-video_track_timescale", "10000", original,
    )
    run(
        "ffmpeg", "-nostdin", "-v", "error", "-i", original, "-map", "0", "-c", "copy",
        "-bsf:v", "setts=duration='if(eq(N,49),300,DURATION)'",
        "-video_track_timescale", "10000", shortened,
    )
    info = cli_json(cli, "inspect", shortened)
    assert info["video_end_pts"] == 19900, info
    project = root / "short tail.json"
    save_project(project, {"a": shortened.name}, [clip("a", info["safe_in_pts"][0], info["video_end_pts"])])
    plan = cli_json(cli, "plan", project)
    assert plan["duration_us"] == 1990000
    for extension in ("mkv", "mp4", "mov"):
        output = root / f"exported short tail.{extension}"
        copy_export(cli, project, output)
        verify_output(output, plan, {"a": [packets(shortened, stream) for stream in ("v:0", "a:0")]},
                      frames(shortened), aligned=False)
        tail = probe(output, "-select_streams", "v:0", "-show_packets",
                     "-show_entries", "packet=pts_time,duration_time")["packets"][-1]
        assert tail == {"pts_time": "1.960000", "duration_time": "0.030000"}, tail

    # The second IDR falls between AAC frames. When the output audio
    # starts late, the final AAC frame must still play in full.
    save_project(project, {"a": shortened.name}, [
        clip("a", info["safe_in_pts"][1], info["video_end_pts"]),
    ])
    plan = cli_json(cli, "plan", project)
    assert plan["duration_us"] == 1470000
    for extension in ("mp4", "mov"):
        output = root / f"short tail with delayed audio.{extension}"
        copy_export(cli, project, output)
        source_packets = {"a": [packets(shortened, stream) for stream in ("v:0", "a:0")]}
        verify_output(output, plan, source_packets, frames(shortened)[13:], aligned=False)
        tail = probe(output, "-select_streams", "a:0", "-show_packets",
                     "-show_entries", "packet=pts_time,duration_time:packet_side_data=side_data_type")["packets"][-1]
        assert tail["duration_time"] == "0.021333" and not tail.get("side_data_list"), tail


def rejected(root, cli):
    source = root / "open gop.mp4"
    other = root / "different codec.mp4"
    different_audio = root / "different audio.mp4"
    mov = root / "camera.mov"
    fixture(source, "hevc", 0, 30000, open_gop=True)
    fixture(other, "avc", 1, 12800)
    fixture(different_audio, "avc", 1, 12800, sample_rate=44100)
    fixture(mov, "avc", 0, 12800)
    assert len(cli_json(cli, "inspect", mov)["safe_in_pts"]) == 4
    info = cli_json(cli, "inspect", source)
    other_info = cli_json(cli, "inspect", other)
    audio_info = cli_json(cli, "inspect", different_audio)
    flagged = next(
        packet["pts"] for packet in packets(source, "v:0")
        if "K" in packet["flags"] and packet["pts"] not in info["safe_in_pts"]
    )
    project = root / "reject.json"
    output = root / "reject.mkv"
    sources = {"a": source.name, "b": other.name, "c": different_audio.name}
    a_valid = clip("a", info["safe_in_pts"][0], info["video_end_pts"])
    b_valid = clip("b", *other_info["safe_in_pts"][:2])
    c_valid = clip("c", *audio_info["safe_in_pts"][:2])
    cases = [
        ([clip("a", flagged, info["video_end_pts"])], "not a safe IDR boundary"),
        ([clip("a", info["safe_in_pts"][0], flagged)], "not a safe IDR boundary or video end"),
        ([clip("b", b_valid["out_pts"], b_valid["in_pts"])], "in_pts must be less"),
        ([clip("b", 9007199254740993, 9007199254740995)], "in_pts 9007199254740993"),
        ([a_valid, b_valid], "video streams differ"),
        ([b_valid, c_valid], "audio streams differ"),
        ([clip("missing", 0, 100)], "unknown source"),
        ([], "project has no clips"),
    ]
    for clips, message in cases:
        save_project(project, sources, clips)
        run(cli, "plan", project, failure=message)
        copy_export(cli, project, output, failure=message)
        assert not output.exists()
    save_project(project, sources, [b_valid])
    copy_export(cli, project, output.with_suffix(".avi"), failure=".mkv, .mp4 or .mov extension")
    output.write_bytes(b"existing")
    copy_export(cli, project, output, failure="output already exists")
    assert output.read_bytes() == b"existing"
    output.unlink()
    run(cli, "inspect", root / "missing.mp4", failure="inspecting")
    assert not list(root.glob(".spoolcut-*"))

    sony_audio = root / "unsupported big-endian PCM.mov"
    sony_project = root / "unsupported big-endian PCM.json"
    run("ffmpeg", "-nostdin", "-v", "error", "-i", source, "-c:v", "copy",
        "-c:a", "pcm_s16be", sony_audio)
    run(cli, "inspect", sony_audio, failure="found pcm_s16be")
    save_project(sony_project, {"a": sony_audio.name}, [a_valid])
    copy_export(cli, sony_project, output, failure="found pcm_s16be")
    assert not output.exists() and not list(root.glob(".spoolcut-*"))

    if os.name != "nt":
        child = root / "subdirectory"
        child.mkdir()
        link_home = root / "outside"
        link_home.mkdir()
        link = link_home / "alias"
        link.symlink_to(child, target_is_directory=True)
        via_parent = link / ".."
        assert cli_json(cli, "inspect", via_parent / other.name) == other_info
        assert cli_json(cli, "plan", via_parent / project.name) == cli_json(cli, "plan", project)
        copy_export(cli, via_parent / project.name, via_parent / output.name)
        assert output.is_file() and not (link_home / output.name).exists()


@contextlib.contextmanager
def interrupt_process(child, kernel):
    if kernel is None:
        child.send_signal(signal.SIGINT)
        yield
        return

    # Attach only to the child's private console. Sending Ctrl+C to the
    # runner's shared console would also signal the test harness and CTest.
    import ctypes

    kernel.FreeConsole()
    if not kernel.AttachConsole(child.pid):
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        if not kernel.SetConsoleCtrlHandler(None, True):
            raise ctypes.WinError(ctypes.get_last_error())
        if not kernel.GenerateConsoleCtrlEvent(0, 0):  # CTRL_C_EVENT, all processes on this console
            raise ctypes.WinError(ctypes.get_last_error())
        yield
    finally:
        kernel.FreeConsole()


def interrupt(root, cli):
    a = root / "a.mp4"
    fixture(a, "avc", 0, 12800)
    info = cli_json(cli, "inspect", a)
    project = root / "interrupt.json"
    save_project(project, {"a": a.name}, [clip("a", *info["safe_in_pts"][:2])] * 25)
    for name, flags in (("interrupt.mkv", []), ("interrupt.m4a", ["--audio-only"]),
                        ("interrupt.wav", ["--audio-only-pcm"])):
        interrupt_export(root, cli, project, root / name, flags)
    return 0


def interrupt_export(root, cli, project, output, options):
    kernel = None
    flags = 0
    if os.name == "nt":
        import ctypes

        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        flags = subprocess.CREATE_NEW_CONSOLE
    # A process inherits its parent's Ctrl+C ignore flag, even when
    # launched with its own console. Enable delivery before each spawn.
    if kernel is not None and not kernel.SetConsoleCtrlHandler(None, False):
        raise ctypes.WinError(ctypes.get_last_error())
    # Interrupt after staging begins so the test exercises cancellation of
    # real export work and verifies that no partial output is published.
    with subprocess.Popen([cli, "export", project, output, *options], stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE, creationflags=flags) as child:
        try:
            deadline = time.monotonic() + 12
            while not list(root.glob(".spoolcut-*")) and child.poll() is None:
                assert time.monotonic() < deadline, f"{cli} did not reach staging"
                time.sleep(0.005)
            assert child.poll() is None and list(root.glob(".spoolcut-*"))
            with interrupt_process(child, kernel):
                _, errors = child.communicate(timeout=10)
            assert child.returncode == 130 and b"cancelled" in errors, (cli, child.returncode, errors)
        finally:
            if child.poll() is None:
                child.kill()
    assert not output.exists() and not list(root.glob(".spoolcut-*"))
    return 0


def native_audio(root, cli):
    """Compare exact boundaries with an independent full AAC decode."""
    project = root / "native.json"
    for codec, scale, rate, joins in (("avc", 12800, 48000, 1), ("hevc", 30000, 44100, 10),
                                      ("hevc", 30000, 48000, 50), ("hevc", 30000, 44100, 100)):
        source = root / f"source-{joins}.mp4"
        fixture(source, codec, 0, scale, sample_rate=rate)
        cuts = cli_json(cli, "inspect", source)["safe_in_pts"]
        sources = {"a": source.name}
        save_project(project, sources, [clip("a", *cuts[1:3])] * (joins + 1))
        decoded = pcm_samples(source)
        start = round(Fraction(cuts[1] * rate, scale))
        duration = Fraction((cuts[2] - cuts[1]) * rate, scale)
        edges = [round(i * duration) for i in range(joins + 2)]
        expected = b"".join(decoded[start * 6:(start + b - a) * 6] for a, b in zip(edges, edges[1:]))
        wav = root / f"render-{joins}.wav"
        run(cli, "export", project, wav, "--audio-only-pcm", timeout=120)
        assert pcm_samples(wav) == expected
        if joins > 10:
            continue
        for ext in ("mkv", "mov"):
            video = root / f"default-{joins}.{ext}"
            run(cli, "export", project, video, timeout=120)
            assert pcm_samples(video) == expected
            assert cli_json(cli, "inspect", video)["audio_codec"] == "pcm_s24le"
            assert [p["data_hash"] for p in packets(video, "v")] == [
                p["data_hash"] for p in packets(source, "v")[16:32]
            ] * (joins + 1)
        if joins == 1:
            for ext, flags in (("wav", ["--audio-only-pcm"]), ("mkv", ["--pcm"])):
                smooth = root / f"smoothed.{ext}"
                run(cli, "export", project, smooth, *flags, "--smooth-audio-cuts")
                samples = pcm_samples(smooth)
                middle, width = edges[1] * 6, 240 * 6
                assert len(samples) == len(expected)
                assert samples[:middle-width] == expected[:middle-width]
                assert samples[middle+width:] == expected[middle+width:]
                assert samples[middle-6:middle+6] == bytes(12)
            save_project(project, sources, [clip("a", *cuts[:2]), clip("a", *cuts[1:3])])
            split = root / "split.wav"
            run(cli, "export", project, split, "--audio-only-pcm", "--smooth-audio-cuts")
            assert pcm_samples(split) == decoded[:edges[2] * 6]
            run(cli, "export", project, root / "copy.mp4", "--copy", "--smooth-audio-cuts",
                failure="requires rendered native PCM")
            continue

        # A previously copied ISO file carries exact leading, internal and
        # trailing gaps. Only its retained packet coverage may be audible.
        copied = root / "gapped.mp4"
        copy_export(cli, project, copied, timeout=120)
        original = packets(copied, "a")
        for ext in ("m4a", "mka"):
            audio = root / f"copy.{ext}"
            run(cli, "export", project, audio, "--audio-only", timeout=120)
            result = packets(audio, "a")
            assert [p["data_hash"] for p in result] == [p["data_hash"] for p in original]
            assert all(abs(Decimal(a["pts_time"]) - Decimal(b["pts_time"])) <= Decimal("0.001")
                       for a, b in zip(result, original))
        info = cli_json(cli, "inspect", copied)
        save_project(project, {"a": copied.name}, [clip("a", info["safe_in_pts"][0], info["video_end_pts"])])
        raw = pcm_samples(copied)
        expected = bytearray(edges[-1] * 6)
        for i, packet in enumerate(original):
            offset = packet["pts"] * 6
            expected[offset:offset+6144] = raw[i*6144:(i+1)*6144]
        for ext, flags in (("wav", ["--audio-only-pcm"]), ("mov", [])):
            rendered = root / f"gaps.{ext}"
            run(cli, "export", project, rendered, *flags)
            assert pcm_samples(rendered) == expected
    assert not list(root.glob(".spoolcut-*"))


def audio_modes(root, cli):
    """A 16-frame closed GOP lasts 0.64 s, or 15,360 samples at twice speed."""
    source = root / "source.mp4"
    fixture(source, "avc", 0, 12800)
    cuts = cli_json(cli, "inspect", source)["safe_in_pts"]
    project = root / "audio.json"
    sources = {"a": source.name}
    clips = [clip("a", *cuts[:2])]
    save_project(project, sources, clips)
    selected_audio = cli_json(cli, "plan", project)["clips"][0]["audio_packets"]
    expected = [p["data_hash"] for p in selected(packets(source, "a"), selected_audio)]
    for extension in ("m4a", "mka", "mp4"):
        audio = root / f"audio.{extension}"
        run(cli, "export", project, audio, "--audio-only")
        assert [p["data_hash"] for p in packets(audio, "a")] == expected
        assert len(probe(audio, "-show_streams")["streams"]) == 1
    # Reverse two intervals and compare every sample against independent
    # whole-source decoding. Each GOP contains 30,720 stereo samples.
    wav = root / "converted.wav"
    save_project(project, sources, [clip("a", *cuts[1:3]), *clips])
    run(cli, "export", project, wav, "--audio-only-pcm")
    stream, = probe(wav, "-show_streams")["streams"]
    assert (stream["codec_name"], stream["sample_rate"], stream["channels"]) == ("pcm_s24le", "48000", 2)
    decoded = pcm_samples(source)
    size = 30720 * 6
    assert pcm_samples(wav) == decoded[size:2 * size] + decoded[:size]
    run(cli, "export", project, root / "bad.m4a", "--audio-only-pcm", failure="Choose WAV")
    save_project(project, sources, clips)
    run(cli, "export", project, root / "wrong.wav", "--audio-only", failure="WAV for 24-bit PCM")
    copy_export(cli, project, root / "wrong.m4a", failure="Select Audio only")
    save_project(project, sources, clips, fps=50)
    failed = root / "failed.mov"
    run(cli, "export", project, root / "retimed.wav", "--audio-only-pcm", failure="native-speed AAC")
    copy_export(cli, project, failed, failure="Stream copy")
    original = [p["data_hash"] for p in packets(source, "v")[:16]]
    video = root / "only.mp4"
    run(cli, "export", project, video, "--video-only")
    assert len(probe(video, "-show_streams")["streams"]) == 1
    assert [p["data_hash"] for p in packets(video, "v")] == original
    for preserve in (False, True):
        output = root / f"pitch-{preserve}.mov"
        run(cli, "export", project, output, "--encode-pcm-preserve-pitch" if preserve else "--encode-pcm")
        assert [p["data_hash"] for p in packets(output, "v")] == original
        assert probe(output, "-show_streams")["streams"][1]["codec_name"] == "pcm_s24le"
        samples = pcm_samples(output)
        assert len(samples) == 15360 * 6
        # Count rising crossings on the left channel, excluding filter edges.
        signs = [s < 128 for s in samples[2::6]][2400:12000]
        cycles = sum(b and not a for a, b in zip(signs, signs[1:]))
        assert abs(cycles - (88 if preserve else 176)) < 4, cycles
    for count in (15359, 15361, 15360):
        wav = root / f"{count}.wav"
        run("ffmpeg", "-v", "error", "-f", "lavfi", "-i", "sine=sample_rate=48000:duration=1",
            "-af", f"atrim=end_sample={count}", "-c:a", "pcm_s24le", wav)
        if count != 15360:
            run(cli, "export", project, failed, "--replace", wav, failure="Correct the audio duration")
        else:
            output = root / "replacement.mkv"
            run(cli, "export", project, output, "--replace", wav)
            assert pcm_samples(output) == pcm_samples(wav)
            assert [p["data_hash"] for p in packets(output, "v")] == original
            run(cli, "export", project, output, "--replace", wav, failure="already exists")
            run(cli, "export", project, root / "unsupported.mp4", "--replace", wav, failure="24-bit PCM")
    assert not failed.exists() and not list(root.glob(".spoolcut-*"))


def camera_aac(root, cli, source):
    """Exercise the DJI Action 4 cover-art sample with an incomplete AAC tail."""
    info = cli_json(cli, "inspect", source)
    assert info["video_end_pts"] == 124000 and 107000 in info["safe_in_pts"]
    project = root / "camera.json"
    failed = root / "full.mp4"
    save_project(project, {"cam": str(source)}, [clip("cam", 0, 124000)])
    copy_export(cli, project, failed, failure="Selected audio does not cover the clip")
    assert not failed.exists()

    # The 4.280 s cut retains 200 whole AAC packets. FFmpeg 7.1.6
    # can omit the last one from a non-fragmented ISO edit list when
    # the concat input reports no duration for the final packet.
    save_project(project, {"cam": str(source)}, [clip("cam", 0, 107000)] * 2)
    video = packets(source, "v:0")[:107]
    audio = packets(source, "a:0")[:200]
    for extension in ("mp4", "mov", "mkv"):
        output = root / f"camera.{extension}"
        copy_export(cli, project, output, timeout=180)
        for stream, expected in (("v:0", video), ("a:0", audio)):
            actual = packets(output, stream)
            assert [p["data_hash"] for p in actual] == [p["data_hash"] for p in expected] * 2
            for i, packet in enumerate(actual):
                repeat, index = divmod(i, len(expected))
                timestamp = Decimal(expected[index]["pts_time"]) + repeat * Decimal("4.28")
                assert abs(Decimal(packet["pts_time"]) - timestamp) <= Decimal("0.001")
        print(f"{extension}: 214 video and 400 AAC packets verified", flush=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("case", choices=("native-audio", "audio", "avc", "hevc", "main10", "vfr", "short-tail", "rejected", "interrupt", "mixed", "cover-art", "pcm", "speed", "rational", "native-video", "variable-speed", "broader-timing", "codec-promotion", "camera-retiming", "camera-aac"))
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--core-tests", type=Path, help="use the Qt core helper for the AVC long-path check")
    parser.add_argument("--camera", type=Path, help="supplied HEVC source for the selected camera case")
    args = parser.parse_args()
    if args.case in ("camera-retiming", "camera-aac") and not args.camera:
        parser.error(f"{args.case} requires --camera")
    cli = args.cli.resolve()
    with tempfile.TemporaryDirectory(prefix="spoolcut-stream-copy-") as tmp:
        root = Path(tmp)
        if args.case == "camera-aac":
            return camera_aac(root, cli, args.camera.resolve())
        if args.case == "interrupt":
            return interrupt(root, cli)
        if args.case == "native-audio":
            native_audio(root, cli)
        elif args.case == "audio":
            audio_modes(root, cli)
        elif args.case == "short-tail":
            short_tail(root, cli)
        elif args.case == "mixed":
            mixed_containers(root, cli)
        elif args.case == "cover-art":
            cover_art_roundtrip(root, cli)
        elif args.case == "pcm":
            pcm(root, cli)
        elif args.case == "speed":
            playback_speed(root, cli)
        elif args.case == "rational":
            rational_rates(root, cli)
        elif args.case == "codec-promotion":
            promotion(root, cli)
        elif args.case == "native-video":
            native_video_timing(root, cli)
        elif args.case == "broader-timing":
            broader_timing(root, cli)
        elif args.case in ("variable-speed", "camera-retiming"):
            variable_speed(root, cli, args.camera.resolve() if args.case == "camera-retiming" else None)
            if args.case == "variable-speed":
                irregular_speed(root, cli)
        elif args.case == "rejected":
            rejected(root, cli)
        else:
            sequence(args.case, root, cli, args.core_tests.resolve() if args.core_tests else None)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
