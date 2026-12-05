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

Use the SpoolCut 0.6.0 release as the reference for project files, editing,
the CLI and lossless export. Retain libmpv and FFmpeg/FFprobe. The first
public Rust + egui release is planned for 0.6.1, following desktop parity
and stabilization; broader timing compatibility remains separate in 0.7.0.

This root ROADMAP.md is the sole active development roadmap. Prototype
plans and reports are historical evidence, not current instructions.
See [AGENTS.md](AGENTS.md) for development rules.

### V2 parity checkpoint — 2026-12-05

Tested candidate: [6b1564ee][rust-parity-revision]. Both packaged CLIs
reported 0.2.0; identify the tested artifacts by revision, not version.

- [x] Select Rust + egui as the future development stack.
- [x] Pass the hosted Debian/Fedora and Windows package checks documented
  in the [package validation report][rust-package-validation], including
  relocated packages and the Qt CLI comparison.
- [x] Pass 14/14 packaged Windows CLI regression groups against the
  shipped Qt 0.6.0 CLI.
- [x] Pass 15/15 applicable Linux packaged CLI regression scenarios
  using the 0.6.0 assertions, with an adapter for the AVC long-path step.
- [x] Demonstrate lossless export parity in the tested 0.6.0 scope:
  H.264/HEVC, AAC/24-bit PCM, compatible MKV/MP4/MOV, native CFR/VFR,
  video-only retiming, packet/frame identity and timestamp checks.
- [x] Pass seven Fedora shell-only supplementary checks, including
  cancellation, concurrent publication, destination preservation, source
  replacement detection, injected mux failure and staging cleanup.
- [x] Validate original DJI Osmo Action 4 4K HEVC/AAC recordings:
  selected packet identity, three-format trimmed exports, full-length
  MKV export (507.120 s, 12,678 video packets and 23,771 selected AAC
  packets), re-import/re-export and camera-derived video-only retiming.
  Retain the originals as regression fixtures. These recordings are CFR,
  not evidence of broader real-camera VFR coverage.
- [x] Pass default preview smoke tests on Fedora 45 Wayland/XWayland
  and Windows 11 QXL, including Windows bundled Mesa fallback.
- [x] Confirm smooth playback on the maintainer's RTX 4070 Ti Wayland
  workstation, including window movement/resizing and acceptable joins.
- [ ] Complete existing-project open/save, exact cut point and timeline
  rate preservation, GUI relinking and native editing parity.
- [ ] Complete packaged desktop and platform qualification in 0.6.1;
  rerun the lossless regression suites on the release candidate.

Evidence limits: Fedora used the release regression assertions rather than
a live Qt AppImage comparison; direct FUSE launch was unavailable in the
managed executor, so extract-and-run was tested. Windows reported four
active logical processors despite the intended eight-vCPU configuration.
Fedora desktop checks primarily drove internal actions; native input and
several GUI workflows remain unverified there. Physical audio audibility,
sustained/full-resolution preview, physical Windows hardware OpenGL and
mixed-DPI behavior remain open. The Fedora 4K preview smoke was muted,
used a reduced viewport and ran for about 12 seconds. The forced XWayland
OpenGL preview failed a palette/orientation assertion; forced Windows
system OpenGL failed the guest's OpenGL capability requirement. Neither
default renderer failed. These results do not establish universal
performance superiority over Qt. Earlier legacy Intel HD 3000 and GT 540M
4K OpenGL trials also showed presentation drops in the default Rust
profile; preserve this known gap and recheck it during qualification.

Prioritize feature completeness over another dedicated optimization
iteration. Revisit optimization after stabilization or if qualification
reveals a specific performance regression.

[rust-parity-revision]: https://github.com/bugrakoc/SpoolCut/tree/6b1564ee37845134711f8193837de259cf61ac34
[rust-package-validation]: https://github.com/bugrakoc/SpoolCut/blob/ff0d2fe1e3ed95225cf5e3cd700d798062dd4e70/docs/RUST_EGUI_PACKAGE_VALIDATION.md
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

## 0.6.1 — Rust migration, desktop parity and stabilization

Planned first public Rust + egui release. Complete desktop parity with
Qt 0.6.0 and the existing editing/platform follow-up before starting
0.7.0 feature development. Keep the current lossless media acceptance and
retiming rules unchanged.

### Desktop integration and editing

- [ ] Fix external file drag-and-drop into the media bin (confirmed
  failure from Dolphin on the physical Wayland host). Verify single and
  multiple files from Dolphin and Windows Explorer, including spaces and
  Unicode in filenames; check rejected input leaves project state intact.
  Native Dolphin drops and rejection of a mixed valid/invalid batch passed
  in isolated KWin Wayland. Windows Explorer and physical Wayland remain
  to be checked.
- [x] Follow the playhead by scrolling the timeline viewport during
  playback when it reaches the visible boundary. Preserve zoom and avoid
  interfering with manual trimming or scrubbing.
- [x] Move Split to the timeline toolbar on the same row as zoom controls.
- [x] Investigate incorrect In/Out marker updates on the second timeline
  instance of the same media after trimming the preceding instance.
  Check presentation, saved source cut points, timeline timing and export.

### Project and timeline behavior

- [x] Restore the missing-media preview message ("Relink or remove the
  missing media from the timeline.") and muted red fill with dashed
  borders in the media bin and timeline.
- [x] Match Qt's disabled playback/export behavior when referenced
  timeline media is missing; do not block valid timelines merely because
  an unused bin source is missing.
- [x] Refresh timeline scale, geometry and timing after successful
  relinking without requiring manual Fit. Preserve exact source PTS cuts.
- [x] Restore timeline FPS-change impact confirmation with total and
  per-clip speed/duration details. Cancel must leave the project unchanged;
  apply and undo/redo must retain exact cut points and timing.

### Renderer and platform compatibility

- [x] Investigate and resolve the forced libmpv OpenGL video
  palette/orientation failure under XWayland. Retest composed previews.
  The candidate uses libmpv software video on Mesa software OpenGL and
  logs recovery for an explicit OpenGL request. Composed playback,
  resize, seek and EOF passed on Fedora XWayland with that recovery and
  with hardware OpenGL on Nouveau NVC1.
- [ ] Verify Windows system OpenGL capability detection, clear diagnostics
  and safe fallback where appropriate; do not require unsupported QXL
  hardware OpenGL. Preserve the working default/bundled Mesa path.
  The hosted Windows candidate passed default and direct bundled Mesa
  startup and reported unsupported system OpenGL. Physical Windows
  hardware and the Windows 11 QXL guest remain open.
- [ ] Verify and improve QEMU virtualization detection.
  QEMU/KVM detection passed on Debian CI. The Windows 11 QEMU guest and
  its active vCPU count remain to be verified.
- [ ] Complete Windows and Linux clipboard validation.
  Linux passed native clip cut/copy/paste and Wayland status copying.
  Hosted Windows did not verify a pasted clip. An interactive Windows
  desktop retest remains open.
- [x] Review differing Sony ZV-E1 rejection diagnostics without relaxing
  safe cut or audio acceptance requirements.
  Both supplied clips now report unsupported `pcm_s16be`, matching Qt's
  primary diagnosis. The synthetic rejection test also requires no output.

### Release qualification

- [ ] Complete native keyboard, mouse, drag-and-drop, file picker,
  trim/split/reorder and undo/redo tests on Linux and Windows.
- [ ] Verify existing-project GUI save/reopen, relinking, export and
  cancellation, including the remaining Fedora native desktop checks.
  Fedora passed the native KDE picker, save, reopen, relink, verified
  export and cancellation checks. Windows GUI coverage remains open.
- [ ] Verify physical audio output and A/V synchronization, extended
  playback, join transitions and source/timeline EOF behavior.
- [x] Recheck legacy GPU 4K preview presentation drops and validate an
  appropriate quality-preserving renderer/profile or document its limits.
  The OpenGL gap remains on Intel HD 3000 and GT 540M. Software video
  passed a reduced-viewport recheck. See the [compatibility matrix](docs/COMPATIBILITY.md#061-release-candidate).
- [ ] Check HiDPI scaling, relocated packages and normal AppImage launch
  on supported systems. Record renderer and hardware coverage accurately;
  resolve the VM processor-count discrepancy before performance comparison.
  Both relocated packages passed smoke checks. Fedora passed a normal
  FUSE launch and a separate isolated X11 smoke at 2× scaling.
- [x] Correct version metadata, update release/build documentation and
  record results and remaining limits in the compatibility documentation.
- [ ] Repeat the complete packaged lossless export regression and DJI
  Action 4 suites on Linux and Windows; include a live Qt comparison on
  Linux when the reference AppImage is available.
  All 15 synthetic scenarios and the released Qt comparison passed on
  both packages. The available DJI trim, join and re-import passed on
  the AppImage. The long DJI original and the Windows camera rerun are
  still needed.
- [ ] Produce a 0.6.1 release candidate, complete cross-platform
  qualification and obtain maintainer approval before publishing the first
  Rust release. Begin 0.7.0 after the stabilized 0.6.1 release.
  [The AppImage and Windows ZIP from `ecf24aa`](docs/COMPATIBILITY.md#061-release-candidate)
  are available for maintainer qualification.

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
- [ ] Select a supported runtime and build/bundle the Rust + egui application,
  its graphics/runtime dependencies, libmpv and codec-enabled
  FFmpeg/FFprobe as needed. Verify license compliance,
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
