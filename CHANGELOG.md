# Changelog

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
