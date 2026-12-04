# SpoolCut roadmap

SpoolCut is a GPLv3 desktop and command-line editor for cutting and joining
compatible media without re-encoding. The 0.6.0 release uses C++20,
Qt 6 Widgets, libmpv and FFmpeg/FFprobe. Linux x86-64 and Windows 11
x86-64 are first-class platforms. Keep the shared core portable.

The [0.4.x public testing campaign](docs/TESTING.md) continues alongside
development. Consult the [compatibility matrix](docs/COMPATIBILITY.md)
for observed results. No automatic telemetry.

## Rust and egui development

Rust + egui is the future development stack for SpoolCut. Work continues
from the egui V2 implementation on [`develop/rust-egui`][rust-branch].
See the [Rust build guide][rust-build] and [V2 evaluation][rust-evaluation].

SpoolCut 0.6.0 is the reference for project files, editing, the CLI and
lossless export. The Rust CLI runs the shared stream-copy regression suite,
and the project integration test compares inspection, planning and export
against the 0.6.0 CLI. See the [Rust build guide][rust-build] for commands.

- [x] Open and save existing SpoolCut projects with exact cut points,
  timeline frame rates and source relinking. Match 0.6.0 CLI behavior.
- [x] Verify lossless export on Linux for the combinations supported by
  0.6.0, including H.264 and HEVC, AAC and PCM, and video-only retiming.
  Check packet identity, timestamps, cancellation and destination safety.
- [x] Build and validate the relocated AppImage on Debian and Fedora and
  the relocated ZIP on hosted Windows. Repeat the legacy 4K preview checks.
  See the [package validation report](docs/RUST_EGUI_PACKAGE_VALIDATION.md).
- [ ] Validate the portable ZIP on the Windows 11 QXL VM.
- [ ] Verify 4K preview, resize, panel dragging, and sustained playback on
  RTX 4070 Ti under Wayland.

[rust-branch]: https://github.com/bugrakoc/SpoolCut/tree/develop/rust-egui
[rust-build]: https://github.com/bugrakoc/SpoolCut/blob/develop/rust-egui/prototypes/egui/README.md
[rust-evaluation]: https://github.com/bugrakoc/SpoolCut/blob/0a7a64a79a0621086da21c7cecf8bbaff29ee1e2/docs/PROTOTYPE_V2_REPORT.md

## 0.5.0 — Lossless media and container compatibility

### Input, timeline and audio

- [x] Accept MKV input in addition to MP4 and MOV. Detect the actual
  demuxer/container rather than trusting extensions. Initially retain
  the supported H.264 and HEVC video scope, one video and one audio stream,
  safe closed-IDR boundaries and explicit rejection of unsupported data.
  Handle Matroska timestamps, coarse time bases, codec identifiers,
  decoder configuration and packet positions/lacing safely; use demuxed
  payloads where raw file offsets are not reliable.
- [x] Accept 24-bit little-endian PCM (pcm_s24le) in addition to AAC-LC
  in compatible containers. Trim at sample boundaries and preserve the
  original sample bytes, without an audio encoder. Keep complete AAC
  frames within selected video intervals and preserve the existing
  restrictions on unsafe boundaries, gaps and side data.
- [x] Allow different supported input containers on a single timeline
  when their elementary streams are demonstrably compatible. Compare
  normalized codec configuration (e.g. AVC/HEVC parameter sets and AAC
  configuration), dimensions, profile, pixel/color properties,
  audio codec, sample format, sample rate, channels and layout; do not
  require identical container-specific tags or time bases. Do not relax
  decoder configuration checks simply to make a join pass. Normalize
  timestamps and packet representation through lossless remuxing where
  necessary; reject ambiguous or unrepresentable timing, including MKV
  timestamp rounding and AAC priming/skip-sample cases that cannot be
  proved safe. Existing projects retain source-specific PTS semantics.
- [x] Allow different audio codecs and incompatible sources in the media
  bin; reject incompatible timeline additions with an actionable error
  naming both codecs or differing stream properties, leaving the timeline
  unchanged. Validate again at export. Show audio codec alongside video
  codec, resolution and frame rate in the media bin (e.g. HEVC / PCM
  24-bit or HEVC / AAC-LC).

### Export

- [x] Offer MKV, MP4 and MOV export via a shared core capability check.
  Keep MKV as the default where valid. Determine allowed output formats
  from the actual timeline streams, codec configuration, timing and the
  bundled FFmpeg muxer capabilities, not input filename extensions.
  Disable incompatible formats with a specific reason; empty or invalid
  timelines cannot export. Apply the same check to the CLI and recheck
  at export. Reject an incompatible extension or explicit format rather
  than silently switching containers or codecs.
- [x] Initially validate H.264/HEVC + AAC-LC for all three formats and
  H.264/HEVC + pcm_s24le for MKV and MOV; enable PCM in MP4 only if the
  exact muxer/codec representation and interoperability are demonstrated
  by tests. Do not infer support from a successful mux alone.
- [x] Generalize staging and verification for each output muxer, including
  container-specific timestamp resolution, edit lists, stream tags and
  codec configuration. Explicitly use stream copy; allow only proven
  lossless packet framing/metadata changes, not encoders, resampling,
  filters that alter media, dropped selected streams or silent fallback.
  If verification fails, report the reason and publish no output. Preserve
  existing destinations, cancellation cleanup and source-identity checks.
- [ ] Verify single and mixed MKV/MP4/MOV timelines and all enabled output
  formats with H.264, HEVC Main/Main 10, AAC and PCM, differing time bases,
  VFR, short tails, reordered GOPs, sample-aligned cuts and joins. Include
  negative cases (mixed codecs/configuration, unsupported tracks,
  incompatible outputs, unsafe timestamps and missing sources).
  Compare selected encoded payloads (canonicalized only where required),
  decoded video frames and exact PCM samples, A/V offsets, frame/sample
  counts, duration and playback; verify no encoder invocation and no
  regression to existing AAC exports or saved projects. Run automated
  core/desktop and packaged smoke tests plus maintainer Linux and Windows
  tests before release.

### Linux distribution compatibility

- [x] Rename future AppImage and checksum assets and CI artifacts to
  SpoolCut-<version>-Linux-x86_64.AppImage (and matching names); update
  package scripts, smoke tests, release publication tooling, documentation
  and source/checksum verification together. Preserve immutable 0.4.0
  Fedora-named downloads and their checksums.
- [x] Test the same relocated AppImage on Fedora, Debian, Ubuntu and Arch
  Linux in CI, with explicit distro versions, minimal host dependencies,
  software preview and available X11/Wayland smoke coverage. Cover
  bundled media tools, launch, import, joining and verified export.
  Distinguish automated container tests from physical desktop results.
  Invite Linux Mint and other community configurations as well.
- [x] Measure the required glibc symbol baseline across all bundled
  executables and libraries, plus host graphics ABI dependencies. Assess
  an older build environment or compatible sysroot if necessary to broaden
  distro coverage while retaining Qt >= 6.8, libmpv and codec support.
  Verify the actual package and corresponding source/license reproducibility;
  document minimum supported host baseline and failures in the compatibility
  matrix. Do not claim universal compatibility.

## 0.6.0 — Fixed timeline FPS and lossless retiming

[PR #8](https://github.com/bugrakoc/SpoolCut/pull/8) preserves the independently
releasable 0.5.0-rc.1 checkpoint at `73f64960bc1d80ae17492e7fd7b424d101ee1675`.
Its [core](https://github.com/bugrakoc/SpoolCut/actions/runs/46272581546) and
[package workflows](https://github.com/bugrakoc/SpoolCut/actions/runs/46272581553)
passed. It retains a separate maintainer checklist and packages.

- [x] Set a single nominal timeline FPS with automatic and manual modes.
  Validate all clips before changing the rate. Preserve cuts and include
  changes in undo and redo.
- [x] Support rational, lossless retiming for compatible video-only footage
  at 0.4×–2×, including short boundary intervals and validated VFR.
- Verify a common AVC or HEVC declaration for the entire video-only
  timeline. Raise AVC or HEVC level or HEVC tier within the supported
  profile and timing envelope, with complete packet identity checks.
- [x] Preserve native-speed VFR and scale variable presentation timing
  proportionally when clips are retimed.
- [x] Recognize HEVC `hev1` and AVC `avc3` with verified out-of-band
  decoder configuration, including compatible HEVC Main 10 footage.
- [ ] Complete Linux and Windows hosted validation and the combined
  [maintainer checks](docs/MAINTAINER_TESTING.md). The 0.5.0 checkpoint
  remains separately testable and releasable.

## 0.6.1 — Editing and platform follow-up

- [ ] Investigate incorrect In/Out marker updates on the second timeline
  instance of the same media after trimming the preceding instance.
  Check presentation, saved source cut points, timeline timing and export.
- [ ] Verify and improve QEMU virtualization detection.
- [ ] Finish Windows OpenGL and clipboard validation.

## 0.7.0 — Broader timing compatibility

- [ ] Expand validated VFR retiming to more camera, codec and container
  combinations, including footage with incomplete decode timestamps where
  the original timing can be recovered and proved safe.

## 0.8.0 — Audio retiming

- [ ] Investigate explicit audio-only re-encoding for speed changes, with
  optional pitch preservation. Keep video stream-copy-only.

## Before 1.0 — broader validation and stability

- [ ] Expand community hardware, graphics driver and real-footage coverage;
  test physical Windows 11 OpenGL, mixed-DPI displays, removable media
  and exFAT publication semantics where available.
- [ ] Expand accepted stream combinations only with representative
  positive and negative regression cases and proven lossless export.
- [ ] Keep filesystem, executable lookup, process cancellation, path
  handling and renderer boundaries portable for future macOS support.

## 1.0.0 — stable release and Flatpak distribution

- [ ] Continue Linux AppImage distribution and add a Linux Flatpak
  alongside it, with stable application ID io.github.bugrakoc.SpoolCut.
  During rapid pre-1.0 beta development AppImage remains the Linux
  distribution format; begin manifest/runtime feasibility work before 1.0.
- [ ] Select a supported runtime and build/bundle Qt, libmpv and
  codec-enabled FFmpeg/FFprobe as needed. Verify license compliance,
  corresponding sources, runtime updates and a reproducible manifest.
  Prefer Flathub submission where feasible; do not imply acceptance.
- [ ] Use least-privilege sandbox permissions, native file-picker portals
  where feasible, appropriate X11/Wayland and GPU access, no automatic
  telemetry and no unnecessary network access. Verify source access,
  project persistence and relinking, export staging and safe publication
  on portal-selected paths, clipboard, hardware diagnostics, preview
  fallback and lossless export. Test install/update/uninstall and
  compatibility on supported Linux hosts.
- [ ] Publish and document the Flatpak with 1.0 only after its package,
  permission, functional and redistribution checks pass.

## Future platforms

- [ ] Evaluate native macOS packaging, graphics, signing/notarization,
  filesystem and deployment requirements separately; no current support
  claim.
