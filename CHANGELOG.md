# Changelog

## 0.6.1 release candidate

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

See the [0.6.1 candidate notes](docs/RELEASE_NOTES_0.6.1.md) and the
[compatibility matrix](docs/COMPATIBILITY.md) for qualification status.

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
