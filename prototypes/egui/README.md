# SpoolCut Rust + egui

This editor is the starting point for the Rust + egui migration. See the
[project roadmap](../../ROADMAP.md#rust-and-egui-development) for what remains
to reach SpoolCut 0.6.0 parity. The development build targets native X11,
Wayland and Win32 and uses the experimental application ID
`io.github.bugrakoc.SpoolCut.EguiPrototype`. Build from this directory with
the pinned Rust toolchain and two jobs.

```sh
export CARGO_BUILD_JOBS=2
cargo fmt --all --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo test --no-default-features --locked
cargo build --release --locked
```

Use local libmpv client API 2.3+, FFmpeg and FFprobe, or the bundled copies.
The libmpv build must support the desired decoders. Override the tools with
`SPOOLCUT_EGUI_MPV`, `SPOOLCUT_EGUI_FFMPEG` and `SPOOLCUT_EGUI_FFPROBE`.
Import synthetic local MP4, MOV or MKV files. Preview-only clips are labeled
in the Media Bin. Double-click media or drag it to the timeline to add an
instance. The preview uses Space for play/pause and arrow keys for safe
keyframes. Drag the ruler to scrub by frame. Ctrl+wheel zooms around the
pointer. Drag either clip edge to trim or drag the clip body to reorder.

The project subset uses exact source PTS and the production JSON field names.
Save Copy refuses to replace an existing file. The export demonstration
supports only the included allowlisted AVC fixtures. Export validates the
packets, decoded frames and timing before publishing.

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
- `SPOOLCUT_EGUI_GUI=auto|opengl|software` selects the OpenGL context.
  The software setting requires verified Mesa llvmpipe and still uses
  glow. On Linux it uses the host Mesa driver. The Windows package includes
  an app-local WGL llvmpipe runtime in a separate folder. Auto attempts
  software startup in a new process if eframe reports a GL startup error.
- `SPOOLCUT_EGUI_MUTE=1` selects the null audio device for repeatable tests.

```sh
python3 scripts/fixtures.py fixtures --benchmark
python3 scripts/verify-fixtures.py target/release/spoolcut-egui-prototype fixtures
SPOOLCUT_EGUI_GUI=software SPOOLCUT_EGUI_VIDEO=software \
  target/release/spoolcut-egui-prototype --smoke fixtures
target/release/spoolcut-egui-prototype --benchmark fixtures/bench-1080p-avc-aac.mp4 60 8
```

The [development workflow](../../.github/workflows/rust-egui-prototype-v2.yml)
builds a Debian AppImage and a Windows portable ZIP and verifies stream-copy
export from each relocated package. The source archives include the Git
revision, locked vendored Rust dependencies, reference packaging recipes,
corresponding native sources and build information. Linux uses the host
graphics stack. Windows software OpenGL is shipped with its matching source
and notices. No system driver installation is needed.

## Provenance

Copied from SpoolCut Rust + Slint candidate
`757196c4f4fc5f36b8ac8af3cc886180dc25b220`, GPL-3.0-only:

- `edit.rs`, `media.rs`, `project.rs`, `export.rs` and the native-speed
  AVC fixture bytes with their regression tests.
- `timing.rs` with a zero default for controller state. `process.rs`
  changes tool discovery to the egui namespace and supports the sibling
  Windows software launch directory.
- `mpv.rs` retains the client ABI and load semantics. It adds an mpv
  client wakeup callback, exposes bounded packed RGB output and supports
  app-local Windows DLL dependency lookup.
- `session.rs` adapts the playback, queued load, safe seek and exact
  timeline-clock logic from the Slint controller. The GUI, native texture
  integration and interaction handling are implemented for egui.
- Fixture generation, differential verification, benchmark sampling and
  packaging scripts reuse the sibling experiment's infrastructure. The
  package has a distinct identity and adds the Windows Mesa fallback.
