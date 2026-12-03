# Reproduce Slint V2 validation

For the exact packages, start from a clean checkout at the distribution
revision in the [V2 report](../PROTOTYPE_V2_REPORT.md). Use Rust 1.100.1
and two Cargo jobs. The
[V1 protocol](../prototype-evidence/REPRODUCE.md) gives the shared fixture
generation commands and sample definitions. Use a codec-enabled FFmpeg,
FFprobe and libmpv. Use the same FFmpeg for both candidates and check the
fixtures against the recorded manifest when comparing results.

```sh
cd prototypes/slint
export CARGO_BUILD_JOBS=2
export SPOOLCUT_SLINT_BUILD_REVISION=$(git rev-parse HEAD)
cargo fmt --all --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo clippy --all-targets --locked --no-default-features -- -D warnings
cargo test --no-default-features --locked
cargo build --release --locked
python3 scripts/fixtures.py fixtures --repaint --benchmark
python3 scripts/verify-fixtures.py target/release/spoolcut-slint-prototype fixtures \
    --baseline /path/to/Qt-0.6.0-AppDir/AppRun
```

The optional `diagnostics` feature builds a separate executable for
profiling. Archive it outside the release package. `SPOOLCUT_SLINT_TEST_MPV_FAST=1`
is available in that build to reproduce the Qt-profile experiment.
The JSON scopes measure elapsed CPU-side time. The FemtoVG AfterRendering
counter precedes the platform swap. Slint snapshots and X11 frame samples
do not establish exact presentation times.

```sh
CARGO_TARGET_DIR=work/v2/diagnostic-target cargo build --locked --release --features diagnostics
SPOOLCUT_SLINT_GUI=opengl SPOOLCUT_SLINT_VIDEO=opengl SPOOLCUT_SLINT_MUTE=1 \
    work/v2/diagnostic-target/release/spoolcut-slint-prototype \
    --benchmark fixtures/bench-4k-hevc-pcm.mov 9 2
```

For X11 tests, use an isolated 1280 × 800, 24-bit Xvfb. The keyboard and
repaint tests need `xdotool`; set `--xdotool` to an existing local copy as
needed. `verify-repaint.py` reads the visible numbered frame and playhead
separately and samples at 12 Hz. It tests three untouched joins, pointer
movement, a window resize burst, rereading a paused frame after resize,
and a ruler seek. Use `--window-manager` for minimize and restore on
isolated Xwayland with a window manager.

```sh
python3 scripts/verify-package-keyboard.py /path/to/V2.AppImage fixtures
python3 scripts/verify-repaint.py /path/to/V2-AppDir/AppRun fixtures/numbered-avc.mp4 \
    --manifest fixtures/manifest.json
python3 scripts/verify-packaged-export.py /path/to/V2.AppImage
python3 scripts/bench.py --baseline /path/to/Qt-0.6.0-AppDir/AppRun \
    --slint-v1 /path/to/V1-AppDir/AppRun --prototype /path/to/V2-AppDir/AppRun \
    --fixture fixtures/bench-1080p-avc-aac.mp4 --play-runs 3 --runs 5 \
    --output work/v2/paired-software
```

## Physical RTX 4070 Ti and Windows 11 procedure

1. Verify the package checksum and the embedded `--source-revision`. Use
   an awake monitor and a visible, unoccluded window. Record compositor,
   driver, display protocol, scaling and the System Information contents.
2. On RTX 4070 Ti, use KDE Wayland and set `SPOOLCUT_SLINT_GUI=opengl` and
   `SPOOLCUT_SLINT_VIDEO=opengl`. On Windows 11, check automatic selection
   first. Repeat the RTX checks with `SPOOLCUT_SLINT_VIDEO=software` for
   comparison. Preserve the default playback clock and audio route.
3. Generate the numbered AVC fixture above. Open it and add six complete
   instances to the timeline. Fit the timeline and record the visible
   preview and playhead at 12 fps or faster for at least 15 seconds after
   pressing Space. Leave the window untouched through three joins. Record
   any identical picture for at least 500 ms while the playhead advances.
4. Move the pointer without dragging. Resize the window repeatedly and
   stop. Pause, resize while paused, then resume. Minimize and restore.
   Seek on the ruler, resume, and observe the remaining joins. Record the
   frame number and displayed time immediately before and after each stall.
5. Open the same AVC file and `hevc-pcm.mov` without timeline clips. Play
   each to EOF and verify the exact endpoint remains visible, the final
   picture survives resizing, and Play restarts at the beginning. On
   Windows, check the System Information Close button, copy its text,
   traverse both controls with Tab, and dismiss with Escape. Repeat at
   the minimum window size and 150% DPI.
6. If a freeze occurs, repeat with the diagnostic build and retain the
   render callbacks, notifier counts and redraw retry counts. Compare
   default video and the software video override for the same fixture. Do
   not infer a compositor presentation timestamp from a notifier callback.

The V2 workflow builds `SpoolCut-Rust-Slint-Prototype-V2-Linux-x86_64.AppImage`
and `SpoolCut-Rust-Slint-Prototype-V2-Windows-x86_64.zip`. Its binary and
matching source archives include local SHA-256 files. The packaging tool
checks the embedded revision against the repository revision before assembly.
