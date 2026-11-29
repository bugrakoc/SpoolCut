# SpoolCut 0.6.0-rc.3

- Every populated timeline has one fixed nominal FPS. The toolbar supports
  automatic assignment or manual selection. Rate changes preview the
  impact on clip speeds and durations and support undo and redo.
- Compatible video-only footage can conform to the timeline at exact
  rational ratios from 0.5× to 2× using stream copy. This includes checked
  variable-rate sources and short boundary intervals. Retimed clips display
  their nominal rates and playback speed, with variable timing identified.
- The HEVC Main 10 camera regression conforms from 25 to 30 fps at 6/5×.
  The 35 ms interval and 30 ms tail scale proportionally. Eligible retimed
  clips can join compatible native-framerate clips without normalizing
  presentation intervals.
- Import compatible `hev1` HEVC and `avc3` AVC sources, including HEVC
  Main 10 with complete out-of-band decoder configuration. Sources
  carrying in-band parameter sets are rejected.
- Eligible earlier projects migrate when one fixed nominal rate can
  represent their existing playback. The conversion retains original
  cut boundaries and takes effect on disk only when explicitly saved.
- MKV, MP4 and MOV continue to use stream copy with staged output
  verification. Audio retains its original playback rate and PCM is
  available in MKV and MOV.

Audio playback speed changes are deferred. Variable-timing clips require
a verified nominal source rate and usable decode timestamps. Some
reordered Matroska sources need the original MP4 or MOV file. The editor
rejects unsupported codec timing and exports that exceed the container's
timestamp precision.

See the [timing and compatibility guide](LOSSLESS_SPEED.md) and the
[combined maintainer checklist](MAINTAINER_TESTING.md) for Fedora KDE
Wayland and Windows 11 validation.
