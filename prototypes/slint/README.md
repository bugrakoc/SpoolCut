# SpoolCut Rust + Slint Prototype V2

This GPLv3 experimental editor evaluates a native Slint timeline and
libmpv preview. The app ID is `io.github.bugrakoc.SpoolCut.SlintPrototypeV2`.
It uses the same project JSON fields as SpoolCut 0.6.0 for a verified subset.
Save Copy always creates a new project.

Launch the AppImage, or extract the Windows ZIP and open
`bin/SpoolCut-Slint-Prototype-V2.exe` with the included DLLs. Import a local
H.264 or HEVC MP4/MOV, select it in the bin and click Add to timeline.
Drag a clip edge to trim or drag its body to reorder it. Click the ruler
to snap to a verified keyframe, or drag to scrub by frame. Ctrl+wheel
zooms around the pointer. Use Space to play, arrows for safe boundaries,
S to split, and Ctrl+X/C/V and Ctrl+Z/Shift+Z for clipboard and history.

MKV and unverified timing import for preview when supported. Inspect
preview limitations and current renderer under System Information.
Export Demo accepts only the two samples in `tests/media`, one or two
clips at native speed, and a new MP4 destination. See the
[V2 report](https://github.com/bugrakoc/SpoolCut/blob/prototype/rust-slint-v2/docs/PROTOTYPE_V2_REPORT.md) for the evidence.

## Build and test

From `prototypes/slint`, use the checked-in Rust toolchain with Cargo.
The prototype loads libmpv dynamically (API 2.3 or newer). On Linux it
uses adjacent or system libmpv. On Windows use the adjacent UCRT64 DLLs.
FFmpeg and FFprobe are selected from alongside the executable or PATH.
Explicit overrides are `SPOOLCUT_SLINT_MPV`, `SPOOLCUT_SLINT_FFMPEG`
and `SPOOLCUT_SLINT_FFPROBE`.

```sh
export CARGO_BUILD_JOBS=2
cargo fmt --all --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo build --release --locked
cargo test --no-default-features --locked
python3 scripts/fixtures.py fixtures
target/release/spoolcut-slint-prototype --smoke fixtures
SPOOLCUT_SLINT_GUI=software SPOOLCUT_SLINT_VIDEO=software \
  target/release/spoolcut-slint-prototype --smoke fixtures
```

The export tests require media tools with an AVC decoder. Fixture
generation also needs x264 and x265. FFmpeg version and all generator
commands and file hashes are written to the manifest. Use
`scripts/export-fixtures.py` with the bundled Debian FFmpeg from SpoolCut
0.6.0 to regenerate the two checked-in demo samples.

Set `SPOOLCUT_SLINT_GUI=auto|opengl|software` and
`SPOOLCUT_SLINT_VIDEO=auto|opengl|software` independently. OpenGL video
requires the OpenGL GUI in this build. Use `--no-default-features` for
a build with the software renderer alone. Both modes use CPU decoding.
A Linux OpenGL GUI using llvmpipe selects software video in automatic mode.
A graphical session is required for `--smoke` and `--benchmark`.

## Distribution

The V2 branch workflow builds Debian 13 AppImage and MSVC Windows ZIP
packages, then tests relocation. Runtime dependencies and corresponding
source are collected in separate artifacts. Keep matching sources and
checksums with redistributed binaries. `--source-revision` prints the
revision embedded by the build. Slint is used under its GPLv3 option.
System graphics, display and portal dependencies are external on Linux.

## Comparing candidates

Generate the shared fixtures with `scripts/fixtures.py fixtures --benchmark`.
Use `scripts/verify-fixtures.py` to compare the same media against the
released 0.6.0 CLI. The three software settings for a comparable idle and
playback run are a single isolated Linux X11 display, CPU decode in both
applications and software video in both applications.

```sh
python3 scripts/bench.py --baseline /path/to/extracted-0.6.0/AppRun \
  --prototype target/release/spoolcut-slint-prototype \
  --fixture fixtures/bench-1080p-avc-aac.mp4 --output work/comparison
```

The system needs xdotool and an X11 display. Run candidates sequentially
with the same file. The harness records process-tree RSS, proportional
memory, CPU relative to one logical core, startup to a mapped window and
changes in a preview pixel sample. The first process launch does not
control OS page cache state. The prototype's `--benchmark FILE 60 5`
additionally records renderer startup, sampled libmpv A/V sync and drop
counts, and five seek-to-render callback latencies.
