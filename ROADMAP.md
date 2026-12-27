# SpoolCut roadmap

SpoolCut is a GPLv3 desktop and command-line editor for cutting and joining
compatible media without video re-encoding. The current implementation uses Rust,
egui, libmpv and FFmpeg/FFprobe. The C++/Qt 0.6.0 reference is preserved on
[`cpp-qt`](https://github.com/bugrakoc/SpoolCut/tree/cpp-qt) and `v0.6.0`. Linux x86-64 and Windows 11
x86-64 are first-class platforms. Keep the shared core portable.

The [public testing campaign](docs/TESTING.md) continues alongside
development. Consult the [compatibility matrix](docs/COMPATIBILITY.md)
for observed results. No automatic telemetry.

## Rust and egui development

Rust + egui is the active development stack for SpoolCut. Work continues
on [`main`][rust-branch], which contains the released Rust implementation
and its subsequent documentation updates.
See the [Rust build guide][rust-build] and [V2 evaluation][rust-evaluation].

Use the SpoolCut 0.6.0 release as the reference for project files, editing,
the CLI and lossless export. Retain libmpv and FFmpeg/FFprobe. The first
public Rust + egui release, 0.6.1, was published on 2026-12-05. Outstanding
qualification checks remain recorded below; the interactive timeline and
broader timing compatibility are implemented for 0.7.0.

The active Rust Cargo project is at the repository root; the old Qt and
prototype implementations are preserved in their historical branches and tags.
This root ROADMAP.md is the sole active development roadmap. Prototype
plans and reports are historical evidence, not current instructions.
See [AGENTS.md](AGENTS.md) for development rules.

Follow the release sequence below. Future milestones are planning scope,
not authorization to start them during the current release. Obtain
maintainer approval before publishing each release; use patch releases
for stabilization as needed. Keep video export stream-copy-only and make
any permitted audio re-encoding explicit. Retain local operation without
mandatory accounts or cloud services.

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
[rust-branch]: https://github.com/bugrakoc/SpoolCut/tree/main
[rust-build]: https://github.com/bugrakoc/SpoolCut/blob/main/docs/BUILD.md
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

The first public Rust + egui release was published on 2026-12-05 after
maintainer approval. The release tag and packages use `69da3da` (workflow
47518085288). The remaining qualification checks are listed below. The
release preserves the existing lossless media acceptance and retiming
rules. [SpoolCut 0.6.1](https://github.com/bugrakoc/SpoolCut/releases/tag/v0.6.1)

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
  Fedora and hosted Windows passed native clip cut, copy and paste with
  exact source cuts. Wayland status copying passed. Windows system text
  clipboard remains open.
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
  the AppImage, as did the supplied camera-derived retiming suite. The
  long DJI original and the Windows camera rerun are still needed.
- [x] Produce and verify the 0.6.1 packages and publish them after
  maintainer approval. The release includes the AppImage, Windows ZIP,
  their corresponding source archives and SHA-256 checksums.

## 0.7.0 — Interactive timeline and broader timing compatibility

**Status: Released and closed (2026-12-11).** [SpoolCut 0.7.0](https://github.com/bugrakoc/SpoolCut/releases/tag/v0.7.0)
is the published stable release at `5691f94ecb5e5e238719ec4f9a131c215bcf3d17`.
Historical candidate checklists retain their original evidence and
unverified coverage; see the final qualification record below.

Start implementation only after the stabilized 0.6.1 release has been
published. Keep the interactive timeline, broader timing compatibility and
initial export settings dialog as independently testable workstreams,
integrated and qualified together before release. Retain Rust + egui, libmpv and FFmpeg/FFprobe, the existing
single-track contiguous editing model, exact source cut semantics and
lossless export guarantees. Do not add multitrack editing, gaps, transitions,
effects or audio retiming in this milestone.

### Phase A — Direct-manipulation magnetic timeline

- [x] Introduce temporary interaction state separate from committed project
  state. Derive proposed geometry, insertion positions, valid cut points
  and ripple displacement from a consistent baseline; render the proposed
  arrangement during the gesture. Validate and commit exactly one undoable
  operation on a successful drop or trim. Escape, invalid drops and lost
  pointer capture must restore the original arrangement without modifying
  project state or undo/redo history.
- [x] Implement live clip reordering: the dragged clip follows the pointer
  immediately, neighboring clips visibly move aside, and an insertion
  indicator or placeholder shows the prospective destination before release.
  Preserve exact clip identities, source cuts, durations and timeline order
  semantics, including repeated instances of the same media.
- [x] Implement live left- and right-edge ripple trimming: clip rectangles
  grow and shrink as the pointer moves, and subsequent clips shift to
  maintain a contiguous timeline. Snap the actual proposed boundary to
  the existing validated lossless cut points, not arbitrary frames or
  merely nominal keyframes. Respect source bounds, minimum legal duration
  and existing audio/timing constraints. Show snap indicators and live
  source In/Out and duration feedback; make invalid operations clear.
- [x] Implement magnetic media-bin-to-timeline insertion with a visible
  insertion gap and live displacement of neighboring clips. Preserve
  existing compatibility checks and actionable rejection diagnostics;
  incompatible or missing media must not result in a committed invalid edit.
- [x] Add edge-triggered horizontal autoscroll during drag/resize while
  preserving zoom, pointer-to-time mapping and manual gesture control.
  Coordinate with playback-follow scrolling and scrubbing so they do not
  fight the active gesture.
- [x] Add lightweight smooth displacement animations (target approximately
  100–150 ms), clip hover and selection transitions, clear trim handles,
  and consistent visual feedback for accepted/rejected gestures. Keep the
  active dragged clip responsive and provide an option to disable decorative
  animations without disabling functional live feedback.
- [x] Add video thumbnails inside timeline clips as required 0.7.0 scope.
  Sample the visible selected source interval using the existing media
  backend, accounting for trim, retiming and VFR timestamp mapping.
  Generate thumbnails asynchronously, prioritize visible clips, use bounded
  caches and bounded worker concurrency, and reuse results across repeated
  clip instances where safe. Use placeholders while loading; invalidate
  stale results on source replacement/relink or changed sampling requirements.
  Thumbnail work must not block interaction, interfere with playback,
  alter project/export state or trigger an export encoder. Keep memory and
  GPU texture usage bounded; support a thumbnail visibility toggle for
  low-resource systems. Defer audio waveforms.
- [x] Cache validated cut-boundary information and reusable timeline
  geometry. Avoid synchronous media probing, repeated preview reloads,
  repeated project mutations and cumulative timestamp rounding during
  pointer movement. Request animation repaint only while necessary;
  maintain responsive editing on legacy hardware and software renderers.
  Preserve the existing visible safe-cut boundary indicators through
  the timeline overhaul and test their timestamp mapping and density.

Phase A passed local Linux X11 input checks under Xvfb with llvmpipe,
including visible thumbnails, live reorder and both trim edges, bin
insertion, autoscroll, cancellation, and undo/redo. The regression is
included in the Linux workflow. All 15 shared source CLI stream-copy
scenarios and Qt 0.6.0 parity passed. The desktop smoke passed with the
bundled libmpv. The host libmpv reported no active HEVC decoder. Windows
native input, physical Wayland, HiDPI, and hardware responsiveness remain
in integrated qualification.

### Phase B — Broader timing compatibility

- [x] Expand validated VFR retiming to more camera, codec and container
  combinations, including footage with incomplete decode timestamps where
  the original timing can be recovered and proved safe.
- [x] Map validated source cut timestamps to timeline coordinates using
  exact/rational timing for native-speed and retimed CFR/VFR clips.
  Use the same authoritative cut validation for interaction previews and
  committed edits; never infer safe boundaries from nominal FPS, thumbnail
  sampling or visual geometry. Preserve existing rejection behavior when
  timing or decoder safety cannot be established.

Video-only VFR clips can use a verified nominal cadence with more frequent
skipped frame intervals. MOV and MP4 can recover missing probe DTS when
the stored sample clock agrees with the indexed packets, presentation
timestamps, and available decode timestamps. Reordered Matroska clips
whose selected packets lack a verifiable decode clock are rejected.
The shared export regression exercises mixed-container AVC and HEVC Main
10 timelines at native speed and at 30000/1001, using synthetic footage.
It also simulates missing ISO probe timestamps and rejects contradictory
decode clocks. Local Rust tests cover exact cut coordinates and snapping
on native and retimed CFR and VFR clocks. The release build, all 16
stream-copy scenarios, Qt 0.6.0 parity, isolated X11 editing with software
rendering, and the local Wayland software preview smoke passed. The
camera-derived 4K HEVC Main 10 fixture preserved all 1,170 selected
packets and decoded frames in each retimed MP4, MOV, and Matroska
export. Its mixed native and retimed joins also passed in all three
containers. Windows and physical hardware coverage remain in integrated
qualification.

### Phase C — Initial export settings dialog

- [x] Open an Export Settings dialog when the desktop Export button is
  clicked, before opening the native Save As picker. Offer MKV, MP4 and
  MOV using authoritative container capability checks; disable incompatible
  formats with actionable reasons. Remember the last selected compatible
  container, falling back to a valid default when necessary.
- [x] Display a read-only summary of the actual output resolution, rational
  timeline FPS, video/audio codecs and duration. Clearly indicate stream
  copy for retained video/audio under the current lossless policy; handle
  video-only timelines accurately. Do not introduce encoding options here.
- [x] Provide Cancel and Continue to Save As. Keep the selected container
  and filename extension consistent; revalidate at execution and preserve
  existing destination protection and cancellation behavior. Closing either
  dialog must not modify the project or publish output.
- [x] Keep the dialog extensible for 0.8.0 audio/stream options and the
  0.12.0 integrated export workflow. Keep format checks and the output
  summary shared with the export planner.
- [ ] Complete native Windows qualification of both dialogs, including
  format selection, cancellation, and verified export.

On Linux with isolated X11 and the native KDE Save As picker, both
cancellation paths left the project and destinations untouched. The app
remembered MP4 across restarts and selected MKV for a PCM timeline. The
summary matched the AAC, PCM and retimed video-only fixtures. The GUI
MP4/AAC and Matroska/PCM exports matched CLI stream declarations, packet
hashes and timestamps. Rust checks, all 16 stream-copy regression
scenarios and Qt 0.6.0 parity passed locally with the bundled media tools.
The hosted Windows tests and relocated ZIP export smoke passed. The full
Windows suite exposed a longer final sample in the sparse VFR fixture with
FFmpeg 9.1. The adjusted fixture keeps its final pictures on consecutive
ticks and passed the packet, frame and decode-clock checks locally with
FFmpeg 7 and with FFmpeg 9 remuxing and probing.

### Integrated release qualification

- [ ] Add deterministic tests for interaction-state transitions, insertion
  and reorder positions, both trim edges, ripple geometry, exact snapping,
  zoom/scroll mapping, cancellation, rejected operations, repeated clip
  instances, and one-step undo/redo. Verify save/reopen preserves exact
  committed source cuts and timing; cancelled gestures must leave the
  original state unchanged.
- [ ] Exercise native mouse and keyboard workflows on Linux and Windows,
  including media-bin insertion, drag/reorder, trim, autoscroll, Escape,
  invalid edits and missing-media/relink behavior. Test HiDPI and different
  zoom levels, long timelines and clips with very different durations.
  Verify thumbnails update correctly after trimming, retiming, relinking
  and zoom changes; test cancellation, stale-result rejection and bounded
  cache/resource use.
- [ ] Measure interaction responsiveness, idle repaint activity, CPU/GPU
  and memory use on the maintainer's modern workstation, legacy hardware
  and VM/software-renderer paths. Compare against 0.6.1 and investigate
  material regressions; do not claim universal performance from VM tests.
- [ ] Rerun the complete packaged lossless regression suites, including
  original DJI Action 4 fixtures and synthetic positive/negative CFR/VFR
  and retiming cases. Add representative real-camera VFR fixtures when
  available and distinguish real-camera from synthetic coverage. Verify
  selected encoded packet identity, decoded frame/sample preservation
  where applicable, A/V timing, safe boundaries, compatible joins,
  cancellation and destination preservation. No re-encoding fallback.
- [ ] Produce cross-platform release candidates and record acceptance
  results and remaining limitations. Obtain maintainer approval before
  publishing 0.7.0. All Phase A features, including video thumbnails,
  Phase B timing work, and the Phase C export settings dialog are required
  for 0.7.0 acceptance.

#### 0.7.0-rc.1 preparation and evidence

- [x] Integrated Phases A, B and C; completed the read-only source audit
  and scheduled its follow-up findings with maintainer approval.
- [x] Record the pre-candidate qualification of revision
  `69f9f4d4f48e6c14fbbe9ca95a83ad8487d02d59`: Fedora workstation
  maintainer acceptance, Fedora isolated X11 thumbnail and POSIX timing
  qualification, and Windows 11 QEMU validation (17 CLI regression
  cases, original DJI Action 4 footage and native editing/export
  workflows). Native Windows bin insertion passed maintainer testing.
  The tested package still reported 0.6.1; this is not qualification of
  the newly versioned candidate.
- [x] Set candidate package version and lockfile to 0.7.0-rc.1 and
  prepare [candidate notes](docs/RELEASE_NOTES_0.7.0-rc.1.md).
- [x] Linux and Windows candidate CI/package jobs passed in
  [run 47635107117](https://github.com/bugrakoc/SpoolCut/actions/runs/47635107117)
  for rc.1 head `ffdda7006e83466a050d53608e6ceee26d3c196d`.
  Record artifact identities in the rc.1 notes. On 2026-12-06 the maintainer
  reported testing and accepting the rc.1 packages. No publication approval
  is implied; independent local checksum/revision inspection is not
  claimed by this documentation update.
- [ ] Keep release tagging and publication separate from preparation;
  obtain explicit maintainer approval before either.

The remaining native, hardware and performance qualification checks
above still apply. Known audit findings are not resolved by the rc.1
version bump.

### Release-candidate hardening — 0.7.0-rc.2

The maintainer has accepted rc.1. The five approved corrective
implementations and their regression tests are present at
[`fdb3743`](https://github.com/bugrakoc/SpoolCut/commit/fdb3743b9e85954a726263847e19ad2cd9438941),
with the maintainer-authorized 0.7.0-rc.2 version bump. All five targeted
regression tests passed on Linux and Windows. The
[independent corrective audit](docs/0.7.0-rc.2-INDEPENDENT-AUDIT.md)
completed on 2026-12-06 assessed M-01 and L-01 as resolved and M-02,
M-03 and M-05 as partially resolved. The unchecked items below require
the residual corrections and qualification described in the rc.3 scope.

- [x] M-01: Sample thumbnails using the authoritative conformed timeline
  clock, including quantized CFR source timestamps. Add a regression
  against independently expected presentation-frame selection.
- [ ] M-02: Cancel and join the thumbnail worker on normal application
  shutdown; verify termination and cleanup of an active stalled decoder.
- [ ] M-03: Apply cached selected-interval timing and packet validation
  consistently across committed edits, including paste, rate changes,
  project loading and relinking. Preserve recovery of unresolved projects
  and independent export-time validation.
- [ ] M-05: Detect same-path source replacement consistently at preview
  and editing boundaries; require relinking and invalidate stale
  metadata and thumbnails without per-repaint filesystem scanning.
- [x] L-01: Handle unexpected thumbnail worker disconnection, clear
  pending state and allow controlled worker recreation. Retain bounded
  concurrency, cache limits and cancellation.

#### 0.7.0-rc.2 preparation and evidence

- [x] Implement the five approved corrections, add deterministic regression
  coverage and set the manifest and lockfile version to 0.7.0-rc.2.
- [x] Linux and Windows CI/package jobs passed in
  [run 47636945864](https://github.com/bugrakoc/SpoolCut/actions/runs/47636945864).
  The tested PR merge commit `af5d1df8716b3f707d611439edf7f7f2b164c8ad`
  has the same Git tree as corrective head `fdb3743`. Linux passed 42 Rust
  tests in each feature configuration; Windows passed 41. Both passed
  the five targeted regressions, packaged stream-copy suites, Qt 0.6.0
  parity and package checksum checks. Linux also passed the extended
  X11 timeline regression. Candidate packages and matching source
  archives were generated.
- [x] Record candidate scope, artifact provenance, evidence and remaining
  gates in the [rc.2 notes](docs/RELEASE_NOTES_0.7.0-rc.2.md).
- [x] Obtain and preserve the [development-laptop qualification report](docs/0.7.0-rc.2-QUALIFICATION.md)
  for corrective revision `fdb3743`. It records successful local Rust,
  stream-copy, X11 and virtual Wayland checks, independently decoded
  thumbnail comparisons, native shutdown and relink, and original DJI
  and camera-derived export regressions. Local traces remain on the
  workstation; these results are reported evidence, distinct from
  independently inspected hosted CI.
- [x] On 2026-12-06 the maintainer reported that manual Windows rc.2
  testing passed. Individual test steps and environment were not supplied;
  do not infer additional specific coverage or formal release approval.
- [x] Complete the [focused independent source review](docs/0.7.0-rc.2-INDEPENDENT-AUDIT.md)
  of the corrective diff, related call paths, regression assertions and
  hosted logs. Two original findings are resolved and three partially
  resolved; no lossless export regression was demonstrated. The new
  reproduction conditions are source-derived and await runtime tests.
- [ ] Preserve rc.2 as the engineering baseline without implying formal
  rc.2 acceptance. Confirm final candidate downloaded inner-package
  checksums and embedded source revision on Linux and Windows before
  acceptance if not already recorded; perform only necessary supplementary
  native checks. Formal stable release approval remains separate.
- [ ] Resolve any remaining release-blocking findings and complete the
  applicable integrated qualification gates before stable release.

The historical rc.2 hardening pass did not expand media scope. PR #12
has since been merged following rc.3 acceptance.

- [x] M-04 (documentation only before stable 0.7.0; see rc.1 and rc.2 notes): Explain that a
  source whose full insertable interval fails timing or packet-coverage
  validation may contain individually safe subintervals that cannot yet
  be selected through the media-bin insertion workflow. Keep rejection
  fail-closed and diagnostics actionable. Defer the workflow resolution
  to 1.1.0 source In/Out selection; do not silently discard frames or
  introduce a separate insertion workaround.

### Release-candidate hardening — 0.7.0-rc.3

Prepared on 2026-12-10 from the rc.2 implementation at
`fdb3743b9e85954a726263847e19ad2cd9438941` and the independent audit
of documentation HEAD `a42288ecf8576132a9cd0deb70f91f713e782e49`.
Implementation took place on `feature/0.7.0-magnetic-timeline` before PR #12 was merged.
The maintainer authorized the rc.3 implementation. See the
[rc.3 notes](docs/RELEASE_NOTES_0.7.0-rc.3.md) and
[qualification report](docs/0.7.0-rc.3-QUALIFICATION.md).

The [independent audit](docs/0.7.0-rc.2-INDEPENDENT-AUDIT.md) is the
detailed technical evidence and reproduction guide. The following
checklist is the approved narrow development scope once implementation
is authorized:

- [x] RC2-M01 (release blocker): prevent POSIX non-regular source
  identity checks from blocking thumbnail worker shutdown. Use a
  nonblocking open strategy and verify the opened handle is a regular
  file; a separate precheck alone is insufficient. Preserve cancellation,
  child reaping and worker joining. Add a deterministically synchronized
  FIFO replacement regression with bounded execution and cleanup.
  Do not claim that arbitrary filesystem I/O is universally bounded.
- [x] RC2-M02 (release blocker): distinguish incomplete/invalid recovery
  state from a fully resolved validated sequence. Removing the last
  unavailable source must establish a valid sequence or retain an
  explicit recovery state with actionable diagnostics. Preserve removal
  of offending clips in any order and correct history semantics.
  Test incompatible remaining clips, further repair, undo and redo.
- [x] RC2-M03: validate all referenced timeline sources at playback
  initiation and resumption, and propagate observed mismatches into
  authoritative sticky changed state. Retain periodic refresh without
  per-repaint filesystem scanning. Test nonactive source replacement,
  immediate rejection, latching and explicit relink on Linux and Windows.
- [x] RC2-M04 (conditional scope): prefer lightweight persistent source
  identity or changed-source state via a small backward-compatible
  project-format extension. Verify save/reopen, explicit relink,
  relocation and legacy project compatibility; do not treat platform
  file IDs as portable content fingerprints. Avoid comprehensive file
  hashing, costly fingerprinting and major format migration. If a
  reliable contained correction cannot be established, document the
  session-local limitation explicitly, report the reason and defer the
  broader solution for maintainer review. Do not claim cross-session
  protection without evidence.
- [x] RC2-L01 (low, non-blocking): stage the clipboard value and publish
  only after removal succeeds. Add a failed legacy cut regression;
  address alongside recovery changes without broad clipboard redesign.

#### rc.3 qualification and release gates

- [x] Reproduce the source-derived defects with focused tests and record
  actual results, including negative cases and unchanged state on failure.
- [x] Preserve the exact source cuts, rational timing, lossless stream
  copy, independent export-time checks and destination protection.
  Retain M-04 for 1.1.0 and L-02/L-03 for 0.8.0; no new feature scope,
  export redesign, dedicated optimization or backend changes.
- [x] Set manifest and lockfile version to 0.7.0-rc.3 during implementation;
  update candidate notes and changelog, run normal full automated Linux
  and Windows CI/package suites, and record package provenance.
- [x] Produce an rc.3 qualification report covering targeted tests, CI,
  limitations and any conditional deferral. Repeat previously successful
  manual qualification only where materially affected by corrections.
- [ ] Perform focused native responsiveness checks on the modern
  workstation (idle, scrolling, thumbnails, edits and one HiDPI setup
  if available); document remaining hardware and real-camera coverage
  limitations. The rc.3 qualification report records the verified
  downloaded package checksums and embedded source revision.
- [ ] Independently review corrective changes and establish closure of
  M-02, M-03 and M-05, distinguishing any accepted limitations. Resolve
  release blockers and applicable integrated qualification gates. Obtain
  explicit maintainer approval before merging PR #12, tagging or
  publishing stable 0.7.0.

### Stable release preparation and publication

- [x] Record maintainer acceptance of the rc.3 Linux native RTX 4070 Ti
  and Windows 11 VM builds on 2026-12-11 (local date).
- [x] Verify [PR #12](https://github.com/bugrakoc/SpoolCut/pull/12) merged
  at `409500fbeaf205840c17c0178b9cadbb5bec32d3`. Only documentation
  changed relative to qualified rc.3 revision `b06a8915a8d82ea126a157c2f42516283826a843`.
  [Post-merge CI](https://github.com/bugrakoc/SpoolCut/actions/runs/48656891718)
  passed on both platforms.
- [x] Review the corrective source diff against rc.2 and the documented
  targeted regressions: nonblocking identity opens, recovery deletion,
  playback source validation, saved change markers and clipboard staging.
  No new functional changes introduced during stable preparation.
  This is a focused diff review, not a fresh exhaustive audit or runtime
  rerun. Preserve the qualification report's stated limitations.
- [x] Set Cargo manifest and lockfile to 0.7.0 and prepare
  [stable release notes](docs/RELEASE_NOTES_0.7.0.md).
- [x] Verify successful Linux and Windows builds, packaged smoke and
  regression checks in [run 48660715479](https://github.com/bugrakoc/SpoolCut/actions/runs/48660715479)
  at `5691f94ecb5e5e238719ec4f9a131c215bcf3d17`. Linux passed 48
  Rust tests in each of two feature configurations; Windows passed 45.
  Both passed packaged smoke, checksum, stream-copy and Qt parity checks.
  The maintainer verified all four downloaded SHA-256 checksums and
  all four embedded source revisions before publication.
- [x] Publish [v0.7.0](https://github.com/bugrakoc/SpoolCut/releases/tag/v0.7.0)
  on 2026-12-11 at the qualified revision. GitHub reports the release as
  immutable, latest, non-draft and non-prerelease, with both binaries,
  both corresponding source archives and four checksum assets uploaded.
  Additional native smoke tests of the stable-version packages were not
  performed; acceptance relied on native rc.3 approval, unchanged
  implementation and successful stable hosted checks.

Do not treat earlier unchecked hardware or coverage items as passed.
The maintainer accepted rc.3; remaining coverage limitations are not
evidence of a stable-version regression. Preserve approved deferrals
(M-04 to 1.1.0; L-02/L-03 to 0.8.0).

## 0.7.1 — Timeline refinement (if needed)

- [ ] Address post-0.7.0 interaction bugs, usability refinements and
  measured performance regressions without expanding media scope.

## 0.8.0 — Audio capabilities

**Status: [Published as v0.8.0](https://github.com/bugrakoc/SpoolCut/releases/tag/v0.8.0) on 2026-12-15.**
Stable revision: `5ae14ec23a56c2eb39f5572759bca0562d139237`.
The release is based on rc.2 at `948e7a9aef4e0c59092c0837c50c4f5f432909f4`.
See the [release notes and qualification limits](docs/RELEASE_NOTES_0.8.0.md),
[rc.2 checks](docs/0.8.0-rc.2-QUALIFICATION.md) and [rc.1 evidence](docs/0.8.0-rc.1-QUALIFICATION.md).
Hosted Linux and Windows qualification passed for rc.2; the separate
Windows clipboard/Import/Delete probe passed. Hosted stable Linux and Windows package checks passed, and all four release
archives passed SHA-256 and embedded revision checks. The maintainer
deferred the independent source review and remaining native qualification
for publication. The four maintainer UI findings are deferred to 0.9.0.

- [x] Support explicit audio-only re-encoding for speed changes, with
  optional pitch preservation. Retain the existing lossless video
  retiming safety envelope. Make audio encoding, output codec and settings
  explicit to the user; never silently re-encode audio. Video remains
  stream-copy-only throughout.
- [x] Support external compatible audio replacement for the edited
  sequence, including externally processed WAV within the supported
  PCM scope. Validate stream/container compatibility, alignment, exact
  duration and sample/packet coverage; preserve original compressed
  video. Report mismatches and require an explicit correction rather
  than silently stretching, padding, truncating or transcoding audio.
- [x] Support video-only and audio-only exports from the edited timeline.
  Determine available containers from the selected streams and verified
  muxer capabilities. Keep existing cut semantics and verify retained
  stream payloads, timing and safe publication. Explain missing audio
  or other unsupported output choices.
- [x] Add timeline audio waveforms using asynchronous, bounded generation
  and caching; map samples to the visible clip interval and retimed
  coordinates accurately. Reuse data safely and invalidate stale results
  on source replacement/relink. Keep preview and interaction responsive.
- [x] Add compact audio level meters to the existing playback UI, with
  appropriate channel indication and no effect on exported audio.
- [ ] Qualify supported audio operations with positive and negative
  fixtures, timing/alignment checks, sample and packet identity for
  stream-copy paths, explicit audio encoding checks where authorized,
  playback and project persistence, and full video lossless regressions.

- [x] L-02: Strengthen independent regression and runtime verification of
  per-sample presentation durations in stream-copy exports, respecting
  valid container-specific timing representations and quantization.
  Retain packet identity, PTS/DTS, aggregate duration and safe-publication
  checks. Lightweight duration assertions may be added during 0.7.0-rc.2
  qualification; any demonstrated lossless correctness defect must be
  resolved before stable 0.7.0.
- [x] L-03: Improve deterministic export preflight for the supported
  stream selections, codecs and containers using shared planner and
  muxer capability checks. Report predictable incompatibilities early
  without trial exports or promising successful execution. Retain
  execution-time verification and safe publication. The comprehensive
  export preflight and dialog overhaul remain scheduled for 0.12.0.

- [x] Remove the redundant Import button from the top toolbar. Keep the
  Import button beside the Media bin heading and preserve its existing
  import behavior. Verify the remaining button works on Linux and Windows.


### 0.8.0-rc.2 — Maintainer feedback and UI corrections

The maintainer scheduled these corrections after testing rc.1.
Implementation is complete for candidate testing. Hosted qualification
passed and stable 0.8.0 is published. The release notes record remaining
native coverage and the deferred independent review.

- [x] Separate waveforms from thumbnails in timeline clips. Increase the
  default clip height to provide a dedicated waveform area below the
  thumbnails; never overlay the thumbnails or clip label. Dynamically
  adjust clip height when the timeline panel is resized, subject to a
  usable minimum. Keep thumbnail size unchanged rather than stretching
  thumbnails to fill taller clips; give the extra vertical space to the
  waveform and scale its amplitude to the available height. Preserve
  timeline hit-testing, selection, trim handles, drag behavior and
  horizontal time mapping.
- [x] Prefer proper waveform redrawing from existing cached source peak
  data at the current viewport width, zoom and waveform height. Reuse
  the rc.1 bounded asynchronous peak cache across resize, zoom, split
  and repeated instances; aggregate cached peaks when zoomed out where
  appropriate. Preserve accurate source-cut and retimed coordinates,
  stale-result rejection and source invalidation. Do not decode audio
  again solely because the view dimensions or zoom changed; obtain
  missing data through the existing bounded asynchronous path.
  Keep visible-area drawing lightweight. Use ordinary interactive
  development checks on the existing development machine as the
  decision criterion: if redrawing during zoom and resize is responsive,
  retain proper redrawing; if it is too slow, reuse and scale cached
  waveform geometry instead. Measure or profile resize/zoom performance
  during development and qualification as useful, including longer
  timelines. Choose the rendering approach during development and ship
  it consistently; do not add an end-user benchmarking engine, hardware
  classification or automatic performance-based rendering-mode selection.
  Avoid unnecessary optimization and cache complexity.
- [x] In Export Settings, change the user-facing "Stream copy" wording
  for video-only and audio-only export options to "Lossless copy".
  This is a label change only; preserve existing stream-copy behavior,
  capability checks, explicit audio encoding consent and verification.
- [x] Put the clip speed before the filename in timeline clip labels
  (e.g. "1.25x filename"). Use bold text and a distinct, readable
  theme-compatible color for the speed alone when it differs from
  1.00x; retain ordinary styling for 1.00x and the filename. Determine
  native speed from the actual rate, not rounded display text.
- [x] Add "Exit" to the File menu, using the existing window-close
  lifecycle and unsaved-project safeguards rather than bypassing them.
- [x] Add media-bin removal and make Delete target the actively selected
  editing surface. Clicking a media-bin entry must not leave a prior
  timeline selection as the Delete target. Delete on a selected bin
  entry removes that source from the project, subject to the
  confirmation rule below; Delete on a selected timeline clip removes
  only that timeline instance. Preserve text-field and modal keyboard
  behavior. Add a timeline-clip context menu with "Remove", acting on
  the right-clicked instance rather than an unrelated selection.
- [x] For an unused media-bin source, show "Remove from media bin" in
  its context menu and remove it without a confirmation dialog. For a
  referenced source, show "Remove 1 instance from Timeline" or
  "Remove X instances from Timeline", using its actual current count.
  Both the context-menu action and Delete must require explicit approval
  before removing a referenced source. Use a clear confirmation such as
  "Remove this media from the media bin and its X instances from the
  timeline?" (with singular/plural agreement), with Cancel and Remove
  buttons. Cancel leaves the project unchanged. Confirm removes every
  timeline instance of that source and then the bin entry as one atomic,
  undoable project edit, preserving other sources, exact retained cuts,
  contiguous timeline geometry and consistent selection/playback state.
  Revalidate the source identity and count at confirmation; never leave
  dangling references. Removal affects project entries only, never the
  original media file on disk.
- [x] Highlight every timeline instance of the selected media-bin source,
  including repeated and trimmed instances, with a visual treatment
  distinguishable from active timeline selection. Update/clear the
  highlights when selection or project state changes. Related-instance
  highlighting must not make timeline clips Delete targets.
- [x] Add small, flat monochrome icons to the left of the existing
  Open..., Save, Undo, Redo, Export... and Import... button labels.
  Retain text, actions, shortcuts, disabled states and existing toolbar
  placement (Import remains beside Media Bin only). Use consistent,
  theme-aware icon size/stroke and avoid new heavy dependencies,
  emoji or decorative color.
- [ ] Qualify rc.2 on Linux and Windows: waveform separation, dynamic
  heights, waveform redraw/scale behavior during zoom and resize, trimmed and
  retimed waveform alignment, native/non-native speed label styling,
  lossless-copy wording, Exit and unsaved changes, button icons and
  import behavior, focus-safe Delete, context-menu targeting, unused
  source removal, singular/plural confirmation counts, cancellation,
  confirmed removal of repeated instances, highlighting, undo/redo and
  save/reopen. Test missing/relinked sources and playback state after
  removal, and retain all rc.1 outstanding qualification requirements
  and applicable lossless export regressions. Do not publish without
  explicit maintainer acceptance.

### Stable release preparation

- [x] Record maintainer authorization to release 0.8.0 on 2026-12-14 and
  defer the four nonblocking UI findings to 0.9.0.
- [ ] Complete independent review and disposition of remaining qualification
  limitations before publication.
- [ ] Set stable version metadata and prepare the integrated release revision;
  run Linux and Windows builds and packaged regression checks against it.
- [ ] Verify the four package and corresponding-source checksums, embedded
  source revisions, and applicable stable-package smoke tests.
- [ ] Tag and publish the verified 0.8.0 assets and matching source archives;
  finalize publication records and download links only after publication.

## 0.9.0 — Editing productivity

The maintainer approved rc.3 for stable publication on 2026-12-16. The
[stable release notes](docs/RELEASE_NOTES_0.9.0.md) record the scope and
remaining qualification limits.

Implementation candidate [0.9.0-rc.2](docs/RELEASE_NOTES_0.9.0-rc.2.md)
has undergone Windows delta qualification and maintainer testing on native
Fedora KDE Wayland with an RTX 4070 Ti. Corrective work and outstanding
qualification are scheduled for 0.9.0-rc.3 below. Cross-platform acceptance
remains open.

The following non-release-blocking findings from maintainer testing of
0.8.0-rc.2 are deferred to 0.9.0. They specify the desired behavior;
leave visual design and implementation decisions to the implementation agent.

- [x] Make right-clicking a media-bin item highlight that item and its
  timeline instances, consistently with left-clicking the item.
- [x] Improve the relational highlight linking a media-bin item to its
  timeline instances. The current yellow bars over the instances do not
  communicate their relationship to the media-bin item intuitively; make
  the relationship immediately recognizable.
- [x] Make primary click-selection highlights mutually exclusive between
  the media bin and timeline. Clicking a timeline clip must clear the
  previous media-bin primary highlight, just as clicking a media-bin item
  already clears the timeline primary highlight. Distinguish primary
  selection from the separate relational highlight between a source and
  its timeline instances.
- [x] Tone down the timeline audio waveform color so that the waveform
  remains readable but is less visually distracting.

- [x] Add multiple clip selection (Ctrl/Shift selection) with group move,
  copy, duplicate and delete. Define predictable ordering for disjoint
  selections and preserve stable clip identities, exact source cuts and
  contiguous timeline geometry. Each committed group edit is one undoable
  operation; reuse the 0.7.0 interaction architecture.
- [x] Add named, colored timeline markers. Define and test their behavior
  under ripple edits, reorder, retiming, save/reopen and undo/redo;
  preserve deterministic timeline positions and provide the marker model
  needed for chapter export in 0.12.0.
- [x] Add cut-point inspection showing static images of the last retained
  presentation frame before a join and the first retained presentation
  frame after it. Reuse thumbnail infrastructure where appropriate,
  resolve exact frame timestamps, handle VFR and reordered pictures, and
  keep asynchronous extraction bounded and independent of edit state.
- [x] Add JKL forward/reverse playback and pause controls, including
  supported speed steps. Qualify reverse navigation on supported media
  and document limitations; playback speed controls must not change
  committed project timing.
- [x] Add customizable keyboard shortcuts with sensible defaults,
  conflict handling, reset to defaults and persistent settings.
  Preserve native text-entry and platform shortcut behavior.
- [ ] Test native editing workflows, marker persistence, group editing
  and undo/redo, keyboard focus and bindings, static join frame accuracy,
  and lossless export parity on Linux and Windows.


### Release-candidate hardening — 0.9.0-rc.3

Maintainer-supplied rc.2 qualification (2026-12-16) covers the delta from
`3013ab1f8f00431adc0aabfd733cfe1b1c5114df` to
`ea0a5b623b461e0047b60daa57f340a107c83420`. Windows 11 build 26100
(QEMU/KVM, four logical processors, Mesa llvmpipe, CPU decoding) passed
frame-rate selection and validation, populated-timeline confirmation and
undo, frame-anchored marker retiming and persistence, cut navigation,
waveform visibility persistence, default-valued shortcut migration and
basic JKL transport. Packaged playback and CLI regression checks passed,
including the previously failing HEVC endpoint and synthetic 240 fps
lossless export cases. Clip controls were only partially qualified.
Native Fedora testing identified the UI findings below. These results
are not full release acceptance; preserve the stated coverage limits.

Implementation and automated package checks are recorded in the
[rc.3 qualification report](docs/0.9.0-rc.3-QUALIFICATION.md).
See the [testing guide](docs/RELEASE_NOTES_0.9.0-rc.3.md). Checked
implementation items below do not imply native cross-platform acceptance.

#### Confirmed findings and requested UX changes

- [x] Correct the outdated bundled `Read me.md`, which identifies rc.2
  as 0.7.0. Use canonical version metadata where practical to prevent
  recurrence; verify the Linux and Windows packages.
- [x] Default View > Markers to off for fresh installations. Placing a
  marker must automatically enable marker visibility. Preserve manual
  visibility controls and existing saved user preferences.
- [x] Make the marker list beneath the Media Bin independently
  collapsible and expandable.
- [x] Redesign marker rows as a single horizontal line: compact square
  color indicator/button, editable name field occupying the remaining
  width, and narrow trash-bin icon-only Remove button with an accessible
  label or tooltip.
- [x] Fix selection rendering for Media Bin items with wrapped filenames.
  Selecting an item must not insert a blank line or overlap its filename
  with the diamond indicator. Verify single-line and multiline filenames
  in selected and unselected states.
- [x] Add Save As… beside Save and under File, with configurable
  Ctrl+Shift+S by default. A successful Save As makes the new path the
  active project without modifying the original file; cancellation or
  failure must preserve the active path and project state. Retain the
  current project format and extension policy; the extension change
  remains scheduled for 0.11.0.
- [x] Add Reveal file location to the Media Bin item context menu. Open
  the source's containing directory in Windows Explorer, Dolphin or
  the applicable platform file manager, selecting the file where
  supported. Fall back to opening the directory and handle missing
  files or unavailable file managers gracefully.
- [x] Restore visual movement animation and feedback for multi-selected
  timeline clips, consistent with single-clip movement and lightweight
  rendering. Cover contiguous and disjoint selections; preserve relative
  ordering, magnetic displacement, exact cuts, keyframe constraints,
  undo and drag cancellation semantics.

#### Outstanding qualification and release gates

The following are coverage gaps, not established product defects.
Investigate and correct demonstrated regressions only; do not introduce
a dedicated optimization or benchmarking subsystem.

Linux X11 held-gesture samples, a valid internal keyframe split and
custom profile migration passed. 4K HEVC reverse stalled on the tested
machine with both software and GPU rendering. The rc.2 software control
reproduced the stall. Windows interactive coverage, physical audio,
and real-camera 240 fps remain open.

- [ ] Verify live Media Bin drag-row and copy-cursor feedback, proposed
  ordering for disjoint group moves, and continuous trim-grip/keyframe
  rendering during gestures on Linux and Windows.
- [ ] Qualify reverse shuttle cadence, responsiveness and playhead
  synchronization with representative high-resolution and long-GOP
  footage on native and software-rendered setups. Basic reverse transport
  passed; smoothness is not yet established.
- [x] Seed an rc.1 profile with non-default bindings for the migrated
  previous/next keyframe and auxiliary Redo actions. Verify upgrade
  preserves custom assignments and resolves or reports conflicts with
  new cut-navigation and Save As shortcuts. Existing default-valued
  migration passed on Windows.
- [ ] Complete physical audio playback, valid internal clip splitting,
  and real-camera 240 fps lossless export qualification where suitable
  footage is available. Retain synthetic regression fixtures and report
  unavailable hardware or media as unverified, not passed.
- [ ] Rebuild and qualify rc.3 for Linux and Windows, preserving the
  applicable rc.2 regression evidence and verifying the new changes.
- [x] Obtain explicit maintainer approval for stable publication.

## 0.10.0 — Media management

Maintainer approved rc.2 for stable publication on 2026-12-17.
See the [stable release notes](docs/RELEASE_NOTES_0.10.0.md) for the
qualification evidence and outstanding coverage limits.

[0.10.0-rc.1 qualification](docs/0.10.0-rc.1-QUALIFICATION.md) records
the tested source, package results and limits of hosted desktop coverage.

- [x] Add batch file and folder import with explicit import ordering
  (e.g. filename or recording date), responsive inspection, cancellation
  and clear per-source failures. Retain existing compatibility and
  project-state safety rules.
- [x] Add media-bin compatibility indicators for the current timeline,
  with accessible distinctions and explanations for compatible footage,
  supported retiming and incompatible/unknown cases. Refresh as the
  timeline rate or stream configuration changes.
- [x] Add a compatibility inspector exposing the authoritative validator's
  differing stream properties, timing constraints and actionable reasons.
- [x] Extend the existing relinking workflow to find and validate multiple
  missing sources, including moved folders. Require disambiguation for
  ambiguous matches and validate every replacement against existing cuts
  and timing before committing; keep unresolved sources identifiable.
- [x] Add a bounded persistent media inspection cache with reliable source
  identity/change detection, schema and backend version invalidation,
  safe writes and graceful recovery from corrupt/stale records. Treat the
  cache as an optimization, not a substitute for authoritative export
  and source replacement checks.
- [x] Test large batches, Unicode and long paths, changed/replaced media,
  partial failures, cache invalidation, bulk relinking and exact project
  cut preservation on both platforms.

### Desktop UI improvements

- [x] Add an "About SpoolCut..." entry under Help that opens an About
  dialog showing the application name and current version from canonical
  version metadata.
- [x] Make clicking a marker in the Markers list seek the timeline
  playhead to that marker's exact timeline position and update the preview.
  Bring the position into view when necessary; retain existing marker
  name, color and removal controls without unintended edits or seeks.
- [x] Improve the horizontal timeline scrollbar at the bottom-left of the
  window. Widen its usable track for easier interaction. Scale the
  draggable thumb inversely with timeline zoom: enlarge it when zooming
  out and shrink it when zooming in, reflecting the visible fraction of
  the timeline while retaining a usable minimum grab size. Show the
  playhead position across the full timeline range as a thin vertical
  indicator in the same red color as the timeline playhead. Keep the
  thumb and indicator synchronized with scrolling, zoom, seeking,
  playback, timeline edits and window resizing.
- [x] Move the existing Export button to the far right of its current
  row, preserving its action and enabled/disabled behavior.
- [x] Verify the About dialog, marker navigation, scrollbar geometry and
  playhead indicator across zoom levels and window sizes, and Export
  button alignment on Linux and Windows.

### Release-candidate hardening — 0.10.0-rc.2

The [rc.2 qualification report](docs/0.10.0-rc.2-QUALIFICATION.md) covers
the maintainer findings from rc.1 testing and the limits of desktop checks.

- [x] Fix progressively widening marker rows. Use consistent, bounded row
  widths regardless of insertion order or label content. Keep edit and
  delete controls accessible when resizing the Markers panel; test multiple
  markers, long names, narrow panels and repeated resizing.
- [x] Replace the marker label edit button's `...` text with a compact
  pencil icon and an accessible "Edit marker name" tooltip or label.
- [x] Complete the About SpoolCut dialog with the application icon and a
  clickable repository link (https://github.com/bugrakoc/SpoolCut) opening
  in the default browser. Retain the canonical application version.
- [x] Use the Save icon for Save As… instead of the Export icon, consistently
  wherever the action is represented.
- [x] Make Export Settings retiming-aware. When all timeline clips are at
  exactly native speed (1.00×), hide Encode audio options but retain the
  explicit 24-bit PCM replacement option where applicable. When any clip
  is retimed, show applicable audio encoding options and default to a
  valid retiming-compatible option rather than Copy all timeline streams.
  Recalculate on opening Export Settings and when timeline retiming changes;
  prevent stale invalid selections. Respect audio presence and authoritative
  stream/container capability checks, preserve explicit audio encoding
  consent, and keep video export stream-copy-only.
- [x] Qualify these fixes on Linux and Windows, including marker layout and
  controls, About and Save As presentation, native-speed and retimed
  timelines (including mixed speeds and video-only cases), option visibility,
  default selection, stale settings and lossless video export regression.

## 0.11.0 — Project management and reliability

**Approved for [stable publication](https://github.com/bugrakoc/SpoolCut/releases/tag/v0.11.0) on 2026-12-24.** See the [release notes](docs/RELEASE_NOTES_0.11.0.md) and [Windows qualification report](docs/0.11.0-rc.1-WINDOWS-QUALIFICATION.md) for coverage and remaining gaps.

- [x] Adopt `*.spoolcut` as the default project filename extension instead
  of `*.spoolcut.json`, allowing a dedicated application file association.
  Keep the existing JSON serialization and schema unchanged. Update project
  Open/Save As filters, default naming and extension handling; retain loading
  support for legacy `*.spoolcut.json` files without requiring manual renaming.
  Verify GUI and CLI project loading/saving on Linux and Windows, including
  backward compatibility and preservation of exact cuts and timeline timing.
  OS-level file association registration is outside this extension-only task.
- [x] Add periodic autosave to separate recovery files, using safe atomic
  writes and bounded recovery retention. Include unsaved new projects.
- [x] Add crash recovery with explicit restore/discard choices; never
  silently overwrite the user's manually saved project. Handle corrupted
  or incomplete recovery records and missing sources safely.
- [x] Add recent projects with convenient reopening and handling of
  missing or moved project files.
- [x] Add compact visual undo history via a popover or collapsible panel.
  Allow navigation to retained history states with consistent undo/redo
  semantics and minimal permanent UI space.
- [x] Qualify interrupted writes, simulated crashes, recovery selection,
  backward-compatible project loading, history navigation, and
  preservation of exact source cuts and timeline timing.

## 0.12.0 — Export productivity

**Approved for [stable publication](https://github.com/bugrakoc/SpoolCut/releases/tag/v0.12.0) on 2026-12-26.**
See the [release notes](docs/RELEASE_NOTES_0.12.0.md), [RC2 qualification](docs/0.12.0-rc.2-QUALIFICATION.md)
and [Windows retests](docs/0.12.0-rc.2-WINDOWS-QUALIFICATION.md).

- [x] Overhaul the Export Settings dialog with an editable full output
  path (directory and filename) and a Browse button for optional native
  Save As selection. Replace Continue to Save As with a direct Export
  action; users can enter or edit the destination without a mandatory
  file picker. Validate path, extension/container consistency, destination
  collisions and writable destination using the existing safe-publication
  policy; never silently overwrite or change formats. Integrate destination
  selection with preflight, space checks and queued-job settings.
- [x] Add export preflight using the authoritative export planner and
  capability checks. Show actionable problems before starting, and
  revalidate at execution.
- [x] Estimate output file size from retained media payloads and relevant
  container overhead; distinguish estimates from verified final size.
- [x] Estimate required temporary and destination disk space and warn
  about insufficient capacity. Account for staging and joining strategy.
- [x] Add a sequential export queue for multiple jobs/projects using the
  existing planner, cancellation, verification and safe publication
  mechanisms. Capture job inputs/settings consistently, recheck sources
  when executing and handle failures without damaging other jobs.
- [x] Add individual timeline clip export, preserving the edited clip
  intervals, retiming and selected stream policy with safe output naming.
- [x] Expose lossless verification results in a user-facing export report
  with optional file export. Distinguish actual stream-copy verification
  from explicitly encoded audio and accurately disclose verification scope.
- [x] Add editing of supported descriptive container metadata such as
  title, author and description, with format capability checks.
- [x] Export timeline markers as optional chapter metadata in supported
  containers. Validate chapter positions and container representation.
- [x] Add chapter-based individual file export from timeline markers.
  Make chapter boundaries and any required safe-cut snapping explicit;
  preserve exact authorized cut points and report unrepresentable cases.
- [x] Test queued cancellation/failure, destination collisions, insufficient
  disk space, metadata/chapter representation, individual exports and
  report accuracy. Reuse the full lossless export regression suites.

## Before 1.0 — broader validation and stability

**[1.0.0-rc.1 review](docs/1.0.0-rc.1-QUALIFICATION.md)** on `dev/1.0`.
The keyframe layer is implemented. Windows zoom verification remains open.

### Timeline readability

- [x] Format timeline ruler time labels as elapsed time with hundredths:
  `0:00.00` through `59:59.99`, then `1:00:00.00` and onward for
  positions at or beyond one hour. Use `M:SS.hh` below one hour and
  `H:MM:SS.hh` thereafter, based on each label's position rather than
  total timeline duration. Preserve exact internal timing and cut semantics.
  Verify minute/hour rollover and long timelines at different zoom levels.
- [ ] Hide the entire timeline keyframe-marker layer when zoomed out far
  enough that keyframe markers become too densely spaced to be useful,
  instead of selectively omitting individual markers. Restore the layer
  automatically when zooming back in to a readable scale. Use a consistent
  screen-space readability threshold; preserve keyframe navigation,
  snapping, validated cut points and other timeline markers. Verify zoom
  transitions and dense/irregular keyframe spacing on Linux and Windows.

### Project persistence

- [x] Save the timeline playhead position in project files and restore it
  when reopening a saved project. Preserve exact timeline timing and
  cut points; accept older project files without a stored position and
  handle out-of-range positions safely.

### Export settings and queue usability

- [x] Gray out and disable "Embed markers as chapters (MKV only)" when
  MP4 or MOV is selected in Export Settings. Prevent a previously checked
  MKV-only option from affecting non-MKV exports; re-enable the control
  when MKV is selected.
- [x] Add a Queue button next to Export on the main UI that opens the
  export queue directly, without opening Export Settings. Show the
  current number of queued items on the button and keep it up to date.
- [x] Run export preflight automatically instead of requiring a dedicated
  Preflight button. Refresh validation and estimates when relevant
  settings or inputs change; show actionable errors and prevent execution
  or queue submission with invalid or stale preflight results. Retain
  authoritative revalidation at execution.
- [x] Format the duration in Export Settings using the same elapsed-time
  convention as the timeline ruler specified above: `M:SS.hh` below one
  hour and `H:MM:SS.hh` from one hour onward. Preserve exact internal timing.
- [x] Add a horizontal separator immediately above the Title text box in
  Export Settings, visually separating descriptive metadata from the
  preceding export options.
- [x] Add an Edit button beside Remove for each pending queue item. Open
  Export Settings with that item's captured project and existing settings,
  and allow changes to be saved back to the same item after validation.
  Cancel leaves the item unchanged; do not replace its captured project
  with the currently open project or add a duplicate queue item.
- [x] Show a progress bar while the export queue is running, reflecting
  overall queue progress. Keep it synchronized with job execution and
  handle completion, failure and cancellation without reporting unfinished
  work as successfully exported.

### 1.0.0-rc.3 — Audio export timing, compatibility and efficiency

Complete these items before 1.0. For eligible native-speed AAC timelines,
this milestone changes the default audio policy while retaining explicit
stream copy. Keep video lossless and verify selected pictures and timing
in both modes. Preserve existing retiming and replacement workflows.

See the [rc.3 Linux checks and remaining qualification](docs/1.0.0-rc.3-QUALIFICATION.md).

#### Export choices

- [x] Default to **24-bit PCM (Recommended)** for native-speed AAC. Decode
  without additional lossy compression. Explain the larger output size and
  sample-accurate cuts. Default video exports to MKV.
- [x] Offer **Original AAC (Lossless copy)** to preserve compressed packet
  payloads and planned timestamps. Explain that complete-packet cuts can
  leave gaps that players and editors may handle differently. Never collapse
  gaps, insert approximate silent AAC frames or re-encode AAC.
- [x] Offer the combinations below when supported by the installed tools.
  Update container choices, extension, estimates and automatic preflight
  together. Keep the selected policy explicit when changing containers.
  Carry settings through queue submission, editing and execution. Apply
  the same validation and verification to CLI exports.

| Native-speed AAC source | 24-bit PCM | Original AAC |
| --- | --- | --- |
| Video with audio | MKV, MOV | MKV, MOV, MP4 |
| Audio only | WAV | M4A, MKA |

#### Sample-accurate PCM rendering

- [x] Share one renderer between WAV and video with PCM. Decode each original
  source with sufficient decoder context, including packets that straddle
  cuts. Trim decoded samples to the selection. Never substitute silence for
  available samples excluded by the whole-packet copy policy.
- [x] Preserve the source sample rate and supported channel layout. Derive
  sample positions from absolute rational timeline boundaries to avoid
  cumulative rounding drift. Write signed 24-bit PCM.
- [x] Replace blanket rejection of discontinuous AAC clocks with exact
  silence insertion only for verified missing source coverage, including
  leading, internal and trailing gaps. Reject overlaps and ambiguous or
  unverifiable timing. Identify the source, clip, timestamp and discrepancy
  where available.
- [x] Before publication, verify the rendered sample count, continuous
  timing, alignment with the timeline and output PCM payload against the
  rendered samples.

#### Optional cut smoothing

- [x] Add **Smooth audio cuts**, unchecked by default, for rendered PCM
  in video and WAV exports. Disable it for all stream copies, including
  direct PCM copy. Explain in the tooltip that short fades modify samples
  near cuts to reduce clicks. Preserve the setting per queued job.
- [x] Apply a fixed 5 ms half-cosine fade-out before each eligible cut and
  a 5 ms half-cosine fade-in after it. Use the same envelope on all channels.
  Shorten fades on short clips to avoid overlap. Keep every sample position
  and the exact duration. Never mix clips or include out-of-selection audio.
- [x] Skip continuous joins between adjacent selections of the same source.
  Leave the outer export boundaries untouched. Defer adjustable durations
  and overlapping crossfades until after 1.0.

#### Audio-only staging and disk space

- [x] Stage only audio for lossless audio-only exports. Remove video packet
  copying, video intermediates and video-specific staging work. Preserve
  packet selection, timestamps, payload verification, cancellation and cleanup.
- [x] Base temporary space estimates and free-space checks on actual staging
  needs. Verify that larger video payloads do not increase audio-only scratch
  requirements for identical audio selections.

#### Release qualification

- [ ] Test continuous and gapped AAC, previously exported files, cuts inside
  AAC packets and timelines with 1, 10, 50 and 100 joins across supported
  sample rates, frame rates and containers. Verify AAC hashes and timing.
- [ ] Use deterministic fixtures to check PCM against decoded source slices,
  exact silence placement, no artificial gaps and no cumulative drift.
  Check both WAV and video exports. Verify smoothing off and on, including
  short clips, stereo, continuous splits and unchanged export boundaries.
- [ ] Qualify on Linux and Windows, including queue edits, low disk space,
  cancellation and cleanup. Check playback, sync and reimport with SpoolCut,
  FFmpeg/FFprobe, mpv, VLC, GStreamer, Windows Media Player and independent
  editors where available. Record unverified combinations separately.

### 1.0.0-rc.4 — Responsive Export settings

See the [rc.4 regression checks and coverage limits](docs/1.0.0-rc.4-QUALIFICATION.md).

- [x] Hide **Smooth audio cuts** whenever it is unavailable. Verify that
  switching export options hides the checkbox immediately when ineligible
  and restores it when eligible again.
- [x] Keep controls visible and interactive while checks run. Update container
  choices immediately from known compatibility rules. Show any pending check
  inline and gate export and queue submission until current settings pass.
  Preserve PCM, explicit AAC stream copy, retiming and replacement workflows.
- [x] Cache FFmpeg capabilities per tool for the session. Reuse compatible
  source inspection results across option changes and preflight, invalidating
  them when source identity or required inspection data changes. Keep final
  source integrity and export validation checks.
- [x] Validate metadata locally and rerun only affected checks. Coalesce rapid
  edits into one background preflight for the latest settings and discard
  stale results, including failures.
- [ ] Verify on long, multi-source timelines on Windows and Linux. Switch
  audio modes and containers rapidly and edit metadata. Confirm no dialog
  resets, redundant source scans or repeated muxer queries. Verify changed
  sources and incompatible settings still block submission.

### Broader qualification

- [ ] Expand community hardware, graphics driver and real-footage coverage;
  test physical Windows 11 OpenGL, mixed-DPI displays, removable media
  and exFAT publication semantics where available.
- [ ] Expand accepted stream combinations only with representative
  positive and negative regression cases and proven lossless export.
- [ ] Keep filesystem, executable lookup, process cancellation, path
  handling and renderer boundaries portable for future macOS support.

## 0.13.x — Isolated export worker and streaming remux

The completed 1.0.0-rc.4 on `dev/1.0` is the reference for this work.
Develop on `dev/0.13`. Pause 1.0 qualification for this export change
only. Use numbered releases throughout this series. Keep existing export
paths available for unsupported cases during development and preserve
all user-facing capabilities in each release.

### 0.13.0 — Workspace and worker isolation

- [ ] Separate shared core, desktop, public CLI and internal
  `spoolcut-export` crates. Keep direct FFmpeg bindings in the headless
  worker. Run the existing exporter through it first.
- [ ] Have desktop and CLI launch one bundled child per active job by
  trusted path. Keep queue ownership in the parent. Exchange versioned
  JSON lines over stdin/stdout for job details, progress, cancellation,
  errors and completion. Reserve stderr for diagnostics.
- [ ] Check worker compatibility before writing. Handle missing dependencies,
  cancellation, child failure and parent exit without orphaned jobs,
  unintended publication or loss of editor state.

### 0.13.1 — Direct video remuxing

- [ ] Start with video-only export. Read planned compressed packets from
  original sources through libavformat and write one seekable staged
  output beside the destination. Eliminate intermediate video segments.
- [ ] Preserve packet payloads, exact cut ranges, codec configuration,
  decode and presentation order, and final frame duration. Bound buffering,
  document unsafe bindings and retain independent verification and safe
  publication without overwriting existing files.

### 0.13.2 — Audio integration

- [ ] Interleave copied AAC and integrate existing PCM copy and rendering
  paths. Preserve sample-accurate cuts, intentional gaps, sync, audio
  defaults and optional smoothing. Keep audio-only jobs free of video
  staging. Retain necessary audio scratch files and account for their peak.

### 0.13.3 — Timing and container parity

- [ ] Cover fixed-rate retiming and supported VFR cases with rational
  timestamp conversion. Verify B-frames, repeated sources, mixed speeds,
  discontinuities and tail corrections against rc.4.
- [ ] Match supported MKV, MOV, MP4 and audio-only combinations, metadata,
  chapter rules and rejection of incompatible inputs.

### 0.13.4 — Queue and storage integration

- [ ] Connect all supported desktop and CLI modes to the new backend.
  Preserve responsive automatic preflight, queue editing, progress and
  cancellation. Recheck available space at execution.
- [ ] Estimate peak concurrent files per filesystem. Count the staged
  output once, include actual audio scratch and muxing overhead, and
  exclude duplicate video storage on streaming paths. Keep estimates
  accurate for any remaining legacy paths.

### 0.13.5 — Cross-platform qualification

- [ ] Test packaged Linux AppImage and Windows 11 portable ZIP builds
  with bundled worker and matching native libraries. Exercise both entry
  points, protocol mismatch, crashes, cancellation, disk exhaustion,
  cleanup, destination races and verification failures.
- [ ] Compare packet hashes, timestamps, decoded audio samples, sync,
  duration and metadata against the plan and rc.4. Measure peak disk use,
  I/O, memory and elapsed time on large projects and legacy hardware.
  Demonstrate a video copy export with space for one output plus overhead
  but insufficient space for the old intermediate segments.

### 0.13.6 — Exporter rollout

- [ ] Resolve qualification findings and require parity across supported
  modes before retiring segmented video staging. Confirm that video
  exports need no second video-sized working copy. Publish measured
  results, remaining audio storage requirements and updated documentation.

### 1.0.0-rc.5 — Resume release qualification

- [ ] After acceptance of 0.13.6, integrate the qualified series into
  `dev/1.0` and repeat full release qualification. Keep unrelated feature
  work deferred and retain all outstanding 1.0 release gates.

## 1.0.0 — stable release and Flatpak distribution

Treat 1.0.0 as stabilization and distribution qualification of the
approved pre-1.0 feature set. Address release-blocking defects before
publication.

- [ ] Complete full cross-platform regression and native desktop
  qualification, including project backward compatibility, legacy
  hardware, measured performance bottlenecks, AppImage and Windows
  packages, and safe export behavior.
- [ ] Finalize user documentation, keyboard shortcut reference,
  compatibility matrix and release acceptance records.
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

## Post-1.0 development

The following features are scheduled only after the stable 1.0.0 release.
Qualify each milestone independently on supported platforms before
publication. Retain the single-track editing model, explicit audio
encoding policy and stream-copy-only video export.

## 1.1.0 — Source workflow improvements

- [ ] Add Source and Timeline modes to the existing preview panel, using
  one active player, one video surface and shared playback controls.
  Open source preview from the media bin; timeline interaction returns
  to timeline preview. Keep source and timeline positions/state distinct.
- [ ] Add source In/Out selection snapped to validated lossless cut
  boundaries, with selected duration feedback and insertion of the chosen
  interval into the timeline. Preserve compatibility checks and exact
  source PTS semantics.
  Resolve M-04 by allowing selection and insertion of independently
  validated safe subintervals of otherwise non-insertable sources,
  including VFR sources with unprovable decode timestamps outside the
  selected interval. Reject unsafe selected intervals; preserve all
  retained frames and existing timing and audio-coverage guarantees.
- [ ] Add media-bin search, filtering (including compatibility and media
  properties) and sorting by name, date, duration and relevant properties.
- [ ] Test source/timeline switching, keyboard and pointer interaction,
  exact selected cuts, repeated insertion and missing/incompatible sources.

## 1.2.0 — Hardware acceleration and adaptive preview

- [ ] Add optional hardware-accelerated video decoding through libmpv,
  evaluating supported VA-API, NVDEC and Windows hardware decoding paths.
  Detect capabilities, report the actual decoder and recover safely to
  software decoding when initialization or playback fails.
- [ ] Add adjustable/adaptive preview rendering quality. Evaluate optional
  local proxy previews for difficult footage; if implemented, validate
  source-to-proxy time mapping and keep original media authoritative for
  cut selection, inspection and export.
- [ ] Qualify physical GPU/driver combinations, fallback, seeking,
  synchronization and resource use; verify preview settings do not affect
  export correctness.

## 1.3.0 — Extended audio compatibility

- [ ] Expand supported PCM sample formats with exact sample preservation
  and validated container mappings.
- [ ] Add FLAC audio import/export for demonstrably compatible stream and
  container combinations; verify lossless framing, timing and samples.
- [ ] Support multiple audio tracks with explicit selection/preservation
  through media properties and export settings. Keep the existing
  single-track editing interface; validate track correspondence,
  configuration, sample/packet coverage and synchronization.
- [ ] Add representative positive and negative fixtures for each supported
  combination and retain prior single-audio-stream regression coverage.

## 1.4.0 — Rotation and HDR compatibility

- [ ] Preserve and correctly interpret supported rotation/display
  transformation metadata in preview and exported containers.
- [ ] Preserve and validate supported HDR metadata, including applicable
  stream and container signaling, and ensure appropriate preview
  presentation. Validate joins and reject incompatible or ambiguous
  metadata combinations; verify metadata and retained video payloads.

## 1.5.0 — ProRes support

- [ ] Add validated ProRes import, editing and stream-copy export for
  explicitly supported profiles and containers. Establish safe cut,
  configuration, timing and join rules with positive/negative fixtures.

## 1.6.0 — VP9 support

- [ ] Add validated VP9 import, editing and stream-copy export for
  explicitly supported profiles and containers. Establish random-access,
  reference dependency, configuration, timing and join safety rules with
  positive/negative fixtures.

## 1.7.0 — AV1 support

- [ ] Add validated AV1 import, editing and stream-copy export for
  explicitly supported profiles and containers. Establish random-access,
  reference dependency, bitstream configuration, timing and join safety
  rules with positive/negative fixtures.

## Future platforms

- [ ] Evaluate native macOS packaging, graphics, signing/notarization,
  filesystem and deployment requirements separately; no current support
  claim.
