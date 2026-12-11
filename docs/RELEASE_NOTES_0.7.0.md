# SpoolCut 0.7.0 — Magnetic timeline

SpoolCut is a single-track, gapless, lossless editor for compatible video.
Version 0.7.0 brings direct-manipulation editing to the Rust + egui editor
while retaining libmpv, FFmpeg and FFprobe. Video and supported audio are
stream-copied, not re-encoded.

## Highlights

- Magnetic insertion, clip reordering and ripple trimming with live
  displacement, safe-cut snapping, edge autoscroll and Escape cancellation.
  Completed gestures are single undoable edits.
- Asynchronous timeline thumbnails with bounded caches and worker
  concurrency, exact source-time sampling, stale-result handling and
  optional thumbnail visibility and decorative animations.
- Broader verified native and retimed CFR/VFR timing, including eligible
  video-only clips and recoverable ISO sample decode clocks. Unsupported
  or unprovable timing remains rejected.
- Export Settings before Save As: actual resolution, timeline FPS,
  codecs and duration; compatible MKV, MP4 and MOV selection, with reasons
  for disabled formats.
- Corrective hardening for thumbnail shutdown, timeline validation and
  recovery, failed clipboard cuts and detected source replacements.
  A saved change marker requires explicit relinking after reopening,
  including in the CLI.

## Download and run

Use the [GitHub releases page](https://github.com/bugrakoc/SpoolCut/releases)
for the published Linux x86-64 AppImage and Windows 11 x86-64 portable ZIP.
Make the AppImage executable; use `--appimage-extract-and-run` when FUSE
is unavailable. On Windows extract the entire ZIP and launch
`SpoolCut/bin/SpoolCut.exe`. Corresponding source archives and SHA-256
checksums accompany the release packages. Use the AppImage with `--cli`
or `SpoolCut/bin/spoolcut-cli.exe` for CLI operation.

## Compatibility and limitations

- Compatible H.264/HEVC with AAC-LC or eligible 24-bit little-endian PCM;
  PCM export is supported in MKV/MOV, not MP4. Audio retiming is not
  supported. Eligible video-only retiming remains within 0.4×–2×.
- Media must pass validated safe-cut, codec, packet and timing checks.
  A rejected full insertable interval can contain a safe subinterval that
  the current insertion workflow cannot select; source In/Out selection
  remains deferred to 1.1.0.
- Confirmed source replacements are sticky and can be saved, but changes
  made across sessions without a saved marker are not fingerprinted.
  Earlier versions may reject projects containing the new recovery fields.
- Nonblocking POSIX identity opens avoid waiting for FIFO peers; arbitrary
  unresponsive filesystems can still stall I/O.
- Legacy GPU performance, physical Windows hardware, broad real-camera
  VFR and mixed-DPI coverage remain limited. See the
  [compatibility matrix](COMPATIBILITY.md).

## Qualification

The maintainer accepted the rc.3 Windows 11 VM and native Fedora RTX 4070 Ti
builds on 2026-12-11 (local date) and merged
[PR #12](https://github.com/bugrakoc/SpoolCut/pull/12). The
[rc.3 qualification report](0.7.0-rc.3-QUALIFICATION.md) documents the
targeted regressions, Linux and Windows package results and their limits.
The Windows VM HEVC endpoint smoke assertion also failed on the earlier
Windows build; both captured the same upright final frame at the correct
endpoint. The maintainer accepted Windows qualification; this is not
a claim that the assertion passed.

The merged revision `409500fbeaf205840c17c0178b9cadbb5bec32d3`
differs from qualified rc.3 only in documentation, and its
[Linux and Windows CI](https://github.com/bugrakoc/SpoolCut/actions/runs/48656891718)
passed. Stable preparation changed version metadata and documentation
only. The [stable hosted qualification](https://github.com/bugrakoc/SpoolCut/actions/runs/48660715479)
passed for Linux and Windows at `5691f94ecb5e5e238719ec4f9a131c215bcf3d17`.
The maintainer verified all four downloaded checksums and embedded source
revisions. Additional native stable-package smoke tests were not performed;
acceptance relied on rc.3 native approval and stable hosted checks.
The [immutable stable release](https://github.com/bugrakoc/SpoolCut/releases/tag/v0.7.0)
was published on 2026-12-11 with all eight expected assets.
Historical evidence:
[rc.1](RELEASE_NOTES_0.7.0-rc.1.md),
[rc.2](RELEASE_NOTES_0.7.0-rc.2.md),
[rc.3](RELEASE_NOTES_0.7.0-rc.3.md).
