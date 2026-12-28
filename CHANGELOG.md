# Changelog

## 0.13.5 (unreleased)

- Detect worker exit while a media tool still holds a pipe open. Stop
  remaining tools and drain buffered responses before deciding whether
  the verified output can be published.

## 0.13.4 (unreleased)

- Show estimated output and peak space per file. Streaming exports count
  video once. Space checks include concurrent audio scratch, muxing
  overhead and any required legacy segments.
- Check the queue in execution order on each destination filesystem,
  including immediate exports and edits to pending files. The worker
  rechecks space for desktop and CLI exports before writing media.

## 0.13.3 (unreleased)

- Stream fixed-rate and supported variable-rate edits directly into MP4,
  MOV and MKV. Use the planned rational timeline and shared decode lead
  across repeated sources and speed changes.
- Write verified AVC and HEVC declaration changes into the output header
  and preserve exact Matroska chapter times without video segments.
  Retain existing audio-only paths and compatibility checks.

## 0.13.2 (unreleased)

- Interleave copied AAC with native-speed CFR video in the isolated worker.
  Preserve complete frames and gaps without intermediate video segments.
- Feed verified PCM cuts, native AAC rendering, optional smoothing, explicit
  PCM encoding and replacement tracks into the same direct writer.
  Keep audio-only exports free of video staging.
- Include complete PCM packet extraction in temporary storage estimates.

## 0.13.1 (unreleased)

- Stream native-speed CFR video-only cuts directly from the original media
  to a single staged MP4, MOV or MKV using libavformat in the worker.
  Keep independent packet, timing and configuration checks before publication.
- Retain segmented export for audio, variable timing, speed changes, chapter
  embedding and codec declaration changes. Space checks remain conservative.

## 0.13.0 (unreleased)

- Run each desktop and CLI export in a bundled headless worker. The parent
  keeps the queue and publishes verified output only after a clean worker exit.
- Split the Rust workspace into core, desktop, CLI and worker crates. Build
  and distribute the worker with both applications.

## 1.0.0-rc.4

- Keep Export Settings interactive during background checks and show compatible containers immediately. Hide **Smooth audio cuts** outside native AAC-to-PCM rendering.
- Reuse file inspections and FFmpeg capability listings, validate text edits locally and ignore superseded checks.
- Handle FFmpeg 9.1 AAC tail padding during verified PCM rendering, including the two Windows test cases that failed in rc.3.

## 1.0.0-rc.3

- Default eligible native-speed AAC to sample-accurate 24-bit PCM in MKV. Choose MOV or audio-only WAV for the same renderer.
- Keep Original AAC available with `--copy` for video or `--audio-only` for audio. MP4 with AAC now requires explicit copy.
- Preserve verified AAC gaps as silence in PCM and offer optional 5 ms fades at discontinuous cuts.
- Stage audio-only jobs without video files and check scratch space against the selected audio workflow.

## 1.0.0-rc.2

- Add an explicit audio-only conversion from native-speed AAC-LC to 24-bit PCM WAV at the original sample rate and channel count.
- Bundle the AppImage runtime license from the pinned source archive and retry transient runtime download failures.
- Show M4A for AAC-LC and WAV for 24-bit PCM in Audio only. Both codecs also support Matroska Audio (MKA) with optional chapters.
- Update the output extension when switching between audio and video exports.

## 1.0.0-rc.1 — Before 1.0 review

- Restore the saved timeline playhead. Show elapsed time with hundredths on the ruler and in Export Settings.
- Hide dense keyframe lines together while retaining all navigation and cut points.
- Check exports automatically and enable chapter embedding only for MKV.
- Open the queue from the toolbar, edit pending files in place and track processed and published files separately.
- Preserve the last full AAC packet in MP4 and MOV when staged media reports no packet duration.

## 0.12.0 — 2026-12-26

- Check output paths, cuts and disk space before export. Queue jobs across projects and save verification reports.
- Export individual clips or exact chapter ranges. Add descriptive tags and embed markers as Matroska chapters.
- Support mapped Windows output drives that return error 1005. Keep marker labels clear of the time scale and neighboring markers.

See the [stable release notes](docs/RELEASE_NOTES_0.12.0.md).

## 0.11.0 — 2026-12-24

- New projects use `.spoolcut`. Existing `.spoolcut.json` files still open and save under their original names.
- Recover unsaved work from separate snapshots, including untitled projects.
- Reopen recent projects, locate moved files and navigate undo history.

## 0.10.0 — 2026-12-17

- Ordered multi-file and recursive folder import, cancellation and per-file diagnostics.
- Media Bin compatibility indicators and inspector, bulk relinking and bounded persistent inspection cache.
- Marker seek, aligned marker rows and pencil controls; timeline overview scrollbar with playhead indicator.
- About artwork and repository link, matching Save As icon, right-aligned Export.
- Retiming-aware export settings with explicit audio encoding and lossless video copy.

## 0.9.0

- Group editing, timeline markers, join inspection and customizable shortcuts.
- Save As, Reveal file location and exact timeline rate presets through 240 fps.

## 0.8.0 — 2026-12-15

- Explicit opt-in audio encoding for retiming, with optional pitch preservation;
  video remains stream-copy-only.
- Exact-length compatible PCM audio replacement, video-only and audio-only export.
- Timeline waveforms, resizable waveform area and playback audio level meters.
- Improved presentation-duration verification and deterministic export preflight.
- Single Import button, toolbar icons, speed-first timeline labels and File → Exit.
- Focus-aware Delete, context-menu removal, undoable removal of referenced media
  and related-instance highlighting; original files are never deleted.

## 0.7.0 — 2026-12-11

- Magnetic timeline with live insertion, reorder, ripple trimming, safe-cut
  snapping, edge autoscroll, cancellable gestures and single-step undo.
- Asynchronous timeline video thumbnails with bounded resources and display
  controls; exact sampling for native and retimed clips.
- Broader verified video-only CFR/VFR timing compatibility and recovery of
  missing ISO decode timestamps where the sample clock proves them safe.
- Export Settings with compatible MKV/MP4/MOV selection, output summary and
  actionable disabled-format reasons before Save As.
- Hardened thumbnail shutdown, edit validation, recovery and clipboard
  behavior; detected source replacements remain unresolved until relink,
  including after saving and reopening a project with a change marker.
- Preserve lossless stream copy, exact cuts and independent export verification.

## 0.6.1

- Migrated the desktop editor and CLI to Rust and egui while keeping libmpv,
  FFmpeg and FFprobe and the 0.6.0 project format.
- Restored external file drops on Wayland, timeline playhead following,
  selected-clip source cut markers and timeline FPS change confirmation.
- Restored missing-media indicators, guarded playback and export, and fit
  the timeline when relinking restores its timing.
- Restored native timeline clipboard shortcuts. System Information reports
  detected QEMU/KVM and the processors available to SpoolCut.
- Used the libmpv software video renderer on Mesa software OpenGL drivers
  to avoid corrupt previews. The Windows ZIP retains the bundled Mesa
  fallback for systems without a suitable OpenGL driver.

## 0.6.0

- Added one automatic or manual frame rate per timeline and lossless video-only retiming at verified ratios from 0.4× to 2×.
- Added verified AVC and HEVC level promotion and HEVC tier promotion for eligible video-only timelines.
- Expanded MKV, MP4 and MOV compatibility, including eligible AVC and HEVC configurations, AAC-LC round trips, and 24-bit little-endian PCM in MKV and MOV.
- Fixed rejection of complete AAC frames when FFprobe omits sample durations in fragmented MP4 and MOV.
- Improved media-bin scrolling, fixed-scale trimming, status-message copying and AppImage Help links.
- Stabilized desktop tests for clipboard ownership and alternate FPS confirmation across X11 and Wayland.

## Earlier releases

See [GitHub Releases](https://github.com/bugrakoc/SpoolCut/releases)
and the [historical release notes and test reports](https://github.com/bugrakoc/SpoolCut/tree/030c0c7564ccd5cb7c22145d26c20f2d5f2527f5/docs).
