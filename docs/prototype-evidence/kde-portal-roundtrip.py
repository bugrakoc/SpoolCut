#!/usr/bin/env python3
"""Exercise the KDE file chooser for packaged SpoolCut on isolated X11 and D-Bus."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / 'prototypes/slint/scripts'))
from bench import X11, launch, terminate, wait_for_picture


def choose_file(x11, editor, portal, button_x, path, button_y=15):
    x11.command('mousemove', '--window', editor, button_x, button_y, 'click', 1, check=True)
    until = time.monotonic() + 6
    while time.monotonic() < until:
        windows = x11.command('search', '--onlyvisible', '--pid', portal.pid).stdout.splitlines()
        for window in windows:
            title = x11.command('getwindowname', window).stdout.strip()
            if title in ('Error', ''):
                continue
            x11.command('windowfocus', window, check=True)
            x11.command('key', 'ctrl+a', check=True)
            x11.command('type', '--clearmodifiers', path, check=True)
            x11.command('key', 'Return', check=True)
            print(json.dumps({'event': 'kde_file_chooser', 'title': title, 'selection': path.name}))
            time.sleep(0.5)
            return
        time.sleep(0.1)
    raise RuntimeError('KDE FileChooser window did not appear')


def wait_for_project(path):
    until = time.monotonic() + 6
    while not path.exists() and time.monotonic() < until:
        time.sleep(0.1)
    return json.loads(path.read_text(encoding='utf-8'))


def check(package, fixture, x11, scratch, desktop, env):
    media = scratch / 'vfr-fixture.mp4'
    shutil.copyfile(fixture, media)
    project = scratch / 'original.json'
    copy = scratch / 'separate-copy.json'
    inserted = scratch / 'bin-drop.json'
    broken_project = scratch / 'missing-source.json'
    restored = scratch / 'relinked-copy.json'
    initial = {
        'timeline_fps': {'mode': 'manual', 'rate': '30/1'},
        'sources': {'sample': media.name},
        'clips': [
            {'source': 'sample', 'in_pts': 0, 'out_pts': 48000},
            {'source': 'sample', 'in_pts': 24000, 'out_pts': 96000},
        ],
    }
    project.write_text(json.dumps(initial), encoding='utf-8')
    broken_project.write_text(json.dumps(dict(initial, sources={'sample': 'missing.mp4'})), encoding='utf-8')
    project_hash = hashlib.sha256(project.read_bytes()).hexdigest()
    with tempfile.TemporaryFile() as log:
        process, _ = launch(package, env, log, [])
        try:
            window = x11.window(process)
            time.sleep(0.5)
            still = x11.pixels(window)
            choose_file(x11, window, desktop, 173, media)
            if wait_for_picture(x11, window, still=still, timeout=5) is None:
                raise RuntimeError('No imported file preview')
            x11.command('mousemove', '--window', window, 92, 112, 'mousedown', 1, check=True)
            x11.command('mousemove', '--window', window, 101, 120, 'sleep', '0.1',
                        'mousemove', '--window', window, 175, 549, 'sleep', '0.1',
                        'mouseup', 1, check=True)
            choose_file(x11, window, desktop, 382, inserted)
            after_drop = wait_for_project(inserted)
            clips = after_drop['clips']
            if (len(clips) != 1 or clips[0]['in_pts'] != 0 or clips[0]['out_pts'] != 96000
                    or after_drop['sources'][clips[0]['source']] != media.name):
                raise RuntimeError('Dragging from the media bin did not insert the source clip')
            print(json.dumps({'event': 'internal_media_bin_drop_passed', 'source_cuts': clips}))
            choose_file(x11, window, desktop, 270, project)
            choose_file(x11, window, desktop, 382, copy)
            saved = wait_for_project(copy)
            if saved != initial or hashlib.sha256(project.read_bytes()).hexdigest() != project_hash:
                raise RuntimeError('Project copy changed the input file or the exact source cuts')
            print(json.dumps({'event': 'kde_file_chooser_roundtrip_passed',
                              'source_cuts': saved['clips'], 'input_preserved': True}))
            choose_file(x11, window, desktop, 270, broken_project)
            choose_file(x11, window, desktop, 240, media, button_y=389)
            choose_file(x11, window, desktop, 382, restored)
            if wait_for_project(restored) != initial:
                raise RuntimeError('Relinking did not restore the media path and exact source interval')
            print(json.dumps({'event': 'missing_project_media_relinked', 'source_cuts': initial['clips']}))
        except Exception:
            log.seek(0)
            print(log.read().decode(errors='replace')[-4096:], file=sys.stderr)
            raise
        finally:
            terminate(process)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('apprun', type=Path)
    parser.add_argument('vfr_fixture', type=Path)
    parser.add_argument('--xdotool', default='xdotool')
    args = parser.parse_args()
    x11 = X11(args.xdotool)
    with tempfile.TemporaryDirectory(prefix='spoolcut-portal-', dir='/tmp') as directory:
        scratch = Path(directory)
        env = dict(os.environ, XDG_CURRENT_DESKTOP='KDE', QT_QPA_PLATFORM='xcb',
                   SPOOLCUT_SLINT_GUI='software', SPOOLCUT_SLINT_VIDEO='software',
                   SPOOLCUT_SLINT_MUTE='1', SLINT_SCALE_FACTOR='1')
        env.pop('WAYLAND_DISPLAY', None)
        for key, name in [('XDG_RUNTIME_DIR', 'run'), ('XDG_CONFIG_HOME', 'config'),
                          ('XDG_DATA_HOME', 'data'), ('XDG_CACHE_HOME', 'cache')]:
            directory = scratch / name
            directory.mkdir(mode=0o700)
            env[key] = str(directory)
        config = scratch / 'config/xdg-desktop-portal'
        config.mkdir()
        shutil.copyfile('/usr/share/xdg-desktop-portal/kde-portals.conf', config / 'portals.conf')
        with tempfile.TemporaryFile() as service_log:
            desktop = subprocess.Popen(['/usr/libexec/xdg-desktop-portal-kde'], env=env,
                                       stdout=service_log, stderr=service_log)
            try:
                subprocess.run(['gdbus', 'wait', '--session', 'org.freedesktop.impl.portal.desktop.kde'],
                               env=env, check=True, timeout=12)
                broker = subprocess.Popen(['/usr/libexec/xdg-desktop-portal'], env=env,
                                          stdout=service_log, stderr=service_log)
                try:
                    subprocess.run(['gdbus', 'wait', '--session', 'org.freedesktop.portal.Desktop'],
                                   env=env, check=True, timeout=12)
                    check(args.apprun.resolve(), args.vfr_fixture.resolve(), x11, scratch, desktop, env)
                finally:
                    broker.terminate()
                    broker.wait(timeout=5)
            finally:
                desktop.terminate()
                desktop.wait(timeout=5)


if __name__ == '__main__':
    main()
