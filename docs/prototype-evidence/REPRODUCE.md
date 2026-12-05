# Reproducing the SpoolCut egui experiment

The tested reference revisions are Qt 0.6.0
`2ac7a1f6f5ed00416d2cc334ffa0a5cf7ec6fbe6` and the Slint distribution
`757196c4f4fc5f36b8ac8af3cc886180dc25b220`. Verify the original archive
checksums and each extracted `source-revision.txt`. Use the candidate
revision and package checksums listed in the [prototype report](../PROTOTYPE_REPORT.md).

From `prototypes/egui`, run package validation and tests with two Cargo jobs.
For Debian and Windows use the branch-scoped workflow. Run Linux desktop
tests in a real, isolated window system. The local scripts retain the
compositor logs under `prototypes/egui/work`.

```sh
export CARGO_BUILD_JOBS=2
cargo fmt --all --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo clippy --all-targets --no-default-features --locked -- -D warnings
cargo test --no-default-features --locked
cargo build --release --locked
python3 scripts/fixtures.py fixtures --benchmark
python3 scripts/verify-fixtures.py target/release/spoolcut-egui-prototype fixtures \
  --baseline /path/to/extracted/qt/AppRun
```

Use the same codec-enabled FFmpeg for fixtures and preserve the checked-in
AVC fixture checksums. The [fixture manifest](fixture-manifest.json) lists
the commands and synthetic file hashes. In particular, Fedora's system
libmpv can lack HEVC decoding. An extracted package's media tools need its
`lib/` on the library search path. Scope that environment to the relevant
application process so KWin and portal daemons use system libraries.

```sh
scripts/isolated-x11.sh env SPOOLCUT_EGUI_GUI=software SPOOLCUT_EGUI_VIDEO=software \
  target/release/spoolcut-egui-prototype --smoke fixtures
dbus-run-session -- scripts/isolated-wayland.sh env SPOOLCUT_EGUI_VIDEO=opengl \
  target/release/spoolcut-egui-prototype --smoke fixtures
dbus-run-session -- scripts/isolated-wayland.sh env __EGL_VENDOR_LIBRARY_FILENAMES=/dev/null \
  target/release/spoolcut-egui-prototype --startup
```

Repeat the smoke with the remaining video/GUI combinations and with the
relocated package. The color tests read the composed window framebuffer.
Audio runs through libmpv's null device during automated smoke. Check audio
output separately on a physical device.

The X11 test exercises a physical-style Space key event through the window.
It checks that preview images change on both sides of the VFR join and
the timeline clock advances at the expected within-clip rate. The report
records the wall-time delay at the join.

```sh
scripts/isolated-x11.sh python3 scripts/verify-package-keyboard.py \
  /path/to/SpoolCut-Rust-egui-Prototype-Linux-x86_64.AppImage fixtures
```

## Matched benchmark

Run one editor at a time on an idle host with AC power. Use the same
Xvfb 1280 × 800 × 24 server configuration, null audio route, media hashes
and CPU decoding. Adjust the outer client dimensions against the recorded
viewport sizes. The script also samples the colored image bounds, which
are smaller than the preview surface if the video is letterboxed.

```sh
scripts/isolated-x11.sh python3 scripts/bench.py \
  --baseline /path/to/extracted/qt/AppRun --slint /path/to/extracted/slint/AppRun \
  --prototype /path/to/extracted/egui/AppRun --fixture fixtures/bench-1080p-avc-aac.mp4 \
  --renderer software --qt-size 1047 653 --slint-size 1100 675 --egui-size 1065 631 \
  --runs 5 --idle-seconds 8 --play-seconds 60 --output work/bench-1080p
```

Choose the same per-editor sizes when running `scripts/seek-comparison.py`.
The command issues the native Right key five times against the same
paused project. It measures changed screen samples with 10 ms polling.
For an exact sampled target, run `../../docs/prototype-evidence/seek-target.py`
with the same arguments. It first captures each settled target, then
times the next matching preview patch over five repeated seeks. The
same run times Ctrl+wheel to a change in the timeline's painted region.

For the shared-project soak, place
[the production-compatible project](shared-soak.spoolcut.json) next to the
1080p AVC/AAC fixture. Pass `--project fixtures/shared-soak.spoolcut.json
--runs 0 --idle-seconds 0 --play-seconds 600` to the same three-way harness.
The project contains ten full instances on independent source cuts.

The separate Qt libmpv measurement uses a Linux interposer against the
released executable. It samples the process's existing libmpv drop counters,
A/V synchronization and render target size. Keep it disabled during the
main CPU/RAM runs. Compile and pass it to the short benchmark explicitly.

```sh
cc -Wall -Wextra -Werror -fPIC -shared scripts/qt-mpv-counters.c \
  -o work/qt-mpv-counters.so -ldl
```

Pass `--qt-telemetry work/qt-mpv-counters.so` with the HEVC Main 10/PCM
fixture and a nine-second playback interval. Use each Rust application's
`--benchmark` entry point for its libmpv drop and A/V counters. Qt and Rust
have different delivery and property-sampling schedules. Compare
video/output and decoder counters separately, and record the libmpv
versions, render paths and any viewport differences.

For an accelerated OpenGL comparison, launch the isolated KWin Xwayland
session through `isolated-xwayland.sh`. The session prints the accelerated
GLX device before it runs the workload. Select the discrete GPU or Intel
using the test process's Mesa environment. Record the renderer names from
the application logs as well. If the Wayland seat cannot deliver the
synthetic key to the Qt X11 window, the renderer replay can unpause the
existing libmpv session directly. Its output covers the renderer counters
and excludes normal transport input latency.

```sh
cc -Wall -Wextra -Werror -fPIC -shared ../../docs/prototype-evidence/qt-mpv-replay.c \
  -o work/qt-mpv-replay.so -ldl
dbus-run-session -- bash ../../docs/prototype-evidence/isolated-xwayland.sh \
  python3 ../../docs/prototype-evidence/qt-renderer-replay.py \
  --baseline /path/to/extracted/qt/AppRun --observer work/qt-mpv-replay.so \
  --fixture fixtures/bench-4k-hevc-pcm.mov --output work/qt-gpu
```

`scripts/build-comparison.py` creates disposable source copies at the
pinned commits and measures clean, five unchanged and one preview-source
incremental builds. It also applies the same timeline Fit label change in
all three editors. Configure the dependency caches before running the
offline Cargo commands. Keep modified reference build copies local.
