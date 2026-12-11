#!/usr/bin/env python3
"""Check generated timing and optionally compare with the 0.6.0 CLI."""
import argparse
import json
from pathlib import Path
import subprocess


def inspect(prefix, fixture):
    return json.loads(subprocess.check_output([*prefix, "inspect" if len(prefix) > 1 else "--inspect", fixture], text=True))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("prototype", type=Path)
    parser.add_argument("fixtures", type=Path)
    parser.add_argument("--baseline", type=Path, help="Extracted Qt release AppRun")
    args = parser.parse_args()
    # Expected classifications and endpoints are fixture-specific; the Qt
    # comparison below is optional evidence, not the Rust assertion oracle.
    checks = {
        "cfr-avc.mp4": {"cfr": True, "end_pts": 96000, "frames": 96},
        "vfr-avc.mp4": {"cfr": False, "nominal_fps": "24/1", "frames": 88, "end_pts": 96000},
        "short-tail.mp4": {"cfr": False, "nominal_fps": "24/1", "frames": 72, "end_pts": 71500},
        "avc-aac.mp4": {"audio_codec": "aac", "preview_only": None},
        "hevc-pcm.mov": {"video_codec": "hevc", "audio_codec": "pcm_s24le", "preview_only": None},
        "avc-aac.mkv": {"audio_codec": "aac", "preview_only": None},
    }
    results = {}
    for name, fields in checks.items():
        path = args.fixtures / name
        observed = inspect([args.prototype.resolve()], path)
        for key, expected in fields.items():
            assert observed[key] == expected, (name, key, expected, observed[key])
        assert len(observed["safe_boundaries"]) >= 3, (name, observed)
        result = {"prototype": observed}
        if args.baseline:
            try:
                result["baseline"] = inspect([args.baseline, "--cli"], path)
            except subprocess.CalledProcessError as error:
                result["baseline_exit"] = error.returncode
        results[name] = result
    print(json.dumps(results, indent=2, sort_keys=True))
