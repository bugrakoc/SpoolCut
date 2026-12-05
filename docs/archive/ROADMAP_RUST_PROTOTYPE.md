# SpoolCut — egui + glow prototype roadmap

> **Historical record — superseded.** This document records the prototype
> experiment as it existed at the time. Its milestones, architecture
> recommendations and coding-agent rules are not active instructions.
> Follow the [current roadmap](../../ROADMAP.md) and [AGENTS.md](../../AGENTS.md).

Status: editor implemented, hosted packages built and platform limitations recorded. See the milestone evidence and feasibility report.
Branch: `prototype/rust-egui`  
Sibling: `prototype/rust-slint`


## Milestone evidence

| Milestone | Outcome | Verification |
| --- | --- | --- |
| P0 | Baseline and reproducible workspace established. Rust 1.100.1, eframe 0.38.0 and Cargo.lock pinned. | Exact Qt and Slint source revisions, fixture hashes and independent worktree. Formatting, lint and 14 tests passed for both renderer feature configurations. |
| P1 | Integrated OpenGL and independent software video work. Linux and hosted Windows have an independent CPU-rasterized Mesa GUI. | Intel HD 3000 KWin Wayland and Fedora llvmpipe X11 passed the renderer smoke. Injected Linux EGL startup failure recovered to software. Forced OpenGL video on Debian Mesa 25.0.7 has intermittent failures. |
| P2 | Desktop shell and core native workflows implemented. | The exact AppImage passed X11 KDE file chooser, Dolphin external drop, internal drag-and-drop, project save copies and relinking. Native Wayland portal, physical Windows desktop and accessibility checks remain open. |
| P3 | Exact editing and timeline prototype implemented. | Rust tests and Qt differential passed. Native input trimmed the first repeated clip without changing the second, and played across a retimed VFR join. |
| P4 | Limited verified stream-copy demonstrated. | The allowlisted AVC join verified 96 packets and decoded frames, exact timing, cancellation handling and destination preservation. |
| P5 | Verified Linux and Windows artifacts. Measured startup, playback, seek, HEVC counters, the shared soak and clean and incremental builds. | Both hosted jobs passed at `131d21b`. The report links the raw figures and records the independent failed forced-OpenGL diagnostic on Debian. |
| P6 | Feasibility handoff prepared. Recommendation is to retain Qt. | The report tracks incomplete platform gates, licensing, migration scope and manual checks. |

- [Feasibility report](../PROTOTYPE_REPORT.md)
- [Reproduction guide](../prototype-evidence/REPRODUCE.md)
- [Native timeline and project checks](../prototype-evidence/kde-portal.jsonl)
- [1080p three-way results](../prototype-evidence/paired-1080p-summary.json)

## Purpose and boundaries

This is a disposable feasibility experiment, not a migration decision or a release.
Compare developer experience and GUI/media integration against the released
C++20/Qt Widgets SpoolCut 0.6.0. The other Rust prototype must use the same
functional scope, fixtures, measurements and gates. Preserve production behavior
and keep main, tags, release workflows and public packages untouched.

- Start from the shared baseline commit 2ac7a1f6f5ed00416d2cc334ffa0a5cf7ec6fbe6; also record the exact
  released 0.6.0 binaries, their SHA-256 and tool versions for benchmarking.
- Keep existing C++ sources, tests, assets and documentation intact as a reference.
  Place experimental Cargo workspace under prototypes/egui/ with separate
  target directory, package name, app ID, config and temporary project directory.
  No Qt, C++ application code, webview or production C++ CLI dependency in
  the prototype runtime. Existing CLI is an external test oracle only.
- GPLv3 project; review dependency licenses, feature flags and bundled native
  dependencies before distribution. No paid/proprietary-only dependency,
  automatic telemetry, network access, automatic package installation or silent
  updates. Obtain explicit approval for installing host dependencies.
- Native Linux x86-64 (KDE Wayland) and Windows 11 x86-64 are mandatory.
  macOS is future work, not a gate. No release, PR to main, merge or broad
  media-engine rewrite without maintainer approval.
- Stable Rust (2024 edition), pinned toolchain after compatibility checks,
  Cargo.lock checked in, minimal dependencies. Prefer safe Rust; isolate and
  document unsafe FFI, thread affinity, lifetimes and shutdown invariants.
  No fabricated test results. Record unsupported items explicitly.


## Framework-specific architecture and risk spikes

- Use egui with eframe/winit/glow (OpenGL renderer, no wgpu requirement
  for the main experiment). Keep typed Rust editor state separate from
  immediate-mode UI, with commands/transactions and worker result messages.
  Build custom timeline via painter, clipped geometry, explicit hit testing
  and pointer interactions; virtualize to visible range.
- Confirm pinned eframe/egui_glow APIs, OpenGL context ownership, native
  texture registration or paint callbacks, FBO sizing, GL state restoration,
  orientation and lifetime. Integrate libmpv render callbacks through
  repaint requests/event wakeups; avoid continuous idle repainting.
- CPU video path: libmpv software-rendered frames uploaded via egui
  texture updates when GL is available. This is NOT a CPU-only GUI path.
  Separately spike Mesa llvmpipe/other supported software OpenGL on Linux
  and a distributable software GL implementation or appropriate CPU painter
  on Windows (verify context creation and license). Test without usable GPU
  acceleration; do not require a new graphics API or driver as an implicit
  minimum. If no viable independent fallback, mark a hard blocker, not
  a silent switch to wgpu/Tauri. An alternative renderer needs explicit review.
- Make standard-looking desktop UI with conventional menu/toolbar,
  split panels, native dialogs and OS titlebar. Assess keyboard navigation,
  accessibility support, text rendering, DPI and themes on both systems.
  Document styling/desktop glue that Slint or Qt provides by default.
- Verify dependency features for Wayland, X11 fallback, Windows and
  accessibility where available. Test Dolphin/Explorer external drops
  with actual winit/eframe event support, not only simulated internal drag.
- Primary decision risk: can a Rust-only immediate-mode UI retain
  conventional desktop usability and a reliable CPU-only GUI fallback,
  while integrated OpenGL rendering works on Intel HD 3000 and Windows VM?
- References to verify during P0: https://github.com/emilk/egui,
  https://docs.rs/eframe/ and https://docs.rs/egui_glow/; document pinned
  API versions and the software GUI renderer's actual licensing/support.

## P0 — Baseline and reproducible environment

- [x] Inventory exact baseline Qt features, existing tests and project schema:
  README.md, ROADMAP.md, docs/LOSSLESS_SPEED.md, docs/TESTING.md,
  docs/MAINTAINER_TESTING.md, docs/COMPATIBILITY.md, docs/PACKAGING.md.
- [ ] Inventory installed Rust/Cargo, FFmpeg/FFprobe and libmpv (API >= 2.3
  where available; match baseline package versions for measurements).
  Record OS, driver, display protocol, graphics capabilities, CPU, RAM,
  monitor resolution/scaling, VM settings and available dependencies.
- [x] Check upstream documentation, crate maintenance, Windows linking,
  licenses and transitive dependencies. Pin exact crate versions and
  document chosen and rejected alternatives; do not silently downgrade
  support or require newer hardware.
- [x] Make a minimal Cargo workspace with GUI binary, pure Rust model library,
  libmpv adapter and tests (modules instead of crates where simpler).
  cargo fmt --all --check, cargo clippy --all-targets --locked -- -D warnings,
  cargo test --locked and cargo build --release --locked.
- [x] Record a shared fixture manifest: generated assets, generator commands
  and checksums; use existing regression fixtures where possible. Test real
  Sony/DJI footage locally only with permission, never commit private footage.
  Document benchmark commands and baseline release hashes. Use independent
  worktrees and avoid parallel builds/benchmarks on the 8 GB laptop.
- [x] Add branch-scoped CI/smoke checks if useful; do not change production
  workflows, publish artifacts as official releases or create tags.
  Report whether hosted CI can exercise GUI/rendering vs build only.

Gate: reproducible builds on both platforms, initial dependency and license
assessment, baseline measurement protocol agreed; stop if a hard blocker
cannot be resolved without significant compromise.

## P1 — Media preview (highest risk)

- [ ] Implement libmpv client/render API adapter, use bundled or explicitly
  configured libmpv, FFmpeg and FFprobe; log versions. Use an integrated
  preview surface rather than a child video window.
- [x] Play/pause, seek and scrub, resize with correct aspect ratio, letterbox,
  audio output and playback across two timeline instances. Handle EOF,
  rapid seeks, source changes, missing files and closing while playing.
- [x] GPU path: libmpv OpenGL render context where compatible, with context
  current on the correct thread, correctly sized FBO, DPI handling, texture
  orientation/color, synchronization and repaint scheduling. Callbacks
  notify the UI rather than block or invoke GUI operations from worker threads.
- [x] Independent CPU video path: libmpv software render API into owned,
  bounded pixel buffers, display those frames using chosen GUI backend.
  Report CPU decode vs hardware decode separately; baseline Qt uses CPU
  decoding even with GPU presentation. Start CPU decode for fair comparison.
- [x] Force GPU/CPU preview explicitly; automatic fallback with meaningful
  diagnostics on render-init failure. Test GUI rendering with no usable
  hardware GPU independently of libmpv software video. Do not label software
  video on a GPU-only UI a complete software fallback.
- [ ] Diagnose backend, renderer, driver, decode mode and fallback reason
  in an accessible/copyable System Information panel; no telemetry.
  Clean shutdown, callback lifetime, no leaked render context or busy loop.

Gate: real H.264 and HEVC playback and keyframe seeking on modern Fedora,
legacy Fedora and Windows VM; GPU preview on supported hardware; software
preview and usable GUI on all three. Report unavailable modes honestly.

## P2 — Native desktop shell

- [x] Media bin, preview, toolbar, status area and gapless single timeline;
  resizable panels, scrollbars, sensible initial window geometry, DPI scaling,
  keyboard focus, native title bar/window controls and responsive resize.
- [ ] Native file open/save dialogs (evaluate rfd with Linux XDG portal and
  native Windows backend); external file drag/drop from Dolphin and Explorer
  and internal bin-to-timeline drag/drop. Test Unicode/space paths and
  multiple-file import, clipboard and shortcuts.
- [x] Media metadata: resolution, video/audio codecs, source nominal rate,
  duration; visually distinct missing sources, actionable errors and relink
  or remove; no modal freeze during probe. Accessibility: keyboard
  traversal, readable labels, contrast, high DPI; note any regression.
- [x] GUI remains usable while background probe/export test tasks run;
  cancellation, errors and shutdown cannot deadlock.

Gate: same desktop workflow on both platforms, including native Wayland
(not merely XWayland); document actual dialog integration and accessibility.

## P3 — Editing/timeline feasibility

- [x] Pure Rust model with stable source and clip-instance IDs, integer source
  PTS, rational time bases/rates, exclusive out points and checked arithmetic.
  No float as authoritative timestamp; pixel coordinates are presentation.
  Keep source cuts independent of clip instances and derived timeline offsets.
- [x] Use ffprobe and validated test fixture boundary data. Keyframe flags
  alone are not proof of safe closed IDRs. For unsupported or unverified
  inputs allow preview only or refuse edits; no claims of lossless export.
- [x] Proportional durations, time ruler and keyframe marks, playhead, scroll,
  Ctrl+wheel zoom about pointer, Fit, selection, reorder, trim both edges
  at safe boundaries, split, cut/copy/paste, undo/redo, Space and arrow keys.
  Drag-to-scrub by frame vs click-to-nearest safe keyframe; keep gapless.
- [x] Two instances of same source; trim first without altering second's
  source In/Out; preserve timeline offsets and selection, prevent off-by-one
  errors under zoom/DPI. Clamp out-of-range input, handle missing clips,
  cancel drag/undo transaction without partial changes.
- [x] Fixed nominal timeline FPS auto/manual and exact 0.4x–2x video-only
  ratio for representative verified CFR/VFR fixtures; audio-backed at
  native speed only. Preserve original cuts, scale timing by rational
  arithmetic, show speed and native rate; refuse unsupported timing.
  This tests GUI/model interaction, not full retiming compliance.
- [x] Read/write a supported subset of existing project JSON to separate
  test copies, preserve relative paths and exact source PTS. Unknown or
  unsupported projects must fail safely; never overwrite original projects.
- [x] Unit/property tests for rational conversions, boundary mapping,
  selection/reorder/trim, undo/redo, repeated instances, empty timelines,
  VFR intervals and rejected inputs. Differential checks against baseline
  CLI inspect/plan for shared fixtures; document mismatches.

Gate: comparable editing behavior for the defined subset, no incorrect
source cut points or known silent timing errors.

## P4 — Limited lossless integration demonstration

- [x] Timebox this step: use the same small allowlisted fixture set for
  both prototypes. Implement minimal Rust process orchestration for FFmpeg/
  FFprobe; demonstrate inspect, a safe native-speed H.264 video-only trim
  and two-clip join in a compatible container with explicit stream copy.
  The Qt CLI may generate expected results, never execute prototype exports.
- [x] Verify selected packet order, hashes, frame counts, decoded frames,
  timing/duration, no encoders or filters that change media. Stage output,
  preserve existing destinations, handle cancellation and clean up on error.
  Refuse any case not proven safe. Keep exports disabled for unverified
  source/codec/audio/retiming combinations. Label test UI experimental.
- [x] Do not port full AVC/HEVC level/tier promotion, AAC/PCM sample
  handling, muxing, compatibility checker or advanced VFR compliance now.
  These remain mandatory production parity gates *if* migration is approved.
  Record estimated port size, risk and tests needed per module.

Gate: demonstrably lossless limited export or report blocker; a successful
demo is not evidence of complete 0.6.0 compatibility.

## P5 — Packaging and comparable benchmarks

- [x] Make private test Linux AppImage (baseline distro/toolchain where
  practical) and Windows portable ZIP, with bundled media libraries/tools
  and separate prototype identifiers. No changes to production artifacts,
  installers, launcher registration or default app associations.
- [ ] Check clean machine launch without dev tools, relocation, dependency
  discovery, XDG portal, DPI, renderer fallback, notices, source inventory
  and GPLv3-compatible corresponding source/build recipes. Track package size
  and native dependencies; no public release.
- [ ] Run all three candidates on the same three systems, one at a time:
  modern Fedora KDE Wayland / RTX 4070 Ti; legacy Fedora KDE 45 Wayland /
  Intel HD 3000 OpenGL 3.3, i7-2630QM, 8 GB RAM (record actual GPU;
  GT 540M/Nouveau optional); Windows 11 VM (record graphics configuration).
  Use the same exact fixture files, viewport size, DPI, decode mode, audio
  settings, power conditions and media tool versions where possible.
- [x] Fixtures: 1080p H.264/AAC; 4K HEVC Main/Main10 when supported;
  video-only CFR and VFR/short-tail with two clips, repeated instances,
  mixed MP4/MOV/MKV only where valid; missing/unsupported input.
  Separate preview capability from supported edit/export cases.
  Run common native-speed workflow, then retimed preview fixture.
- [ ] Measure cold and warm startup to interactive window; idle and active
  CPU (whole process tree, define % relative to one logical core), peak and
  steady process-tree RAM (Linux RSS/PSS if available; Windows working
  set/private bytes with explicit definitions), GPU utilization where
  observable, playback dropped frames and A/V sync, seek latency from
  command to displayed target frame, trim/zoom responsiveness, 60-second
  playback and a 10-minute soak, clean/incremental build times, disk/package
  size. Include FFmpeg children where relevant; avoid double-counting shared
  memory and comparing platform-specific memory measures across OSes.
- [x] Use >=5 runs for startup/seek/build where practical, identical warm-up
  and workloads, report median and range, p95 only with enough samples.
  Save raw CSV/JSON, commands, logs, exact commits, versions and screenshots
  where useful; record not-run/unsupported distinctly from failure.
  CPU decode matching baseline mandatory; optional hardware decode separately.
- [x] Assess maintainability with app-owned LOC (separate Rust/UI/FFI/test
  code), dependency count, unsafe blocks and review, code complexity,
  build/setup steps, test coverage of core invariants, compiler errors
  and ease of implementing one identical change (e.g. zoom anchoring fix).
  Timebox tasks equally; record agent/toolchain versions and intervention
  count; LOC and agent timings alone are not quality measures.

## P6 — Decision and handoff

- [x] Produce docs/PROTOTYPE_REPORT.md on this branch with pass/fail matrix,
  raw measurement paths, risks, known deviations, maintenance comparison,
  production parity migration estimate, dependency/licensing findings and
  recommendation. Compare against baseline and sibling using the same
  functional scope. No invented scores for untested capabilities.
- [ ] Hard gates: integrated preview, verified GPU path on supported hardware,
  independent software video and usable software GUI, native desktop
  workflows, correct editing semantics, no silent re-encoding, Linux and
  Windows test packages, license feasibility. A platform-specific failure
  or unsupported mode is a blocker pending maintainer review.
- [x] Proposed performance review triggers, not automatic pass/fail:
  >20% slower median startup/seek, >25% higher steady CPU/RAM, repeatable
  dropped frames or worse legacy/VM responsiveness than Qt. Treat noise,
  unequal feature scope and measurement limitations explicitly. Any threshold
  relaxation must be recorded and approved; no winner based solely on speed.
- [ ] Maintainer chooses keep Qt, pursue one Rust candidate, or refine
  prototypes. Do not merge either experimental branch automatically.
  If approved, prepare a separate migration roadmap covering full media
  parity, project compatibility, CI, packaging, regression tests and
  cross-platform release validation. Until then production development continues.

## Execution rules for coding agents

Work milestone by milestone. Start with P0; prioritize P1 before polishing UI.
Use a dedicated git worktree, verify branch and clean state before edits, and
commit logical steps only to this branch. Update checkboxes with evidence
(commit, test command, result, artifact path) rather than marking untested
requirements done. Record blockers, decisions and deviations in the report.
Do not install tools, change machine configuration, publish releases, merge,
or alter production code without permission. Report results and seek a
maintainer decision at the end of each gate; do not claim GUI/physical-machine
tests from a headless environment.
