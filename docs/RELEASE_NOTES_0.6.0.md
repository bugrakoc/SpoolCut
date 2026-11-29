# SpoolCut 0.6.0-rc.2

- Every populated timeline has one fixed nominal FPS. The toolbar supports
  automatic assignment or manual selection. Rate changes preview the
  impact on clip speeds and durations and support undo and redo.
- Compatible silent CFR footage can conform to the timeline at exact
  rational ratios from 0.5× to 2× using stream copy. Retimed clips display
  the source and timeline rates and playback speed.
- Matching native-speed VFR, including compatible video-only footage, can
  share a timeline with CFR. SpoolCut preserves variable presentation
  timing, including supported short final frames.
- Import compatible `hev1` HEVC and `avc3` AVC sources, including HEVC
  Main 10 with complete out-of-band decoder configuration. Sources
  carrying in-band parameter sets are rejected.
- Eligible earlier projects migrate when one fixed nominal rate can
  represent their existing playback. The conversion retains original
  cut boundaries and takes effect on disk only when explicitly saved.
- MKV, MP4 and MOV continue to use stream copy with staged output
  verification. Audio retains its original playback rate and PCM is
  available in MKV and MOV.

Genuine VFR and audio playback speed changes are deferred. Some reordered
video-only sources lack a usable decode timestamp at a variable-timing
cut and need the original MP4 or MOV file.

See the [timing and compatibility guide](LOSSLESS_SPEED.md) and the
[combined maintainer checklist](MAINTAINER_TESTING.md) for Fedora KDE
Wayland and Windows 11 validation.
