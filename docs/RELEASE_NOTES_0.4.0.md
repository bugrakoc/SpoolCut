# SpoolCut 0.4.0

SpoolCut 0.4.0 opens public testing on Linux and Windows.

- **Help → System Information** shows the active renderer, operating
  system, hardware where available and the versions of Qt, libmpv,
  FFmpeg and FFprobe. Its Markdown-compatible report can be copied
  manually. SpoolCut has no automatic telemetry.
- The Help menu links to documentation, bug reporting and compatibility
  reporting. The [testing guide](https://github.com/bugrakoc/SpoolCut/blob/v0.4.0/docs/TESTING.md)
  includes a five-minute test and a template for voluntary reports.
- Fixed a preview stall when a trim, split or rearrangement replaced a
  clip while libmpv was still opening the previous preview.

### Downloads

- **Linux x86-64 (AppImage tested on Fedora 44).** Make the AppImage executable and open it. Use
  `--appimage-extract-and-run` if FUSE is unavailable. Preview defaults
  to OpenGL with a software fallback. Other distributions are welcome to
  test the AppImage; the published filename includes `Fedora`.
- **Windows 11 x86-64.** Extract the portable ZIP and open
  `SpoolCut/bin/SpoolCut.exe`. Preview defaults to software, with
  OpenGL available as an opt-in.
- SHA-256 checksums and corresponding source archives are available
  for both packages.

### Supported footage

SpoolCut copies compatible compressed H.264 or HEVC and AAC-LC streams
from MP4 or MOV to Matroska. Cuts are aligned to safe keyframes. Import
requires AAC-LC audio. A MOV with 24-bit PCM audio is rejected even in an
empty project. Extra tracks are omitted, and other formats and mixed
recording modes may be rejected. Physical Windows OpenGL, mixed-DPI
displays and additional Linux distributions need more testing. See the
[compatibility matrix](https://github.com/bugrakoc/SpoolCut/blob/v0.4.0/docs/COMPATIBILITY.md).
