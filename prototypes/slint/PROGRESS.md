# Development record

- Target worktree `/home/packy/Development/SpoolCut-Slint` was clean at roadmap
  commit `bfa0a2abe42d3df49a81b7872896489d78dbcda8`. Production baseline
  `2ac7a1f6f5ed00416d2cc334ffa0a5cf7ec6fbe6`. Only the Slint branch is in scope.
- P0. Reviewed production workflows, project parser, timeline and preview code
  and regression tests. Pinned Rust 1.100.1 and Slint 1.19.1. Local Fedora 45
  current system media tools lack x264/x265. Use the verified Debian FFmpeg
  from the 0.6.0 Linux release to generate codec fixtures.
- P1–P4. Rust editor and test hooks implemented. Unit and stream-copy tests
  passed. Native Wayland software GUI and software preview rendered both
  codecs and played across a repeated-instance join. Intel GL initialized
  and presented an initial frame. Native Wayland repeat-frame validation
  exposed missing compositor frame callbacks on the active VGA output;
  investigation and controlled reruns are in progress.
- P5. Branch workflow includes Linux and Windows builds, relocated native
  smoke, runtime dependencies and corresponding source. Hosted artifacts
  are pending. Benchmarks must run sequentially after local builds complete.
- Native Fedora system libmpv can show AVC through OpenH264 and lacks the
  HEVC decoder. Reused the released Debian 0.6.0 media stack without
  installing host packages. With that stack, native KDE Wayland software
  and the separate KWin virtual Wayland Intel OpenGL output passed both
  codec and 48 kHz audio-clock smoke checks. Physical VGA DPMS-off lacked
  GL frame callbacks. An intentional EGL initialization failure selected
  the software GUI automatically.
- The first hosted Linux run exposed audio-device assumptions. The
  strengthened smoke verifies that the HEVC/PCM fixture is active and
  uses libmpv's null device on systems without an audio endpoint.
- Visual comparison of captured GPU and CPU frames caught a vertically
  inverted borrowed texture. The candidate now uses the verified Slint
  texture origin. The smoke test checks the synthetic timestamp's
  orientation as well as frame color, geometry, audio clocks and joins.
- The first Windows build and Rust tests passed. ZIP assembly failed
  on pre-1980 timestamps in reproducible upstream notice files. The
  packaging recipe now clamps ZIP timestamps while preserving notice bytes.
- Raw benchmark data and the final handoff live under
  `docs/prototype-evidence/` and `docs/PROTOTYPE_REPORT.md`.
- Packaged Fedora X11 keyboard testing exposed a crash while entering Space.
  The backtrace identified a mixed keyboard stack. Winit loaded Fedora's
  libxkbcommon-x11 against the AppImage's Debian libxkbcommon core. Adding
  the matching Debian X11 and XCB keyboard libraries to the extracted
  AppDir fixed the crash. The relocated package workflow now sends a real
  X11 Space key and verifies ongoing playback through a retimed VFR join.
