# SpoolCut Rust + Slint prototype V2 roadmap

The V2 branch, `prototype/rust-slint-v2`, starts at the verified V1 handoff
`1c2760db5d2c1603ba081c551dedf142f320951c`. Its application and workflow
sources match the V1 distribution revision `757196c4f4fc5f36b8ac8af3cc886180dc25b220`.
The read-only references are Qt `2ac7a1f6f5ed00416d2cc334ffa0a5cf7ec6fbe6`
and egui V1 `131d21b93a1d9070afb73aceb2d5c572d3e9a0b5`.

| Milestone | Evidence and status |
| --- | --- |
| P0 Baseline | Verified both V1 packages and the common fixture hashes. Fedora, display, driver and media-tool inventory recorded. Wayland CPU-decode trials underway. |
| P1 Frozen video | Review callback delivery, the pinned Slint notifier and Winit redraw scheduling. Validate with external pixel and clock observations. RTX 4070 Ti validation requires the external machine. |
| P2 Accelerated playback | Compare effective libmpv options on the same target. Measure source time reached and decoder and presentation counters independently. |
| P3 Functional fixes | Source duration and endpoint at EOF, and System Information layout. |
| P4 Slint performance | Instrument allocations, copied bytes, renderer work, and view updates. |
| P5 Startup and build | Track startup stages and incremental builds with two jobs. |
| P6 Packaging | Produce independently named V2 AppImage, portable ZIP and matching source. |
| P7 Regression | Run the existing model and lossless gates plus V2 renderer and layout coverage. |
| P8 Comparison | Save matched and legacy results with differences in test conditions. Perform the isolated Fit/Restore exercise. |
| P9 Handoff | Push V2 only. Validate the same candidate locally and on hosted Linux and Windows. |

[V2 evidence](prototype-v2-evidence/) is separate from the
[V1 reproduction record](prototype-evidence/REPRODUCE.md). The three requested
Windows comparison files were absent in the approved workspaces. Their
reported defects and comparison results come from the maintainer brief.
