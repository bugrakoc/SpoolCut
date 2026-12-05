#!/usr/bin/env python3
"""Drive a Dolphin Unicode-path drop to the editor on isolated X11."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path.cwd() / 'scripts'))
from bench import X11, launch, terminate, wait_for_picture

x = X11(str(Path.cwd() / 'work/xdotool'))
app_path = Path(sys.argv[1]).resolve()
fixture = Path('fixtures/vfr-avc.mp4').resolve()
with tempfile.TemporaryDirectory(prefix='.d', dir=Path(__file__).resolve().parents[2]) as temp, tempfile.TemporaryFile() as log:
    root = Path(temp)
    env = dict(os.environ, SPOOLCUT_EGUI_GUI='opengl', SPOOLCUT_EGUI_VIDEO='software',
               SPOOLCUT_EGUI_MUTE='1', LIBGL_ALWAYS_SOFTWARE='1', LP_NUM_THREADS='2', QT_QPA_PLATFORM='xcb')
    env.pop('WAYLAND_DISPLAY', None)
    for key, name in [('XDG_RUNTIME_DIR', 'run'), ('XDG_CONFIG_HOME', 'config'),
                      ('XDG_DATA_HOME', 'data'), ('XDG_CACHE_HOME', 'cache')]:
        directory = root / name
        directory.mkdir(mode=0o700)
        env[key] = str(directory)
    media = root / 'media'
    media.mkdir()
    selected = media / 'Synthèse 01.mp4'
    shutil.copyfile(fixture, selected)
    editor, _ = launch(app_path, env, log, [])
    try:
        window = x.window(editor)
        x.command('windowsize', window, 900, 675, check=True)
        x.command('windowmove', window, 380, 30, check=True)
        still = x.pixels(window)
        with (Path.cwd() / 'work/dolphin-program.log').open('wb') as browser_log:
            files = subprocess.Popen(['dolphin', '--new-window', '--select', selected], env=env,
                                     stdout=browser_log, stderr=browser_log)
            try:
                found = None
                until = time.monotonic() + 8
                while time.monotonic() < until and not found:
                    for entry in x.command('search', '--onlyvisible', '--pid', files.pid).stdout.splitlines():
                        if 'Dolphin' in x.command('getwindowname', entry).stdout:
                            found = entry
                            break
                    time.sleep(.1)
                if not found:
                    raise RuntimeError('No isolated Dolphin window')
                x.command('windowsize', found, 380, 675, check=True)
                x.command('windowmove', found, 0, 30, check=True)
                time.sleep(.3)
                subprocess.run(['import', '-window', found, 'work/dolphin-synthetic-window.png'], check=True)
                if len(sys.argv) >= 4:
                    x.command('mousemove', '--window', found, sys.argv[2], sys.argv[3], 'mousedown', 1, check=True)
                    x.command('mousemove', '--window', found, 210, 170, 'sleep', '.15',
                              'mousemove', 510, 230, 'sleep', '.3', 'mousemove', 550, 220,
                              'sleep', '.3', 'mouseup', 1, check=True)
                    if wait_for_picture(x, window, still=still, timeout=8) is None:
                        raise RuntimeError('App did not preview the file dropped from Dolphin')
                    print(json.dumps({'event': 'dolphin_external_drop_passed', 'fixture': selected.name,
                                      'backend': 'X11', 'preview_changed': True}))
            finally:
                files.terminate()
                files.wait(timeout=5)
    finally:
        terminate(editor)
