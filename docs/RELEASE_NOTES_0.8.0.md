# SpoolCut 0.8.0 — release preparation

Publication is pending. The maintainer authorized release on 2026-12-14
after testing rc.2. The application implementation is unchanged from
`948e7a9aef4e0c59092c0837c50c4f5f432909f4`; stable preparation changes
version metadata and documentation only.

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

## Qualification evidence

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
  frame. Do not report that assertion as passed.
- Native timeline-divider resizing, drag gestures, retiming/relink edge
  cases, physical audio audibility and synchronization, stereo isolation,
  broader physical GPU/mixed-DPI and native Linux coverage, and the
  independent source review remain outstanding. No new stable-package
  qualification is implied.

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

## Stable publication gates

Complete independent review and disposition of outstanding qualification
limits. Build and qualify both stable packages at the integrated revision,
verify the four binary/source SHA-256 checksums and embedded revisions,
and perform applicable stable-package smoke checks before publishing.
Record actual results and publication separately. Do not mark untested
checks as passed.
