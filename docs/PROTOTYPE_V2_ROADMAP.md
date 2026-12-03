# SpoolCut egui V2 roadmap

Branch `prototype/rust-egui-v2` starts at the verified egui handoff
`dd4da7a699d4bdda157976b0c0c250701aef2ea7`, which retains the distribution
commit `131d21b93a1d9070afb73aceb2d5c572d3e9a0b5` and the V1 evidence.
The Qt and Slint workspaces are reference inputs.

| Milestone | Status |
| --- | --- |
| P0 Baseline | Verified the original package checksums and reproduced the software playback comparison before modifying the app. [Samples](prototype-v2-evidence/p0-baseline-measurements.csv) |
| P1 Memory | Reused aligned video staging and native texture storage. Matched Rust allocation bytes fell from 356 MB to 84 MB. [Allocator samples](prototype-v2-evidence/allocator-v2.txt) |
| P2 CPU | Switched libmpv event wakeups to single-pass scheduling and sampled counters in diagnostics. The local software profile shows a 28% CPU reduction. [Local comparison](prototype-v2-evidence/local-v2-profile.json) |
| P3 Startup | Profiled graphics, media loading, render initialization and probing. Removed the concurrent loader. Exact-package testing exposed a delay from waiting for playback readiness before providing a render target. The initial-load priming correction is `30a533c`. [Startup samples](prototype-v2-evidence/startup-ab.txt) |
| P4 Accelerated video | Repeated legacy 4K and 1080p trials. The Qt-style profile cut 4K drops to two on both GPUs at its different quality settings. [Counters](prototype-v2-evidence/legacy-gpu-trials.txt) |
| P5 Playback defects | Separated the clocks and retained EOF pictures. Local native smoke checked AVC/AAC and HEVC/PCM at pause and EOF, including a 4K source. [Smoke output](prototype-v2-evidence/local-render-smoke.txt) |
| P6 Graphics fallback | Unified the llvmpipe child environment for explicit and direct Windows entry points. Package workflow tests both routes and records forced hardware behavior. |
| P7 Windows footprint | The pilot ZIP removed the duplicate Mesa import closure and passed the packaged Windows smoke. The complete isolated Mesa fallback remains in the bundle. |
| P8 Rust and build | Inventory selected dependency features and rerun the controlled build timing exercise. |
| P9 Regressions | The local lint and 15 default tests passed. The exact package and production oracle checks continue. [Validation](prototype-v2-evidence/local-validation.txt) |
| P10 Benchmark | Retain matched raw samples and distinguish presentation counters from visible picture observations. |
| P11 Distribution | The packaging pilot passed both hosted jobs. Both jobs passed for the [`f28c34d` package trial](https://github.com/bugrakoc/SpoolCut/actions/runs/47193733535). The initial-load correction `30a533c` supersedes it in [run 47199069952](https://github.com/bugrakoc/SpoolCut/actions/runs/47199069952). |

The local comparison ran on Fedora KDE 45, Intel i7-2630QM, 7.6 GiB RAM,
Mesa 26.2.8, Intel HD 3000/i915 and GT 540M/Nouveau. The desktop session
uses KWin 6.8.3 Wayland. The software tests use isolated 1280 × 800 Xvfb,
llvmpipe with two workers, CPU decoding and null audio. AC was connected
and SELinux enforced. The requested Windows comparison files were absent
from the three project directories. The maintainer's Windows results
remain the observed reference for QXL.

The [V1 reproduction guide](prototype-evidence/REPRODUCE.md) supplies the
fixture and test commands. Local V2 working logs are under
`prototypes/egui/work/v2/`. Tracked samples and final reproductions go
under [V2 evidence](prototype-v2-evidence/).
