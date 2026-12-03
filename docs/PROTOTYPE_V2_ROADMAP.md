# SpoolCut egui V2 roadmap

Branch `prototype/rust-egui-v2` starts at the verified egui handoff
`dd4da7a699d4bdda157976b0c0c250701aef2ea7`, which retains the distribution
commit `131d21b93a1d9070afb73aceb2d5c572d3e9a0b5` and the V1 evidence.
The Qt and Slint workspaces are reference inputs.

| Milestone | Status |
| --- | --- |
| P0 Baseline | Verified the original package checksums and reproduced the software playback comparison before modifying the app. [Samples](prototype-v2-evidence/p0-baseline-measurements.csv) |
| P1 Memory | Audit the staging buffer, texture ownership, libmpv allocations and Mesa mappings. |
| P2 CPU | Isolate upload, libmpv presentation and egui painting. Measure callback and UI pass rates. |
| P3 Startup | Measure release launch and first picture, then assess library loading and renderer fallback. |
| P4 Accelerated video | Compare the same source range and viewport with Qt's libmpv configuration. Retain the forced Mesa diagnostic. |
| P5 Playback defects | Separate source and timeline clocks, preserve the last valid picture on resize, and retest clip joins. |
| P6 Graphics fallback | Verify the system OpenGL, explicit software and direct Mesa entry points. |
| P7 Windows footprint | Resolve system OpenGL before traversing PE imports. Keep the complete app-local Mesa closure in its own directory. |
| P8 Rust and build | Inventory selected dependency features and rerun the controlled build timing exercise. |
| P9 Regressions | Run the exact timing, editing, export and native rendering suite on the final candidate. |
| P10 Benchmark | Retain matched raw samples and distinguish presentation counters from visible picture observations. |
| P11 Distribution | Use a V2-only workflow and store binary and corresponding source artifacts by exact revision. |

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
