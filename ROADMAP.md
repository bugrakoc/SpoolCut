# SpoolCut roadmap

**In progress — 0.13.5.** W1 passed on the hosted Windows runner.
Resume with the full DJI comparison and Windows 11 VM retest on
`dev/0.13`. See the [0.13.5 evidence](docs/0.13.5-QUALIFICATION.md).
The [changelog](CHANGELOG.md) covers previous releases.

## 0.13.x — Isolated export worker and streaming remux

The completed [1.0.0-rc.4](docs/1.0.0-rc.4-QUALIFICATION.md) on `dev/1.0` is the reference for this work.
Develop on `dev/0.13`. Pause 1.0 qualification for this export change
only. Use numbered releases throughout this series. Keep existing export
paths available for unsupported cases during development and preserve
all user-facing capabilities in each release.

### 0.13.0 — Workspace and worker isolation

- [x] Separate shared core, desktop, public CLI and internal
  `spoolcut-export` crates. Keep direct FFmpeg bindings in the headless
  worker. Run the existing exporter through it first.
- [x] Have desktop and CLI launch one bundled child per active job by
  trusted path. Keep queue ownership in the parent. Exchange versioned
  JSON lines over stdin/stdout for job details, progress, cancellation,
  errors and completion. Reserve stderr for diagnostics.
- [x] Check worker compatibility before writing. Handle missing dependencies,
  cancellation, child failure and parent exit without orphaned jobs,
  unintended publication or loss of editor state.

[Development checks and coverage limits](docs/BUILD.md#0130-development-checks)

### 0.13.1 — Direct video remuxing

- [x] Start with video-only export. Read planned compressed packets from
  original sources through libavformat and write one seekable staged
  output beside the destination. Eliminate intermediate video segments.
- [x] Preserve packet payloads, exact cut ranges, codec configuration,
  decode and presentation order, and final frame duration. Bound buffering,
  document unsafe bindings and retain independent verification and safe
  publication without overwriting existing files.

[Initial coverage and development checks](docs/BUILD.md#0131-development-checks)

### 0.13.2 — Audio integration

- [x] Interleave copied AAC and integrate existing PCM copy and rendering
  paths. Preserve sample-accurate cuts, intentional gaps, sync, audio
  defaults and optional smoothing. Keep audio-only jobs free of video
  staging. Retain necessary audio scratch files and account for their peak.

[Audio coverage and development checks](docs/BUILD.md#0132-development-checks)

### 0.13.3 — Timing and container parity

- [x] Cover fixed-rate retiming and supported VFR cases with rational
  timestamp conversion. Verify B-frames, repeated sources, mixed speeds,
  discontinuities and tail corrections against rc.4.
- [x] Match supported MKV, MOV, MP4 and audio-only combinations, metadata,
  chapter rules and rejection of incompatible inputs.

[Timing and container checks](docs/BUILD.md#0133-development-checks)

### 0.13.4 — Queue and storage integration

- [x] Connect all supported desktop and CLI modes to the new backend.
  Preserve responsive automatic preflight, queue editing, progress and
  cancellation. Recheck available space at execution.
- [x] Estimate peak concurrent files per filesystem. Count the staged
  output once, include actual audio scratch and muxing overhead, and
  exclude duplicate video storage on streaming paths. Keep estimates
  accurate for any remaining legacy paths.

[Queue and storage checks](docs/BUILD.md#0134-development-checks)

### 0.13.5 — Worker crash recovery and cross-platform qualification

**Handoff.** The Linux and Windows builds passed at
[`56f8847`](https://github.com/bugrakoc/SpoolCut/actions/runs/52369624091).
The [qualification report](docs/0.13.5-QUALIFICATION.md) records checksums
and measurements for the earlier [`d2ab88e` package pair](https://github.com/bugrakoc/SpoolCut/actions/runs/52339378075).
The intervening commits updated tests, workflow and documentation.
Use the measured pair for the remaining checks. If using newer packages,
record their revision and checksums alongside the results.

**VM baseline, 28 December 2026.** Both VMs tested the 0.13.4 packages
from [6053578](https://github.com/bugrakoc/SpoolCut/commit/6053578b8346f741d688b27468c052e2f93e88ad).
Accept Fedora 45 results within the extracted AppImage configuration.
Hold Windows 11 portable ZIP sign-off pending the VM retest below.

- [x] Both packaged entry points passed the tested media integrity,
  protocol rejection, cancellation, destination race and verification
  failure checks. Both VMs completed video copy with room for one output
  plus overhead but insufficient space for intermediate segments.
- [x] Linux passed mid-write disk exhaustion and cleanup. The full DJI MKV
  retained all 12,678 selected video and 23,771 selected AAC packets.
  Decoded audio matched the source interval byte for byte. Windows
  preserved all 10,500 video packets and timestamps in a 4.015 GB MP4
  with 5.674 GB free. These were different workloads.

#### W1 — Windows worker death during verification

Killing only the worker while a delayed FFprobe verified staged packet
hashes left both command entry points waiting about 48 seconds. Both
eventually rejected publication and cleaned up. The interactive editor
passed a separate write-phase crash test. Both 0.13.4 command entry
points also exceeded five seconds on the hosted runner. The supervisor
waited for pipe EOF before checking exit.
The original VM handle responsible remains unconfirmed.

- [x] Reproduce W1 and audit handle inheritance and Job Object lifetime in
  `src/export/worker.rs`. Detect worker exit independently of pipe closure,
  terminate surviving descendants on failure and drain buffered protocol
  messages on normal exit. Preserve completion and exit-status checks.
- [x] Add an automated blocked-probe regression for the CLI and desktop
  command mode. Kill only the worker during verification. Require failure
  within five seconds with no publication, staging residue or surviving
  descendant. Repeat in the interactive editor and confirm the project
  remains usable and a subsequent export succeeds.

The [Windows Server 2025 qualification run](https://github.com/bugrakoc/SpoolCut/actions/runs/52369101666)
reproduced the five-second timeout on 0.13.4. The corrected ZIP took
31 ms for the CLI, 94 ms for desktop command mode and 47 ms for
interactive cleanup. The same editor published the retry.

- [ ] Repeat W1 with the corrected ZIP on the original Windows 11 VM.
  Run `python tests/blocked_probe.py <portable-bin-directory>` for both
  command entry points. Repeat the worker-only kill during staged hash
  verification in the editor and confirm a successful retry. Record the
  timings and cleanup results before Windows 11 sign-off.

#### Corrected packages and comparison

- [x] Build a fresh 0.13.5 AppImage and portable ZIP from the same revision.
  Record revisions and checksums. Rerun worker lifecycle and affected
  export tests on both packages, including cancellation, parent death,
  malformed or trailing messages, verification failure and publication races.
- [x] Verify direct AppImage startup through FUSE. On a disposable Windows
  volume, consume remaining space after staging starts and confirm clean
  failure without publication or residue.
- [x] Compare corrected packages with 1.0.0-rc.4 and the export plan on
  identical inputs and cuts. Check ordered packet hashes, PTS/DTS, tail
  duration, decoded audio samples, sync, metadata and chapter rules.
  Record container rounding and investigate unexplained differences.
- [x] On the i7-2630QM laptop, run three exports per build for the
  72-cut multi-source timeline, irregular retimed HEVC, default 24-bit
  PCM and audio-only WAV. Record elapsed time, peak disk use, I/O and
  process-tree memory. Check audio scratch and confirm that audio-only
  exports create no video staging.
- [ ] Obtain the full DJI 4K source and matching projects from the
  maintainer. The laptop has only the 124-picture clip used for the
  preliminary measurements. Run the full video-only and copied-AAC
  projects three times each on 0.13.5 and the [rc.4 reference](https://github.com/bugrakoc/SpoolCut/actions/runs/52158549196).
  Use identical cuts and record the same measurements. Check the copied
  AAC MKV against the VM baseline of 12,678 video and 23,771 AAC packets,
  including ordered hashes, timing and decoded audio. Update the report
  before accepting 0.13.5.

### 0.13.6 — Exporter rollout

- [ ] Resolve remaining findings and establish parity across supported
  modes before retiring segmented video staging. Remove obsolete code
  and unused dependencies only after parity is established.
- [ ] Confirm video exports need no second video-sized working copy.
  Publish comparative measurements, remaining audio scratch requirements
  and updated documentation.
- [ ] Run final packaged regressions on both platforms before acceptance
  and integration into `dev/1.0` for 1.0.0-rc.5.

## 1.0 qualification

### 1.0.0-rc.5 — Resume release qualification

- [ ] After acceptance of 0.13.6, integrate the qualified series into
  `dev/1.0` and repeat full release qualification. Keep unrelated feature
  work deferred and retain all outstanding 1.0 release gates.

### Broader qualification

- [ ] Run the [maintainer checklist](docs/MAINTAINER_TESTING.md) on both
  platforms. Include Windows keyframe zoom transitions, native export
  responsiveness and audio timing across repeated joins. Record results
  and coverage limits in the [compatibility matrix](docs/COMPATIBILITY.md).
- [ ] Expand community hardware, graphics driver and real-footage coverage;
  test physical Windows 11 OpenGL, mixed-DPI displays, removable media
  and exFAT publication semantics where available.
- [ ] Expand accepted stream combinations only with representative
  positive and negative regression cases and proven lossless export.
- [ ] Keep filesystem, executable lookup, process cancellation, path
  handling and renderer boundaries portable for future macOS support.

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
  distribution format. Begin manifest/runtime feasibility work before 1.0.
- [ ] Select a supported runtime and build/bundle the Rust + egui application,
  its graphics/runtime dependencies, libmpv and codec-enabled
  FFmpeg/FFprobe as needed. Verify license compliance,
  corresponding sources, runtime updates and a reproducible manifest.
  Prefer Flathub submission where feasible. Do not imply acceptance.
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
  Allow selection and insertion of independently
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
