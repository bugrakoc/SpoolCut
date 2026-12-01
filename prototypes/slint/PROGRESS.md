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
