# Changelog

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

## 0.12.0-rc.2 — Windows qualification fixes

- Sample the retained preview inside its actual bounds after restoring the window (#16).
- Handle Windows error 1005 on mapped export drives and recheck queued output directories (#17).
- Keep long marker labels clear of nearby labels and ruler times.

## 0.12.0-rc.1 — Export productivity

- Edit the destination directly and preflight format, path, size and staging space.
- Queue project snapshots or export individual clips and exact marker ranges.
- Write descriptive tags and optional Matroska chapters, verified before publication.
- Review and save verification reports for each batch.

## 0.11.0 — 2026-12-24

- New projects use `.spoolcut`. Existing `.spoolcut.json` files still open and save under their original names.
- Recover unsaved work from separate snapshots, including untitled projects.
- Reopen recent projects, locate moved files and navigate undo history.

See the [stable release notes](docs/RELEASE_NOTES_0.11.0.md).

## 0.10.0 — 2026-12-17

- Ordered multi-file and recursive folder import, cancellation and per-file diagnostics.
- Media Bin compatibility indicators and inspector, bulk relinking and bounded persistent inspection cache.
- Marker seek, aligned marker rows and pencil controls; timeline overview scrollbar with playhead indicator.
- About artwork and repository link, matching Save As icon, right-aligned Export.
- Retiming-aware export settings with explicit audio encoding and lossless video copy.

See the [stable release notes](docs/RELEASE_NOTES_0.10.0.md).

## 0.10.0-rc.2 — Testing candidate

- Marker names truncate within aligned rows. The pencil opens the name editor.
- About shows the app icon and repository link. Save As uses the Save icon.
- Retimed timelines default to video only. Audio encoding requires an explicit
  choice, and native-speed timelines retain the PCM replacement option.

## 0.10.0-rc.1 — Testing candidate

- Ordered multi-file and recursive folder import with per-file diagnostics.
- Timeline compatibility indicators, stream inspection and reviewed bulk relinking.
- Bounded local inspection cache, marker navigation, timeline overview,
  right-aligned Export and a versioned About dialog.

See the [candidate testing guide](docs/RELEASE_NOTES_0.10.0-rc.1.md).

## 0.9.0

- Group editing, timeline markers, join inspection and customizable shortcuts.
- Save As, Reveal file location and exact timeline rate presets through 240 fps.

See the [stable release notes](docs/RELEASE_NOTES_0.9.0.md).

## 0.9.0-rc.3 — Testing candidate

- Save As, custom shortcut migration and Reveal file location.
- Collapsible marker rows, stable filename wrapping and animated group moves.
- Versioned package guides and checks for both distribution formats.

See the [candidate testing guide](docs/RELEASE_NOTES_0.9.0-rc.3.md).

## 0.9.0-rc.2 — Testing candidate

- Frame-anchored markers during FPS changes and exact rate presets through 240 fps.
- Docked markers, waveform visibility, clearer keyframes, trim grips and drag previews.
- Grouped shortcut settings, separate keyframe and cut navigation, and fewer redundant reverse seeks.

See the [candidate testing guide](docs/RELEASE_NOTES_0.9.0-rc.2.md).

## 0.9.0-rc.1 — Testing candidate

- Ctrl/Shift group editing, shared bin and timeline highlights and quieter waveforms.
- Named, colored timeline markers with rational positions and project persistence.
- Static join inspection, JKL shuttle controls and customizable shortcuts.

See the [candidate testing guide](docs/RELEASE_NOTES_0.9.0-rc.1.md).

## 0.8.0 — 2026-12-15

- Explicit opt-in audio encoding for retiming, with optional pitch preservation;
  video remains stream-copy-only.
- Exact-length compatible PCM audio replacement, video-only and audio-only export.
- Timeline waveforms, resizable waveform area and playback audio level meters.
- Improved presentation-duration verification and deterministic export preflight.
- Single Import button, toolbar icons, speed-first timeline labels and File → Exit.
- Focus-aware Delete, context-menu removal, undoable removal of referenced media
  and related-instance highlighting; original files are never deleted.

Published as [v0.8.0](https://github.com/bugrakoc/SpoolCut/releases/tag/v0.8.0) from the maintainer-approved rc.2 implementation. See the [0.8.0 release notes](docs/RELEASE_NOTES_0.8.0.md).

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

Published as [v0.7.0](https://github.com/bugrakoc/SpoolCut/releases/tag/v0.7.0)
from the maintainer-approved rc.3; no functional changes from that candidate.
See the [0.7.0 release notes](docs/RELEASE_NOTES_0.7.0.md).
The candidate history below is retained for traceability.

## 0.7.0-rc.3

- Open source files without waiting for FIFO peers on POSIX. Thumbnail
  shutdown still cancels the active job and joins the worker.
- Validate the timeline after recovery deletions. If the remaining clips
  need repair, keep them editable and preserve undo and redo. A failed
  cut leaves the clipboard untouched.
- Check all timeline sources before starting or resuming playback. Save
  detected replacements with the project so reopening still requires
  explicit relinking, including for CLI export.

See the [rc.3 notes](docs/RELEASE_NOTES_0.7.0-rc.3.md) and
[qualification report](docs/0.7.0-rc.3-QUALIFICATION.md).

## 0.7.0-rc.2

- Sample timeline thumbnails at exact conformed timeline positions,
  including CFR sources with quantized presentation timestamps (M-01).
- Cancel pending thumbnail work and join its worker during normal exit;
  handle unexpected worker disconnection with bounded restart backoff
  (M-02, L-01).
- Reuse cached selected-interval validation across committed edit and
  project-resolution paths, including paste, rate changes and relink,
  while retaining unresolved-project repair and export-time checks (M-03).
- Detect same-path source replacements at operation boundaries and on
  periodic refresh; mark changed media unresolved, stop stale preview use
  and require explicit relinking (M-05).
- Add targeted timing, child-process, worker-recovery, edit-validation
  and source-replacement regressions.

The corrective implementation and version bump are complete, and Linux
and Windows CI passed. Local Linux qualification and maintainer-reported
Windows testing passed. The independent corrective audit completed:
M-01 and L-01 are resolved; M-02, M-03 and M-05 are partially resolved.
A focused rc.3 is planned; no formal rc.2 acceptance or publication is
implied. See the [rc.2 notes](docs/RELEASE_NOTES_0.7.0-rc.2.md) and
[independent audit](docs/0.7.0-rc.2-INDEPENDENT-AUDIT.md).

## 0.7.0-rc.1

- Added a magnetic timeline with live insertion, reordering, ripple trimming,
  edge autoscroll, snap feedback and cancellable gestures with single-step undo.
- Added asynchronous video thumbnails with bounded caches and worker concurrency,
  including visibility and decorative animation controls.
- Expanded verified video-only timing compatibility across CFR/VFR and
  supported containers, including recovery of missing ISO sample decode
  timestamps when independently validated.
- Added Export Settings before Save As, with a read-only output summary,
  compatible container selection and actionable disabled-format reasons.
- Kept video and audio stream-copy-only, exact source cuts and rational
  timeline rates, with independent staged-output verification.

This is a release candidate, not the stable 0.7.0 release. See the
[rc.1 notes](docs/RELEASE_NOTES_0.7.0-rc.1.md) for qualification evidence
and known limitations; follow-up hardening is scheduled for rc.2.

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

See the [0.6.1 release notes](docs/RELEASE_NOTES_0.6.1.md) and the
[compatibility matrix](docs/COMPATIBILITY.md) for validation and known limits.

## 0.6.0

- Added one automatic or manual frame rate per timeline and lossless video-only retiming at verified ratios from 0.4× to 2×.
- Added verified AVC and HEVC level promotion and HEVC tier promotion for eligible video-only timelines.
- Expanded MKV, MP4 and MOV compatibility, including eligible AVC and HEVC configurations, AAC-LC round trips, and 24-bit little-endian PCM in MKV and MOV.
- Fixed rejection of complete AAC frames when FFprobe omits sample durations in fragmented MP4 and MOV.
- Improved media-bin scrolling, fixed-scale trimming, status-message copying and AppImage Help links.
- Stabilized desktop tests for clipboard ownership and alternate FPS confirmation across X11 and Wayland.

See the [0.6.0 release notes](docs/RELEASE_NOTES_0.6.0.md) for compatibility, validation and known issues.

## Earlier releases

- [0.5.0-rc.1 release notes](docs/RELEASE_NOTES_0.5.0.md)
- [0.4.0 release notes](docs/RELEASE_NOTES_0.4.0.md)
