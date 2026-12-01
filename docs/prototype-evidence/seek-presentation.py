#!/usr/bin/env python3
"""Time the next-safe-keyframe shortcut to a changed preview sample on X11."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import statistics
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / 'prototypes/slint/scripts'))
from bench import X11, launch, terminate, wait_for_picture


def measure(x11, executable, project, env):
    with tempfile.TemporaryFile() as log:
        process, _ = launch(executable, env, log, [project])
        try:
            window = x11.window(process)
            x11.command('windowsize', window, 1100, 675, check=True)
            if wait_for_picture(x11, window, timeout=20) is None:
                raise RuntimeError('The project did not display a first frame')
            x11.command('windowfocus', window, check=True)
            samples = []
            for _ in range(5):
                time.sleep(0.35)
                previous = x11.pixels(window)
                started = time.monotonic()
                x11.command('key', '--delay', 0, 'Right', check=True)
                while x11.pixels(window) == previous:
                    if time.monotonic() - started >= 5:
                        raise RuntimeError('Right arrow did not display a changed frame')
                    time.sleep(0.01)
                samples.append(round(1000 * (time.monotonic() - started), 2))
            return {'samples_ms': samples, 'median_ms': statistics.median(samples),
                    'range_ms': [min(samples), max(samples)]}
        finally:
            terminate(process)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--baseline', type=Path, required=True)
    parser.add_argument('--prototype', type=Path, required=True)
    parser.add_argument('--fixture', type=Path, required=True)
    parser.add_argument('--xdotool', default='xdotool')
    args = parser.parse_args()
    env = dict(os.environ, QT_QPA_PLATFORM='xcb', SPOOLCUT_QT_PREVIEW='software',
               SPOOLCUT_QT_TEST_AUDIO_NULL='1', SPOOLCUT_SLINT_GUI='software',
               SPOOLCUT_SLINT_VIDEO='software', SPOOLCUT_SLINT_MUTE='1')
    env.pop('WAYLAND_DISPLAY', None)
    x11 = X11(args.xdotool)
    fixture = args.fixture.resolve()
    with fixture.open('rb') as stream:
        digest = hashlib.file_digest(stream, 'sha256').hexdigest()
    with tempfile.TemporaryDirectory(prefix='spoolcut-compare-seek-') as directory:
        project = Path(directory) / 'seek-comparison.spoolcut.json'
        project.write_text(json.dumps({
            'timeline_fps': {'mode': 'automatic', 'rate': '24/1'},
            'sources': {'sample': str(fixture)},
            'clips': [{'source': 'sample', 'in_pts': 0, 'out_pts': 1560000}],
        }), encoding='utf-8')
        print(json.dumps({
            'fixture': fixture.name, 'fixture_sha256': digest,
            'condition': 'Next safe keyframe in a paused 65-second project, 1100x675 client, CPU decode and software rendering, null audio',
            'resolution': '10 ms polling, X11 key delivery and pixel sampling included',
            'qt': measure(x11, args.baseline.resolve(), project, env),
            'slint': measure(x11, args.prototype.resolve(), project, env),
        }, indent=2))


if __name__ == '__main__':
    main()
