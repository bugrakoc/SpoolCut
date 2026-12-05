# SpoolCut 0.6.1

This release migrates the editor and CLI to Rust and egui. It retains
libmpv for preview and FFmpeg and FFprobe for lossless export. Existing
SpoolCut projects retain their source cuts and rational timeline rates.

On Linux x86-64, make the AppImage executable and run it directly. On hosts
without FUSE, use `--appimage-extract-and-run`. On Windows x86-64, extract
the entire portable ZIP and launch `SpoolCut/bin/SpoolCut.exe`. Run the
AppImage with `--cli` or use `SpoolCut/bin/spoolcut-cli.exe` on Windows for
CLI commands. Checksums and corresponding source archives accompany both
packages on the [GitHub release](https://github.com/bugrakoc/SpoolCut/releases/tag/v0.6.1).

- Drop local media into the editor to import it. Use the timeline toolbar
  to split at a safe boundary. The timeline follows the playhead during
  playback, and the selected clip shows its original In and Out.
- When referenced media is missing, playback and export are disabled.
  Relink the source from the media bin or remove its timeline clips.
  Changing the effective timeline FPS shows the total and per-clip
  impact before applying the edit.
- The application keeps the existing lossless export limits for H.264,
  HEVC, AAC-LC and compatible 24-bit PCM. Supported exports preserve
  selected encoded pictures and audio, including exact PCM samples.
  Compatible video-only footage can conform to the timeline rate within
  the verified 0.4×–2× range.
- Mesa llvmpipe and softpipe use libmpv software video to avoid corruption.
  Windows automatically uses bundled Mesa when system OpenGL cannot start.
  System Information shows the active renderer, detected virtualization
  and the logical processors available to SpoolCut.

See [the validation record](COMPATIBILITY.md#061-release-candidate) and
[the 0.6.1 roadmap](../ROADMAP.md#061--rust-migration-desktop-parity-and-stabilization)
for the tested environments and remaining maintainer checks.
