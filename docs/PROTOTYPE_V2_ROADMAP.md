# SpoolCut Rust + Slint prototype V2 roadmap

The V2 branch, `prototype/rust-slint-v2`, starts at the verified V1 handoff
`1c2760db5d2c1603ba081c551dedf142f320951c`. Its application and workflow
sources match the V1 distribution revision `757196c4f4fc5f36b8ac8af3cc886180dc25b220`.
The read-only references are Qt `2ac7a1f6f5ed00416d2cc334ffa0a5cf7ec6fbe6`
and egui V1 `131d21b93a1d9070afb73aceb2d5c572d3e9a0b5`.

| Milestone | Evidence and status |
| --- | --- |
| P0 Baseline | Package identities and fixture hashes verified. Retained three trials per local renderer/fixture and split diagnostic and final builds. |
| P1 Frozen video | Traced a missing notifier interval on physical Wayland and reproduced stale X11 pixels on llvmpipe. Bounded retry and automatic llvmpipe software selection implemented. RTX 4070 Ti requires external verification. |
| P2 Accelerated playback | Matched the libmpv `fast` profile independently on Intel and Nouveau. Playback expanded from roughly half-rate submissions to near source rate in that experiment, with a quality trade-off. Default V2 retains its scaling settings and reports decoder and presentation counters separately. |
| P3 Functional fixes | Both EOF codecs and the dialog Close control passed software, high-DPI Linux and hosted Windows smoke. Native X11 focus, copy, Return and Escape passed. |
| P4 Slint performance | Measured the elimination of steady software image allocations in the profiled 4K workload and reduced UI metadata churn. |
| P5 Startup and build | Recorded startup phases, a 596.36-second clean build, unchanged and incremental builds, and application-only profile and symbol experiments. Retained the V2 release profile. |
| P6 Packaging | Linux and Windows binary and corresponding-source archives downloaded and checksum verified at `f4e1a34`. Both source archives identify the final revision. The previous verified packages are kept separately. |
| P7 Regression | Default and software-only Rust suites, default/software/diagnostics Clippy, 16 Qt oracle cases, packaged export and native X11 progression passed. Local forced llvmpipe remains a known failure. |
| P8 Comparison | Rotated matched Qt/V1/V2 software trials and recorded 1080p and 4K profiles, verified seek/zoom and trim timings. The disposable Fit/Restore model and native input tests passed. The final AppImage completed the ten-minute shared-project soak with 571 changed picture samples. |
| P9 Handoff | Both hosted jobs passed at `cdcf871`. On the final README rebuild `f4e1a34`, Windows and the supported Linux paths passed. Forced llvmpipe failed its pixel assertion on both hosted attempts. The final binaries and corresponding sources are verified locally. |

[V2 evidence](prototype-v2-evidence/) is separate from the
[V1 reproduction record](prototype-evidence/REPRODUCE.md). The three requested
Windows comparison files were absent in the approved workspaces. Their
reported defects and comparison results come from the maintainer brief.

[Final report](PROTOTYPE_V2_REPORT.md) records the distribution and branch
handoff, reproducible benchmark conditions and remaining physical RTX
and Windows 11 validation.
