# SpoolCut 0.8.0 — Audio capabilities

Published on 2026-12-15 as [v0.8.0](https://github.com/bugrakoc/SpoolCut/releases/tag/v0.8.0).

## What's new

- Explicit audio encoding for speed changes, with optional pitch preservation.
  Video remains stream-copy-only. Audio encoding is never implicit.
- Video-only and audio-only export, and exact-length compatible 24-bit PCM
  audio replacement (including WAV).
- Timeline audio waveforms below thumbnails, adjustable timeline height,
  and source audio level meters before monitor gain.
- Stronger presentation-duration verification (L-02) and deterministic
  export preflight (L-03).
- One Import button, toolbar icons, speed-first clip labels, and File → Exit
  with unsaved-change protection.
- Media-bin and timeline context removal, focus-aware Delete, confirmation
  for referenced media removal, undo/redo and related-instance highlighting.
  These edit the project, never the original files on disk.

## Download and run

Use the Linux x86-64 AppImage or the Windows 11 x86-64 portable ZIP below.
Make the AppImage executable. Use `--appimage-extract-and-run` when FUSE
is unavailable. On Windows, extract the entire ZIP and launch
`SpoolCut/bin/SpoolCut.exe`. Both platforms include matching source archives
and SHA-256 checksum files.

## Qualification evidence

- [Stable hosted run 49374744565](https://github.com/bugrakoc/SpoolCut/actions/runs/49374744565)
  passed Linux and Windows builds, relocated package smoke checks and shared
  export regressions for `5ae14ec23a56c2eb39f5572759bca0562d139237`.
  All four release archives passed SHA-256 and embedded source revision checks.
- The maintainer explicitly deferred the independent source review and
  remaining native qualification for publication. The outstanding checks
  and failed automated HEVC assertion are recorded below.
- [rc.1 report](0.8.0-rc.1-QUALIFICATION.md) and
  [rc.2 report](0.8.0-rc.2-QUALIFICATION.md) record local fixture,
  audio, timeline, software-preview and regression checks.
- [Hosted run 49167638178](https://github.com/bugrakoc/SpoolCut/actions/runs/49167638178)
  passed Linux and Windows builds, package checks and shared regressions
  for the exact rc.2 revision; the separate Windows clipboard/Import/Delete
  probe also passed.
- The Windows 11 VM testing report for this revision recorded 17/17
  packaged CLI regression groups, six DJI exports, camera retiming, stereo
  PCM MOV export, and import/removal/undo/redo/save/reopen/relink checks
  passing. The automated HEVC endpoint image assertion failed repeatedly,
  despite captures/native playback showing the expected upright final
  frame.
- Native timeline-divider resizing, drag gestures, retiming/relink edge
  cases, physical audio audibility and synchronization, stereo isolation,
  broader physical GPU/mixed-DPI and native Linux coverage, and the
  independent source review remain outstanding.

## Known limitations and deferred findings

The maintainer explicitly classified four rc.2 UI findings as non-release-
blocking and scheduled them for 0.9.0: right-click related highlighting,
clearer source/instance visual linkage, symmetric clearing of primary
selection across editing surfaces, and a less distracting waveform color.
Visual and implementation choices are deferred.

Only supported source combinations, exact safe cuts and verified timing
are accepted. Audio encoding outputs mono/stereo 48 kHz 24-bit PCM in MKV
or MOV; replacement requires exactly matching duration. Long views may
exceed the bounded waveform cache. See the README for format details.
