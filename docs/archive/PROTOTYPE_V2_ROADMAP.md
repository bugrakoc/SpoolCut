# SpoolCut egui V2 roadmap

> **Historical record — superseded.** This document records the prototype
> experiment as it existed at the time. Its milestones, architecture
> recommendations and coding-agent rules are not active instructions.
> Follow the [current roadmap](../../ROADMAP.md) and [AGENTS.md](../../AGENTS.md).

Branch `prototype/rust-egui-v2` starts at the verified egui handoff
`dd4da7a699d4bdda157976b0c0c250701aef2ea7` and includes the original
distribution commit `131d21b93a1d9070afb73aceb2d5c572d3e9a0b5`.
The Qt and Slint workspaces served as read-only references.

| Milestone | Outcome |
| --- | --- |
| P0 Baseline | Verified the reference packages and fixture digests, and repeated the original software comparison before changing the application. [Baseline samples](../prototype-v2-evidence/p0-baseline-measurements.csv) |
| P1 Memory | Reused aligned video staging and native texture storage. Rust requested allocation bytes fell from 356 MB to 84 MB in the matched diagnostic. Final empty idle PSS fell by 14.3 MiB. Loaded and playback PSS gains were under 1%. [Allocator data](../prototype-v2-evidence/allocator-v2.txt), [final process profile](../prototype-v2-evidence/final-v2-profile.json) |
| P2 CPU | Removed the intermediate RGB copy and per-frame texture replacement. Scheduled repaint from libmpv events and sampled diagnostic properties during benchmarking. Final short playback CPU improved 2.8%. Ten-minute CPU was higher in a separate session. [Short comparison](../prototype-v2-evidence/final-v2-profile.json), [soak](../prototype-v2-evidence/final-soak-summary.json) |
| P3 Startup | Separated graphics, library, client/render and probe milestones. Rejected the concurrent loader and corrected delayed rendering during first media load. Exact-package repeat window and first-picture times are close to V1. [Priming trial](../prototype-v2-evidence/keyboard-priming-ab.txt), [final startup](../prototype-v2-evidence/final-v2-profile.json) |
| P4 Accelerated video | Repeated 1080p and 4K on Intel and Nouveau. Qt's style of libmpv profile cut V2 4K presentation drops to two on both GPUs. The full-quality defaults remain. Forced Debian llvmpipe GL video still fails. [Legacy GPU evidence](../prototype-v2-evidence/legacy-gpu-trials.txt), [Debian diagnostic](../prototype-v2-evidence/final-hosted-linux-forced-opengl.txt) |
| P5 Playback defects | Separated the clocks and preserved valid pictures after EOF. Final native tests covered AVC/AAC, HEVC/PCM, 4K source playback, pause, resize and three cold retimed VFR trials. [Native playback](../prototype-v2-evidence/final-linux-playback.txt), [keyboard samples](../prototype-v2-evidence/final-local-keyboard.jsonl) |
| P6 Graphics fallback | Hosted Win32 verified auto fallback, direct bundled Mesa startup, explicit software and an actionable unsupported-system-GL message. Fedora verified injected EGL failure recovery. The QXL VM and RTX workstation remain external. [Windows routes](../prototype-v2-evidence/final-hosted-windows-renderers.txt), [Linux routes](../prototype-v2-evidence/final-linux-native-renderers.txt) |
| P7 Windows footprint | Eliminated the duplicate Mesa import closure. The universal ZIP is 27.2% smaller and its extracted footprint is 30.8% smaller. Portable export passed with the bundled media tools. [ZIP inventory](../prototype-v2-evidence/final-windows-package.json), [export](../prototype-v2-evidence/final-windows-export.json) |
| P8 Rust and builds | Audited unchanged dependency features and measured the clean and incremental release builds. The 45-minute Fit/Restore exercise completed in a disposable snapshot and stayed out of the distribution. [Builds](../prototype-v2-evidence/build-comparison.json), [exercise](../prototype-v2-evidence/fit-restore-changes.json) |
| P9 Regressions | Passed formatting, strict lint and 16 Rust tests with both renderer feature sets. Passed 16 production Qt oracle tests and packaged lossless export on Linux and Windows. Verified native KDE dialogs, relinking and Dolphin drop. [Rust tests](../prototype-v2-evidence/primed-local-validation.txt), [Qt oracle](../prototype-v2-evidence/qt-oracle.txt), [exact Linux tests](../prototype-v2-evidence/final-package-validation.txt) |
| P10 Benchmark | Retained final-package startup, media timings, memory, native controls and the ten-minute soak. Included the verified local Slint V2 distribution and historical Qt and Slint V1 baselines. [Final comparison](../prototype-v2-evidence/final-paired-summary.json), [soak samples](../prototype-v2-evidence/final-soak.csv) |
| P11 Distribution | Final binary and corresponding source revision `30a533c117df8c79de4cc83aa05edf9514bda904` passed both hosted jobs. Downloaded and SHA-256 verified both packages and source archives. [Distribution workflow](https://github.com/bugrakoc/SpoolCut/actions/runs/47199069952), [Windows package export](https://github.com/bugrakoc/SpoolCut/actions/runs/47201096207) |

The host ran Fedora KDE 45, Mesa 26.2.8 and KWin 6.8.3, with an
Intel i7-2630QM, 7.6 GiB RAM, Intel HD 3000 and GT 540M. It used AC
power and SELinux enforcing. The software profiles ran on isolated
1280 × 800 Xvfb with two llvmpipe workers, CPU decoding and null audio.
The requested Windows comparison files were absent from the approved
workspaces. The maintainer's findings are the QXL reference.

The [final report](../PROTOTYPE_V2_REPORT.md) summarizes measured gains and
remaining limits. [Reproduction](../prototype-v2-evidence/README.md) covers
the tests, benchmarks and packages. Local working logs are under
`prototypes/egui/work/v2/`, and the tracked measurements live in
[V2 evidence](../prototype-v2-evidence/).
