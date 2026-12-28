# SpoolCut Rust + egui

SpoolCut targets native X11,
Wayland and Win32 and uses the application ID `io.github.bugrakoc.SpoolCut`.
Build from the repository root with the pinned Rust toolchain.
The root `Cargo.toml` defines the workspace version. The root crate
`spoolcut-core` provides the editing model, media inspection, planning,
export and worker protocol. The `desktop/` crate builds `spoolcut-desktop`
and owns egui and libmpv. The `cli/` crate builds `spoolcut` and shares
its command dispatcher with the desktop. The headless `worker/` crate
builds the internal `spoolcut-export` executable.
The worker needs a C compiler and matching libavformat, libavcodec and
libavutil headers and shared libraries. On Debian install pkg-config,
libavformat-dev, libavcodec-dev and libavutil-dev. For MSVC follow the
[Windows instructions](WINDOWS.md). Only the worker links these libraries.
See the [roadmap](../ROADMAP.md) for current milestones.

```sh
export CARGO_BUILD_JOBS=2
cargo fmt --all --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo test --no-default-features --locked
cargo build --release --locked
```

Build all three executables together before launching either application.
For a CLI-only installation, build with
`cargo build --locked -p spoolcut-cli -p spoolcut-export`. Keep the matching
worker beside each executable. Worker lookup ignores PATH and media tool
overrides. Run `python3 tests/worker.py target/release` on Linux to exercise
relocation, protocol errors, cancellation, process death and publication races.

## Export process boundary

The parent retains the queue, editor state and destination. Each active job
starts one worker. A JSON line on stdout announces the protocol and package
versions. Both must match before the parent creates staging or sends a job.
The stdin request carries the sequence, exact rates, referenced source paths
and available identities, audio policy, metadata and staging location.
An explicit cancel message or stdin closure requests cancellation.
Progress, errors and completion use stdout. Diagnostics use stderr.

The worker reopens sources and rebuilds the packet plan with hashes.
For video it writes directly to a seekable staged file when each cut has
a conformed CFR picture grid or complete decode timestamps. Incomplete
native clocks retain the segmented FFmpeg path where supported. A missing
clock required by the planner still fails preflight. Both paths require
independent verification. A direct remux error aborts the job. The parent
requires completion, clean protocol EOF and successful exit, rechecks the
destination and cancellation, then publishes without replacement. A forced
process termination can leave private scratch files. Export never resumes
from a previous staging directory.

### 0.13.5 worker recovery

Run `python3 tests/blocked_probe.py target/release` with Rust, FFprobe
and Python psutil installed. For packages, pass the extracted AppImage
or portable ZIP's bin directory. The test blocks staged hash verification,
kills only the worker and checks both command entry points for failure
and cleanup within five seconds, then retries. It also exercises probe
failure, a destination race and parent death in separate directories.
Parent death cannot guarantee removal of the parent's private directory.

The supervisor polls exit independently of pipe EOF. Windows creates
a non-inheritable kill-on-close job before handing over the request.
The worker redirects tool streams, but the supervisor cannot assume
that no additional copies of protocol handles exist. It closes the job
on observed exit or early return. Unix targets the worker process group.
Buffered completion still requires EOF without trailing data and a
successful exit. A separate two-second drain deadline bounds stuck pipes.

For an existing build, dispatch the Rust workflow with
`windows_package_run` set to its successful run ID. This selects a
separate hosted Windows qualification job. It verifies archive checksums,
compares recovery with 0.13.4, tests protocol failures and a retry in the
interactive editor, and compares identical cuts with 1.0.0-rc.4. The two
reference artifact IDs are pinned in the workflow and require unexpired
artifacts. The space test creates a 128 MiB VHDX under the runner temp
directory, suspends the worker after the staged file appears, reserves
the remaining space on that volume and resumes the worker. Leave the
input empty for normal Linux and Windows builds.

For the same fixture comparison locally, pass both extracted bin
directories to `tests/package_parity.py` in reference, candidate order.
Use `tests/package_protocol.py` with the candidate bin directory to check
malformed and trailing responses through both entry points.

### 0.13.4 development checks

Desktop preflight and the worker use the same writer selection and size
calculation. The worker rebuilds the plan and checks the staging volume
before rendering or copying. Publication keeps the staged file on that
volume. The queue uses the latest batch's free-space snapshot for that
volume and subtracts only retained outputs as it walks the proposed order.
A different volume is unaffected. Text changes update the output budget
locally and compare the revised muxing peak with the audio preparation peak.

Native AAC rendering holds a growing PCM track alongside one decoded
source. Explicit encoding holds that track alongside one filtered clip.
Those scratch inputs disappear before muxing. Replacement audio needs
only its raw track. Direct PCM copy extracts complete packets beside
the previous output prefix, then retains the trimmed slice while writing
the cut. Segmented joins retain all segments and trimmed slices. Estimates
include allowances for headers, indexes, metadata and allocation rounding.
They cannot reserve disk space or predict exact filesystem usage.

On Linux with a C compiler, run `python3 tests/storage.py target/release/spoolcut`
and repeat with `target/release/spoolcut-desktop`. The test overrides
`statvfs` for private staging paths and checks rejection, cleanup and
publication at the estimated threshold. Run `tests/worker.py` and
`tests/direct.py` as described above and below for lifecycle and media checks.

Linux checks passed with libavformat 63. Formatting, Clippy, the locked
release build and both locked test configurations passed with 106 active
tests each. The worker lifecycle suite passed. Both release entry points
passed direct remux and storage checks. A repeated-cut MP4 measured
384,395 bytes. Both accepted 461,980 simulated free bytes and rejected
461,979 with no publication or staging residue.

The system FFmpeg lacked libx264 for fixture generation. With FFmpeg
and FFprobe 7.1.5, the audio, native-audio, pcm and interrupt cases in
`tests/stream_copy.py` passed, as did the separately enabled Qt 0.6.0
and VFR thumbnail tests. The desktop executable ran in CLI mode.
Interactive desktop use, actual disk exhaustion, large-project peak
measurements, packaged builds and Windows remain unverified here.

### 0.13.3 development checks

The direct writer uses the planner's rational presentation and decode
offsets. Video-only CFR uses picture ordinals. VFR scales source intervals
and rebases decode time at each cut. A shared decode lead accommodates
reordered pictures across speed changes. Presentation and decode tails
can fall on different packets. Native audio keeps its original video clock.
The muxer converts microseconds to the output stream time base.

Before opening the first video stream the worker installs any validated
AVC or HEVC decoder record and adds requested MKV chapters in nanoseconds.
The staged probe checks configuration, payloads, timing, requested tags
and chapter boundaries before publication. MKA uses the existing audio
exporter. ISO and WAV chapter requests remain unsupported.

With generated fixtures and codec-enabled FFmpeg tools on PATH, run
`python3 tests/timing_parity.py target/release/spoolcut /path/to/rc4/spoolcut`.
Build the reference CLI separately from `dev/1.0` at `0e07200`. The test
blocks video segment creation for the candidate and compares ordered
packet hashes, codec levels, PTS, ISO DTS and file endpoints with rc.4.

On Linux with libavformat 63, all nine comparisons passed across MP4,
MOV and MKV for repeated cuts with a shifted source origin, mixed native
and retimed VFR footage, and a shortened final frame. Formatting, Clippy,
the locked release build and 103 tests in each feature configuration
passed. An earlier concurrent Cargo run failed to locate the worker in
three tests. Both full suites passed on rerun. The worker lifecycle,
both CLI entry points in `tests/direct.py`, VFR thumbnail regression and
all 18 generated `tests/stream_copy.py` scenarios passed.

The Qt 0.6.0 comparison passed with FFmpeg and FFprobe 7.1.5. With
system tools 9.0.3 the MP4 comparison failed on the last decoded video
packet's duration (33367 µs versus Qt's 33366 µs). The complete MP4
packet table for that edit matched rc.4 with the same system tools.
Camera files, interactive desktop use, packaged builds and Windows
remain unverified for this milestone.

### 0.13.2 development checks

Direct AAC copy opens independent video and audio cursors on the same
source. Each scans to its planned stream ordinal. The worker submits whole
1024-sample frames using the indexed sample positions relative to each cut.
This keeps leading and internal gaps. The muxer interleaves the streams
across GOP boundaries. Source priming has already been excluded from the
selection and must not become an output decoder delay.

Copied PCM uses one extraction of complete packets and one verified slice
per clip. The writer releases each slice after use and keeps a continuous
sample count. Rendered and replacement PCM use the prepared raw track.
Native rendering also needs the largest decoded source, and explicit
encoding needs room for a rendered clip. In 0.13.2 estimates included a
conservative segment allowance. Audio-only exports keep their
existing audio paths and never write video segments.

Run `python3 tests/direct.py target/release/spoolcut` with generated fixtures
to exercise the direct path with segmented muxing disabled. The audio cases
check reversed cuts, delayed AAC, PCM samples, smoothing and scratch files.
The `mixed` scenario in `tests/stream_copy.py` also corrupts a staged ISO
fragment to check rejection when the probe omits the last AAC duration.

On Linux with libavformat 63, formatting and the locked release build
passed. Clippy and 102 tests passed in both default and no-default-feature
configurations. Both CLI entry points passed the direct tests, including
44.1 kHz replacement PCM. The worker lifecycle, generated fixtures,
Qt 0.6.0 CLI parity and VFR thumbnail checks passed. The stream-copy
scenarios `avc`, `hevc`, `main10`, `mixed`, `cover-art`, `short-tail`,
`pcm`, `audio`, `native-audio` and `interrupt` passed with codec-enabled
FFmpeg tools. The native audio checks compare samples against a full
decode at 44.1 and 48 kHz, including repeated cuts and intentional gaps.
Interactive desktop use, Windows, packaged builds and large-project
resource measurements remain unverified for this milestone.

### 0.13.1 development checks

The direct writer opens one input at a time and scans video packets in
decode order to reach each half-open range. Late or repeated cuts can
reread a source prefix. One reusable AVPacket feeds the single-stream
muxer. FFmpeg maintains its own I/O buffers and container indexes.
Planning and independent FFprobe verification still retain per-packet
evidence. In 0.13.1 peak space estimates included the legacy segment allowance.

After generating fixtures, run `python3 tests/direct.py target/release/spoolcut`
on Linux. The test rejects segmented muxing, observes the private staging
directory, checks ordered SHA-256 payloads and presentation times across
repeated cuts and different sources, and checks MP4 decode times and sample
durations for the non-reordered case. A deliberately altered final hash
must stop publication and leave no staging directory.

On Linux with libavformat 63, the locked release build and formatting
passed. Clippy and 101 tests passed in both default and no-default-feature
configurations. The ignored Qt 0.6.0 CLI and VFR thumbnail regressions
passed separately. Worker lifecycle and generated fixture checks passed.
Both CLI entry points passed the direct regression for MP4, MOV and MKV,
including the B-frame fixture. Removing AAC from the 30000/1001 fixture
retained all 60 selected video packet hashes for ticks 30030 through 90090
(exclusive) in each container.

The native-video, AVC, HEVC, short-tail, VFR and interruption scenarios
passed with codec-enabled FFmpeg tools. These exercise both export paths.
Windows compilation and execution, interactive desktop use, packaged
builds and large-project resource measurements remain unverified here.

### 0.13.0 development checks

On Linux, the locked release build, formatting and Clippy passed. The default
and no-default-feature suites each passed 101 tests. The two ignored tests
passed separately with the Qt 0.6.0 CLI and generated VFR fixture.
The worker lifecycle test passed against the release binaries, including
failure after completion and a competing destination. The desktop CLI and
standalone CLI exported ticks 24000 through 48000 (exclusive) from
`tests/media/export-a.mp4` with matching hashes, PTS, DTS and durations
for all 24 video packets.

The generated fixture checks and joined AAC export with no-overwrite retry
passed against local binaries. The `avc`, `audio`, `native-audio` and
`interrupt` stream-copy scenarios passed with codec-enabled FFmpeg.
The system FFmpeg lacked the x264 fixture encoder.

The Windows GNU all-targets cross-check passed. Native Windows execution,
interactive desktop qualification and packaged AppImage and ZIP testing
remain unverified for this milestone.

## Local runtime

Use local libmpv client API 2.3+, FFmpeg and FFprobe, or the bundled copies.
The libmpv build must support the desired decoders. Override the tools with
`SPOOLCUT_EGUI_MPV`, `SPOOLCUT_EGUI_FFMPEG` and `SPOOLCUT_EGUI_FFPROBE`.
The playback regression uses libmpv. On Windows, point
`SPOOLCUT_EGUI_MPV` at the DLL if it is outside the executable's package.
Import or drop local MP4, MOV or MKV files into the editor. Preview-only
clips are labeled in the Media Bin. Double-click media or drag it to the
timeline to add an instance. The preview uses Space for play/pause and
arrow keys for safe keyframes. Drag the ruler to scrub by frame.
Ctrl+wheel zooms around the pointer. Drag a clip edge to trim at safe
cuts or drag its body to reorder. The timeline previews the new layout
and scrolls near either edge while you drag. Press Esc to cancel the
gesture. Select a clip to see its source In and Out. **View** offers
separate toggles for markers, audio waveforms, thumbnails and animations. Split is
available in the timeline toolbar and with S. The timeline follows
playback while zoomed in. Changing the effective timeline FPS prompts
for confirmation and shows each clip's speed and duration changes.

Projects use the 0.6.0 JSON format with exact source PTS and rational
timeline FPS. Open an existing project, relink missing media from the
Media Bin, and use **Save**, **Save As** or **Save Copy**. Older per-clip speed
projects migrate when all clips agree on one timeline FPS. Relative
source paths resolve from the project file. If a referenced source is
missing, relink it or remove its clips to resume playback and export.
Saving records sources that have been detected as replaced and
retains their original timing information when available. Reopening such
a project requires explicit relinking before the affected clips can be
played or exported. Projects saved in recovery can also retain an
incompatible remainder for further repair.

Choose **Export…** to open Export Settings. The dialog shows the planned
resolution, exact timeline FPS, duration and retained streams. Choose an
available MKV, MP4 or MOV container. Enter the full destination with the
matching extension or use **Browse…**. Wait for automatic validation, review the
estimated sizes and choose **Export** or **Add to queue**. The editor
starts eligible native AAC timelines with 24-bit PCM in MKV. See the
[export guide](../README.md#export-productivity) for
individual files, metadata, reports and queue behavior.

H.264 and HEVC support compatible AAC-LC tracks, and MKV and MOV also
support mono or stereo 24-bit PCM. Compatible footage can
conform to the timeline rate between 0.4× and 2×, with codec level or
tier promotion when the selected pictures need it. Export checks the
staged packet hashes, stream configuration, timeline and audio samples
before creating a new destination. Audio stream copy requires native
speed. For changed speeds choose video only, explicit 48 kHz PCM
encoding or exact replacement audio. See the [audio options](../README.md#audio-and-stream-selection).

Run the audio regression with `python3 tests/stream_copy.py audio --cli target/debug/spoolcut`.
Run `python3 tests/stream_copy.py native-audio --cli target/debug/spoolcut`
for PCM byte comparisons, gap placement, smoothing and cumulative timing.
These fixtures require FFmpeg with libx264 and libx265.

## Command line

Run `target/release/spoolcut` from a source build, the AppImage with
`--cli` on Linux, or `bin/spoolcut-cli.exe` from the Windows archive.

```sh
spoolcut inspect source.mp4
spoolcut plan project.spoolcut
spoolcut export project.spoolcut output.mkv
```

Press Ctrl+C to cancel. Set `SPOOLCUT_FFMPEG` or `SPOOLCUT_FFPROBE` to
override the bundled or installed media tools.

## Compare with SpoolCut 0.6.0

Generate the synthetic fixtures with codec-enabled FFmpeg and point the
integration test at the verified 0.6.0 CLI or the extracted AppImage's
`AppRun`.

```sh
python3 scripts/fixtures.py fixtures
SPOOLCUT_060_CLI=/path/to/0.6.0/AppRun \
  cargo test --locked --test qt_060_parity -- --ignored
```

The test compares complete inspection and plan JSON, project relocation
and relinking, and H.264/AAC packet hashes and timing across all three
export containers. The Linux workflow also runs the shared stream-copy
suite against the Rust CLI.

The broader timing regression generates reordered AVC and HEVC Main 10
VFR footage. It checks mixed MOV, MP4 and Matroska timelines, packet and
decoded frame identity, rational retiming, and rejection of conflicting
decode clocks.

```sh
python3 tests/stream_copy.py broader-timing --cli target/release/spoolcut
```

Run the magnetic timeline regression with native mouse and keyboard input
on an isolated Linux X11 display. This requires Xvfb and xdotool.

```sh
xvfb-run -a -s '-screen 0 1280x800x24' python3 scripts/verify-timeline.py \
  target/release/spoolcut-desktop fixtures
```

The export settings checks run with `cargo test --locked` on Linux and
Windows. The native desktop check opens `fixtures/avc-aac-ntsc.mp4` and
`fixtures/hevc-pcm.mov` in separate timelines. It checks that MP4 is available
for Original AAC and unavailable for PCM, that the picker uses the selected extension,
and that cancelling either dialog leaves the project and destination unchanged.

## Rendering and diagnostics

eframe 0.38.0 gives the preview access to its root OpenGL context and
procedure resolver. libmpv renders into a privately owned framebuffer
backed by an egui-owned texture. The software video path instead uses an
owned, aligned libmpv pixel buffer and updates an egui texture. Both paths
use CPU video decoding. The editor does not enable hardware decoding.
System Information shows the renderer, registered media tools and preview
size. The program writes structured diagnostics to stderr.

- `SPOOLCUT_EGUI_VIDEO=auto|opengl|software` selects video presentation.
  The Cargo feature `opengl` enables libmpv OpenGL video presentation.
  Mesa llvmpipe and softpipe use libmpv software video to avoid corrupt
  OpenGL previews. An explicit OpenGL video request logs the fallback.
- `SPOOLCUT_EGUI_GUI=auto|opengl|software` selects the OpenGL context.
  The software setting requires verified Mesa llvmpipe and still uses
  glow. On Linux it uses the host Mesa driver. The Windows package includes
  an app-local WGL llvmpipe runtime in a separate folder. Auto attempts
  software startup in a new process if eframe reports a GL startup error.
- `SPOOLCUT_EGUI_MUTE=1` selects the null audio device for repeatable tests.

```sh
python3 scripts/fixtures.py fixtures --benchmark
python3 scripts/verify-fixtures.py target/release/spoolcut-desktop fixtures
SPOOLCUT_EGUI_GUI=software SPOOLCUT_EGUI_VIDEO=software \
  target/release/spoolcut-desktop --smoke fixtures
target/release/spoolcut-desktop --benchmark fixtures/bench-1080p-avc-aac.mp4 60 8
```

The [candidate workflow](../.github/workflows/rust.yml)
builds the x86-64 Linux AppImage and Windows portable ZIP and verifies
stream-copy export from each relocated package. Run the AppImage directly
on Linux or use `--appimage-extract-and-run` on hosts without FUSE. On
Windows, extract the complete ZIP and start `SpoolCut/bin/SpoolCut.exe`.
The source archives include the Git
revision, locked vendored Rust dependencies, reference packaging recipes,
corresponding native sources and build information. Linux uses the host
graphics stack. Windows software OpenGL is shipped with its matching source
and notices. No system driver installation is needed.

## Provenance

The packet planner, verified muxing, and codec level and tier checks
follow the 0.6.0 implementation in [`cpp/core` at v0.6.0](https://github.com/bugrakoc/SpoolCut/tree/v0.6.0/cpp/core). The Rust build uses FFmpeg
and FFprobe directly at runtime.

The Rust core, player integration, fixtures and test and packaging scripts
derive in part from the GPL-3.0-only Rust + Slint implementation at
`757196c4f4fc5f36b8ac8af3cc886180dc25b220`.
