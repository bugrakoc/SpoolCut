# SpoolCut 0.6.0-rc.6

- Video-only retiming can use verified progressive codec headers when
  FFprobe omits the field order. Explicit field-coded declarations are
  still rejected.
- For MP4/MOV files with embedded cover art, an isolated FFmpeg cover-art
  timescale warning no longer blocks export when all real media tracks
  have explicit clocks. Export still copies and verifies the selected
  video and audio streams.

- AAC-LC exports with short audio gaps at safe video cuts can be re-imported.
  Fragmented MOV and MP4 export verifies the copied AAC timing and payloads.
- HEVC with 24-bit PCM can export when the muxer rewrites advisory HEVC
  configuration fields and the decoder parameters and packet bytes match.
- The media bin scrolls horizontally for long filenames and metadata.
  The populated timeline keeps its scale when clips are trimmed.
  Right-click the status bar to copy the current message.
- AppImage Help links use the host desktop browser. System Information
  recognizes more QEMU/KVM setups on Windows.

- Every populated timeline has one fixed nominal FPS. The toolbar supports
  automatic assignment or manual selection. Rate changes preview the
  impact on clip speeds and durations and support undo and redo.
- Compatible video-only footage can conform to the timeline at exact
  rational ratios from 0.4× to 2× using stream copy. This includes checked
  variable-rate sources and short boundary intervals. Retimed clips display
  their nominal rates and playback speed, with variable timing identified.
- Video-only timelines can automatically raise AVC or HEVC level and
  HEVC tier within the verified envelope. SpoolCut reads codec headers
  without decoding, checks the complete selected timeline, and applies
  the common level and tier to the staged decoder configuration. The
  original compressed picture packets remain byte-identical.
- Synthetic 4K Main 10 High Tier Level 5.0 footage at 25 fps is covered
  at 48 and 50 fps with a Level 5.1 declaration. The original camera
  recording still needs maintainer verification at those rates.
- The previous HEVC Main 10 camera regression conforms from 25 to 30 fps at 6/5×.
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
