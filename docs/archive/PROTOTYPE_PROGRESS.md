# Prototype progress

> **Historical record — superseded.** This document records the prototype
> experiment as it existed at the time. Its milestones, architecture
> recommendations and coding-agent rules are not active instructions.
> Follow the [current roadmap](../../ROADMAP.md) and [AGENTS.md](../../AGENTS.md).

- Baseline and fixture provenance verified against Qt 0.6.0
  `2ac7a1f6f5ed00416d2cc334ffa0a5cf7ec6fbe6` and Slint distribution
  `757196c4f4fc5f36b8ac8af3cc886180dc25b220`. The egui repository is already a
  dedicated worktree. The preexisting untracked AGENTS.md remains local.
- The framework-independent media model entered this branch at `4770eaa`.
  `e587168` added the editor and branch-scoped CI. `2335cd4` fixed the Clippy
  errors found during the first hosted build and added the Qt libmpv
  counter comparison and the software startup retry.
- The renderer spike passed four native Fedora configurations with
  codec-enabled Debian libmpv API 2.5. An isolated KDE Wayland compositor
  exercised Intel HD 3000 with GPU and software video. An isolated Xvfb
  display exercised Mesa llvmpipe with both libmpv video modes. Every
  native run checked the composed AVC and HEVC images, AAC/PCM audio
  clocks, repeated-source trim, a clip join, and twelve seek/resize requests.
- The hosted trial at
  [46762167906](https://github.com/bugrakoc/SpoolCut/actions/runs/46762167906)
  caught API and lint errors. The corrected source is in
  [46762749801](https://github.com/bugrakoc/SpoolCut/actions/runs/46762749801).
  Packaged results and validation evidence are tracked in the final report.
