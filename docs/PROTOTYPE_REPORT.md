# SpoolCut Rust + Slint feasibility report

## Executive summary

The experimental editor lives in `prototypes/slint/` on
`prototype/rust-slint`. It implements a native Slint desktop, integrated
libmpv preview, exact single-track editing and a verified stream-copy
demonstration. Rust is viable for the editing model. The graphics path
requires explicit integration with Slint's winit and FemtoVG context
lifecycle. A migration decision depends on the physical platform results,
equivalent workflow benchmarks and the cost of porting the production
media rules.

- Distribution candidate `757196c4f4fc5f36b8ac8af3cc886180dc25b220`.
- The paired file-open performance run used `e07b6cfdc8713e029800e6969afa7059e17317c3`.
  The same protocol was repeated on the distribution candidate.
  The shared-project soak used `495aff840006f3b1961d6aa833b4d85b53fb3048`
  with the production spelling for automatic FPS. The distribution
  candidate keeps those Rust sources. It adds the matching AppImage
  keyboard libraries and stronger package validation.
- Released Qt 0.6.0 baseline `2ac7a1f6f5ed00416d2cc334ffa0a5cf7ec6fbe6`.
- The handoff commit adds this report and evidence after the binary candidate
  was built. The package's `source-revision.txt` identifies its exact source.
- Scope, implementation and build instructions are in the [prototype README](../prototypes/slint/README.md).

## Architecture

| Component | Responsibility |
| --- | --- |
| `timing.rs`, `edit.rs` | Reduced exact rationals, stable clip IDs, exclusive source PTS cuts, safe trimming and splitting, frame-rate conformance, undo/redo and gapless timeline spans |
| `media.rs`, `process.rs` | Local container recognition, bounded cancellable FFmpeg/FFprobe children, packet timing and closed-IDR checks |
| `project.rs` | Strict Serde reader for the supported project JSON schema and no-clobber save copies |
| `mpv.rs`, `preview.rs` | Dynamic libmpv ABI, callback handoff, queued UI redraw, current-context FBO, bounded aligned CPU video buffer |
| `application.rs`, `ui/editor.slint` | Rust editing authority, typed Slint bindings, virtualized timeline geometry, desktop input, asynchronous native dialogs and media worker |
| `export.rs` | Allowlisted MP4 demonstration using FFmpeg stream copy and independent packet, decoded-frame and timing verification |

The OpenGL renderer uses Slint's `NativeOpenGL` notifier and a borrowed
RGBA8 texture from the same context. The texture name survives framebuffer
resizes. The notifier frees the libmpv render context and GL objects while
the original GL context is current. The CPU path renders RGB0 in an aligned,
bounded target, copies the three color bytes into a Slint-owned image, and
can run with the separate Slint software GUI. Both set libmpv `hwdec=no`.
Hardware decode acceleration was outside the primary comparison.
Automatic Windows selection uses the software GUI by default. Forced
OpenGL is available for a driver-specific Windows check. Linux automatic
selection attempts OpenGL and can restart with software rendering if
graphics initialization fails before editing starts.
[Slint 1.19.1 texture contract](https://docs.rs/slint/1.19.1/slint/struct.BorrowedOpenGLTextureBuilder.html)
[Slint OpenGL example](https://github.com/slint-ui/slint/blob/v1.19.1/examples/opengl_texture/main.rs)
[libmpv render API](https://github.com/mpv-player/mpv/blob/v0.40.0/include/mpv/render.h)

The view uses floating coordinates for zoom and pointer input. The model
maps those coordinates to rational times and snaps them to stored frame PTS
or verified IDR positions. Dragging a trim edge commits one transaction on
release. Source cuts stay independent across repeated instances. The view
rebuilds visible rows and keyframe marks when edit geometry changes. Playback
updates the clock and playhead separately.

## Validation

Status values distinguish a documented failure, a capability outside the
implementation, and an implemented capability with pending external checks.

| Requirement | Scope and status |
| --- | --- |
| Native desktop | Implemented media bin, preview, timeline, splitters, scroll, status, shortcuts, and rfd file dialogs. X11 checks passed a KDE FileChooser round trip, an internal media-bin drag and a Dolphin drop of a Unicode filename. Wayland portal and external drops, Explorer, full keyboard traversal and mixed-DPI checks remain manual. |
| Independent renderers | OpenGL GUI and video can be selected together. OpenGL GUI and software video can be selected independently. Software GUI and software video use no GL context. |
| Editing | Automated tests exercise both trim edges, split, reorder, cut/paste, undo/redo, frame-rate changes, zoom anchoring and the repeated-source trim regression. Native smoke drives an actual timeline edge through Slint pointer dispatch. |
| Timing | CFR, VFR and a short final frame have fixture-specific checks. AVC/HEVC MP4 and MOV samples are inspected using byte-positioned NALs plus a decode-order/presentation-order partition. Matroska sources with supported codecs are preview-only. |
| Projects | The supported JSON fields preserve integer cuts and rational frame rates. A native relink round trip restored a missing source and both independent cuts. Unsupported fields and invalid cuts fail. Unresolved sources without cached timing use placeholder widths and block timeline playback until resolved. |
| Lossless export | The two checked-in, SHA-256 allowlisted AVC samples can be trimmed and joined as video-only native-speed MP4. The test verifies 96 compressed packets and decoded frames in the join, exact DTS/PTS/durations and AVC configuration. The downloaded AppImage repeated the export and preserved the resulting file on retry. |
| Destination safety | Sources are opened read-only and verified fixture bytes are staged in a private destination-side directory. Successful export publishes with no-clobber persistence. Cancellation and verification failures clean up staging. |
| Production media parity | Production acceptance still requires full AVC/HEVC compliance, level and tier handling, AAC/PCM mux rules, advanced VFR recovery, and output compatibility across containers. |

### Local test results

| Test | Result |
| --- | --- |
| Formatting, default Clippy and release build | Passed with Rust 1.100.1 and conservative two-job builds. |
| Default and software-only Rust test configurations | 14 passed in each configuration. The software-only configuration also passed Clippy. |
| Native KDE Wayland, software GUI and software video | Passed codec-checked AVC/AAC and HEVC Main 10/PCM playback, source orientation, repeated-source trim, a join, and 12 seeks/resizes. |
| Isolated KWin Wayland, Intel HD 3000 OpenGL GUI and video | Passed the same smoke on the actual Intel GPU. KWin used a virtual output. The mpv and Slint paths used OpenGL ES 3.0. |
| Xvfb, FemtoVG GUI with llvmpipe and libmpv software video | Passed the same smoke, which verifies that the video path can be selected separately. |
| Startup fallback | Forced EGL failure on the virtual Wayland display. The program restarted with a software GUI and software video and reported the cause. |
| Physical display, native Wayland OpenGL | The relocated AppImage passed both visual and audio-clock checks on the awake Intel HD 3000 LVDS output. An earlier powered-off VGA session stopped receiving KWin frame callbacks. |
| Standard AppImage launch | The downloaded AppImage mounted through FUSE and opened its native Fedora Wayland window with the software renderer. |
| KDE FileChooser and drag/drop on isolated X11 and D-Bus | Passed import, drag from the media bin to the timeline, project open, and save to a new path. The new project copied both exact intervals. The original project retained its SHA-256. Dragging a Unicode filename from Dolphin also produced a visible preview. |
| Native X11 ruler and zoom | Clicking the ruler snapped to 0.801 s. Dragging across the join moved the preview to the frame at 2.102 s. Ctrl+wheel moved the keyframe markers around the anchored playhead. The scrollbar moved the visible timeline. |
| System Information | Native X11 text selection and clipboard copy returned the window backend, renderer, CPU decode setting, libmpv API and media-tool paths. |
| Fedora hardware audio routing | The AppImage emitted running 48 kHz audio streams into the Intel analog ALSA sink through PipeWire 1.6.12. The negotiated stream samples were float32 for AAC and signed32 for decoded 24-bit PCM. |
| Baseline C++ tests | The 0.6.0 core unit suite and its AVC, VFR, short-tail and 24-bit PCM stream-copy regressions passed with the released media tools on PATH. |

The smoke test records a 48 kHz AAC and PCM audio clock with libmpv's null
audio output. Physical listening remains a separate check. Fedora's system
media stack lacks HEVC decoding. The native tests used the decoder-enabled
libmpv distribution from the verified 0.6.0 AppImage. On a source build,
the application reports a missing video decoder when libmpv opens only the
audio stream.

- [Native software smoke](prototype-evidence/renderer-native-sw.jsonl)
- [Intel OpenGL smoke](prototype-evidence/renderer-virtual-gl.jsonl)
- [Mixed renderer smoke](prototype-evidence/renderer-mixed.jsonl)
- [Automatic startup fallback](prototype-evidence/renderer-fallback.jsonl)
- [Local Rust test output](prototype-evidence/local-test-results.txt)
- [Synthetic AVC screenshot](prototype-evidence/screenshots/native-wayland-software-avc.png)
- [Synthetic HEVC screenshot](prototype-evidence/screenshots/virtual-wayland-intel-hevc.png)
- [Physical Intel packaged OpenGL smoke](prototype-evidence/package-native-opengl.jsonl)
- [Clean Debian packaged software smoke](prototype-evidence/package-clean-debian.jsonl)
- [Normal AppImage FUSE launch](prototype-evidence/native-fuse-launch.jsonl)
- [Verified export from the downloaded AppImage](prototype-evidence/appimage-export.txt)
- [KDE file chooser round trip](prototype-evidence/kde-portal-roundtrip.jsonl)
- [Dolphin external drop](prototype-evidence/dolphin-external-drop.jsonl)
- [Native ruler, zoom and scroll](prototype-evidence/native-ruler.jsonl)
- [Native System Information copy](prototype-evidence/system-information-clipboard.jsonl)
- [Fedora PipeWire hardware audio routing](prototype-evidence/native-pipewire-route.jsonl)

### Regression oracle

The released Qt CLI and Rust probed the same
synthetic files. They agree on the exclusive video end and on each internal
safe cut for the five MP4/MOV cases. The Qt CLI also identifies safe cuts
in the Matroska case. Rust recognizes its timing and deliberately limits
that case to preview. The short-tail sample has 72 frames and ends at
71,500 ticks in a 1/24,000 time base. The genuine VFR sample has 88 frames
over four seconds and a 24 fps nominal clock. Rust's list includes the
exclusive endpoint, which the Qt CLI exposes in a separate field.
[Raw differential data](prototype-evidence/fixture-differential.json)

A separate packaged X11 run opened two VFR instances at a fixed 30 fps
timeline rate. A native Space event started preview. Five timestamps
sampled from the visible playhead showed progress through both instances
and advancing frames on either side of the 1.6-second join. The Qt plan
confirms the 5/4 speed ratio, 4.000-second timeline and independent cuts.
[Qt plan](prototype-evidence/retimed-vfr-qt-plan.json)
[X11 keyboard and playback evidence](prototype-evidence/packaged-x11-keyboard.jsonl)
[Retimed timeline screenshot](prototype-evidence/screenshots/vfr-retimed-timeline.png)

### Platform inventory

| Platform | Environment |
| --- | --- |
| Legacy Fedora | Fedora KDE 45, Linux 7.3.6, SELinux enforcing, Core i7-2630QM (4c/8t), 7.6 GiB available physical RAM in the OS inventory, SATA SSD. Intel HD Graphics 3000 with Mesa 26.2.7 OpenGL 3.3 core and OpenGL ES 3.0. NVC1 GeForce GT 540M uses Nouveau. |
| Displays | KDE Wayland at scale 1, 1366 × 768 integrated panel and 1024 × 768 VGA. The active output changed during the session. An isolated KWin virtual output and Xvfb were also used. |
| Linux media tools | Fedora system libmpv 0.41.0 (client API 2.5) and FFmpeg 9.0.2. Fixture generation used the released Debian FFmpeg 7.1.5-0+deb13u1 with x264/x265. |
| Local build tools | Rust 1.100.1 with LLVM 23.1.5. The Qt source rebuild used GCC 16.2.1, CMake 4.3.0 and Qt 6.11.2 from Fedora. The paired benchmarks used X.Org Xvfb 21.1.26. |
| Windows 11 VM | No connected Windows desktop or QEMU session was available. Windows hosted builds and smoke belong to a separate validation tier. |
| RTX 4070 Ti | Workstation access was unavailable. Real camera files were excluded from fixtures and artifacts. |

## Performance comparison

The released 0.6.0 packages were verified against the original hashes.

| Baseline artifact | Bytes | SHA-256 |
| --- | ---: | --- |
| Linux x86-64 AppImage | 117,320,184 | `015744356feb8ce96f3810bfae7b75a8151aa5d196432a431c012b45d2949c8d` |
| Windows x86-64 portable ZIP | 104,218,646 | `19cb75bbe4c0a913c932467cff5a7aca4ea00aa853784e44b2423b6f275fceb3` |

The local paired test uses the released Linux executable and exact media
bundle, the release-mode Rust executable, and the same 1080p H.264/AAC
fixture. It launches each candidate alone on one 1280 × 800 Xvfb display.
Both decode on the CPU and present video through libmpv's software path.
The outer application clients are 1100 × 675. The different layouts
allocate different preview viewports. The host was on AC power. The
benchmark uses the extracted release to avoid conflating AppImage launch
overhead with editor startup.

[Release assets](https://github.com/bugrakoc/SpoolCut/releases/tag/v0.6.0)
[Fixture generator and hashes](prototype-evidence/fixture-manifest.json)
[Measurement script](../prototypes/slint/scripts/bench.py)

| Metric | Qt 0.6.0 | Rust + Slint |
| --- | ---: | ---: |
| First observed process startup, caches uncontrolled | 332 ms | 256 ms |
| Repeat startup, median (range), five runs | 255 ms (252–258) | 258 ms (255–259) |
| First sampled picture, one run | 1,069 ms | 767 ms |
| Loaded idle CPU, median percentage of one core | 1.90% | 0.95% |
| Loaded idle PSS / RSS | 173.8 / 178.7 MiB | 158.5 / 163.6 MiB |
| Steady playback CPU, median (range), percentage of one core | 158.1% (130.0–166.8) | 140.3% (125.1–148.1) |
| Steady playback PSS / RSS | 195.6 / 200.4 MiB | 177.6 / 182.6 MiB |
| Peak sampled process-tree RSS | 200.4 MiB | 182.9 MiB |

The paired test saw a changed preview in each of 57 Qt and 58 Slint
playback samples. That check is sampled at about one-second intervals.
The matched results stayed within the roadmap's startup and steady
resource review triggers. Qt drop counters, exact displayed-target seek
latency and controlled cold-cache startup remain unmeasured. The paired
test covered software rendering and one 60-second workload per candidate.
[Raw samples](prototype-evidence/paired-1080p-software.csv)
[Test conditions](prototype-evidence/paired-1080p-conditions.json)
[Summary with ranges](prototype-evidence/paired-1080p-summary.json)

Repeating the 1080p test on `757196c` gave a median warm start of 261 ms
for Qt and 264 ms for Slint, steady CPU of 109.2% and 97.2% of one core,
and peak sampled RSS of 199.6 MiB and 182.5 MiB respectively. All 58
playback samples changed in each editor. Absolute CPU utilization varied
across sessions. The relative ordering and the close startup times
were consistent across the two pairs.
[Second run raw samples](prototype-evidence/paired-757196c.csv)
[Second run conditions](prototype-evidence/paired-757196c-conditions.json)
[Second run summary](prototype-evidence/paired-757196c-summary.json)

| Instrumented Rust workload | Preview | Playback | libmpv drop count | Max observed absolute A/V sync | Seek callback median (range) |
| --- | --- | ---: | ---: | ---: | ---: |
| 1080p H.264/AAC, 24 fps | Xvfb, software video and GUI, 771 × 353 | 60 s | 49 | 42 ms | 50 ms (24–51) |
| 4K HEVC Main 10/PCM, 24 fps | Virtual Wayland, Intel OpenGL video and GUI, 771 × 353 | 9 s | 112 | 43 ms | 241 ms (226–297) |
| 1080p H.264/AAC soak, 24 fps | Xvfb, software video and GUI, 771 × 353 | 600 s | 0 | 41 ms | 50 ms (24–75) |

All rows use CPU decoding. The 4K and ten-minute runs used the null audio output. The short 4K run
failed the smoothness expectation on this laptop. The 1080p run
also recorded drops. These warrant comparison with equivalent Qt
instrumentation before a migration. Seek time runs from the request to
a playback restart and an observed render callback. The 25 ms polling
resolution and lack of a compositor presentation timestamp limit precision.
Trim and zoom have correctness and interaction coverage. Comparative
latency, matched GPU utilization and egui measurements remain pending.
[Instrumented 1080p events](prototype-evidence/instrumented-1080p.jsonl)
[Instrumented 4K events](prototype-evidence/instrumented-4k.jsonl)
[Ten-minute Rust soak events](prototype-evidence/instrumented-soak.jsonl)
[Reproduction protocol](prototype-evidence/REPRODUCE.md)

Both editors also completed 600 seconds on the same project containing
ten instances of the same 65-second 1080p H.264/AAC source. The released
Qt CLI verified the 650-second plan before playback. Both used CPU
decoding, software rendering and libmpv's null audio output. All 570 Qt
samples and all 571 Slint samples showed a changed preview. Median CPU
was 156.5% of one core for Qt and 147.2% for Slint. Median proportional
memory was 252.6 MiB for Qt and 226.9 MiB for Slint. Peak sampled RSS
was 276.0 MiB and 261.2 MiB respectively. This test detects stalls at
roughly one-second intervals. It does not measure dropped frames at joins.
[Raw Qt soak](prototype-evidence/qt-soak.csv)
[Raw Slint soak](prototype-evidence/slint-soak.csv)
[Soak summary](prototype-evidence/shared-soak-summary.json)

The clean, configured Qt source build took 68.36 seconds with two jobs.
The first clean Rust release build took 620.43 seconds with two jobs.
Some test-fixture preparation overlapped that early Rust build, so the
difference is observational. Five no-change Rust builds took about 0.6
seconds each. Five no-change Qt builds took about 0.03 seconds each.
After a Rust project module change, the release rebuilt in 22.95
seconds without recompiling dependencies. Touching each editor's preview
source triggered a compile and link against warm dependencies. The single
run took 7.78 seconds in Qt and 23.64 seconds in Rust.
[Raw build timings](prototype-evidence/build-times.json)

Five matched Right-arrow seeks in the same paused 1080p project took a
median of 53.59 ms (49.71–56.47 ms) on Qt and 42.26 ms (39.78–50.68 ms)
on the distribution AppImage. Both ran on Xvfb with CPU video decoding,
software rendering and the null audio output. These samples include key
delivery and 10 ms polling for a changed displayed frame. They establish
the observed response to the shortcut. Exact target-frame presentation
latency and compositor flip timestamps remain unmeasured.
[Five matched seek samples](prototype-evidence/seek-display-comparison.json)

## Developer experience

The transaction boundary in `edit.rs` makes the repeated-instance defect
reproducible without a graphics context. Stable clip IDs allow selection to
survive offset changes. Rust's types and checked arithmetic make it possible
to follow source timing separately from timeline geometry. Type mismatch
and incomplete case handling were caught during compilation. The compiler
also exposed architecture drift in Slint's public Rust API during the
prototype, including its generated callback naming and backend features.

Slint is compact for pane layout, visual state and reusable controls.
Qt gives the application a mature widget runtime, production platform
integration, an established test stack and a straightforward
`QOpenGLWidget` lifecycle. The Slint port needed extra Winit input hooks,
a render notifier, explicit GL state and framebuffer handling, and a
separate software frame adapter. The unstable winit adapter behind the pinned
feature is a maintenance dependency. The pure Rust model and the typed UI
bindings can be kept if a later experiment changes renderers.

The candidate has 4,936 application-owned Rust lines and 298 Slint
lines. The Rust count includes 912 lines in the combined mpv and preview
modules, 424 lines in the validation harness and inline unit tests in the
other modules. The production Qt application has 3,818 desktop and 3,994
core lines. The ports differ in scope. Counts include comments and blanks
and exclude generated code, lockfiles and build scripts.

The 29 explicit `unsafe` blocks are confined to `mpv.rs` (24),
`preview.rs` (4) and the Windows error-dialog path in `main.rs` (1).
The rest of the editor, including exact timing, project IO and command
undo, uses safe Rust. The native interfaces require review when changing
the libmpv ABI, the Slint rendering API or Windows error reporting.

The locked graph has 555 package entries. Cargo resolved 365 Linux and
276 Windows normal/build entries including the application for the selected
targets. Target counts include proc macros and build dependencies.
[Cargo inventory](prototype-evidence/cargo-inventory.json)

Implementation proceeded without routine milestone approvals. Git
commits and the local fixture and validation logs preserved the work
across an interruption. The egui branch supplied no comparable candidate
measurements. An equal timebox for an identical feature change on Qt,
Slint and egui remains open.

## Dependencies and licensing

- Slint 1.19.1 and the enabled Slint components are used under
  `GPL-3.0-only`, one of the alternatives published for this exact version.
  The build enables winit, FemtoVG/OpenGL, software rendering and
  accessibility. It leaves Qt, Skia, WGPU and live preview disabled.
  [Slint 1.19.1 licenses](https://github.com/slint-ui/slint/blob/v1.19.1/LICENSE.md)
- rfd 0.18.0 uses MIT and the XDG portal or Win32. libloading 0.9.1 uses
  ISC. glow 0.18.0 offers MIT, Apache-2.0 or Zlib. Serde and serde_json
  offer MIT or Apache-2.0. SHA-2, tempfile and the test stack are pinned
  in Cargo.lock. Exact target-specific notices belong with each package.
  [rfd 0.18.0 backend documentation](https://docs.rs/rfd/0.18.0/rfd/)
- Debian's libmpv package declares its binaries GPL-3-or-later because
  of the linked libsmbclient, with GPL-2-or-later and LGPL-2.1-or-later
  upstream code. Packaging records the FFmpeg build configuration and
  rejects `--enable-nonfree`. Debian source packages are matched by
  exact package/version. Windows source archives are checked against the
  installed MSYS2 signing keyring. The build recipe vendors the locked Rust
  sources and retains Rust, native and AppImage runtime notices.
- The ZIP and AppImage have an experimental identity, no launcher
  installation hook, no telemetry, no runtime update/download mechanism,
  and no production configuration file. Local tools allow only recognized
  MP4/MOV/Matroska input through an explicit demuxer and a file-only
  protocol allowlist.

## Hosted validation and artifacts

Candidate `757196c4f4fc5f36b8ac8af3cc886180dc25b220` was built by the
branch-scoped workflow. Linux passed formatting, lint, both the default
and software-only tests, the release build and the fixture differential.
It verified both archive checksums. The relocated AppImage displayed AVC
and HEVC and passed both audio clocks, repeated-instance editing and a
native X11 keyboard test through a retimed VFR join. The final hosted run
also passed forced OpenGL presentation under llvmpipe, OpenGL GUI with
software video, and pure software. Earlier runs and local Debian trials
failed forced OpenGL intermittently. Treat that mode as unresolved on
Debian's software OpenGL driver.

The hosted Windows Server 2025 job passed formatting, lint, 14 Rust
tests, release compilation, archive checksum verification and the
relocated portable ZIP smoke with a system-only PATH. Both codecs decoded
and displayed through the software GUI and video renderers. The runner
provides native Win32 build and hosted desktop evidence. Windows 11 VM
and physical Windows GPU checks remain open. Both jobs passed in the
distribution workflow.

- [Candidate workflow](https://github.com/bugrakoc/SpoolCut/actions/runs/46747866796)
- [Linux job](https://github.com/bugrakoc/SpoolCut/actions/runs/46747866796/job/143002520719)
- [Linux AppImage artifact](https://github.com/bugrakoc/SpoolCut/actions/runs/46747866796/artifacts/15541502744)
- [Linux corresponding sources](https://github.com/bugrakoc/SpoolCut/actions/runs/46747866796/artifacts/15542311424)
- [Windows job](https://github.com/bugrakoc/SpoolCut/actions/runs/46747866796/job/143002521177)
- [Windows portable ZIP artifact](https://github.com/bugrakoc/SpoolCut/actions/runs/46747866796/artifacts/15542801063)
- [Windows corresponding sources](https://github.com/bugrakoc/SpoolCut/actions/runs/46747866796/artifacts/15542641381)
- [Hosted Linux renderer evidence](prototype-evidence/hosted-linux-renderers.jsonl)
- [Earlier Linux renderer and keyboard test failure](prototype-evidence/hosted-linux-97a8452.jsonl)
- [Linux ELF ABI audit](prototype-evidence/linux-appimage-abi.txt)
- [Hosted Windows renderer evidence](prototype-evidence/hosted-windows-renderer.jsonl)
- [Downloaded Windows ZIP verification](prototype-evidence/windows-zip-validation.json)
- [Downloaded corresponding source verification](prototype-evidence/corresponding-sources.jsonl)

The AppImage requires glibc 2.39 or newer by ELF symbol version. The
downloaded image contains 214 native library files, an inventory of 198
Debian packages and 364 Rust crate entries. The Windows ZIP contains 140
DLLs, 114 MSYS2 package entries and 271 Rust crate entries. Its CRC,
embedded source revision and expected runtime files passed local checks.
Neither package bundles Qt. The packaged Linux display tests ran without
development tools or media executables on the clean Debian PATH.

Local artifact root is `prototypes/slint/dist/757196c/`. The platform
subdirectories contain their binary and checksum. The `sources/`
subdirectories contain the corresponding source archive and checksum.
All four downloaded files passed SHA-256 verification. Both source
archives contain the exact candidate revision, vendored Cargo sources,
build instructions and platform-native source inventories.

| Artifact | Bytes | SHA-256 |
| --- | ---: | --- |
| Linux AppImage | 103,201,272 | `877d4e23052338e91e6bcd156ee04ed9cc651885895d93cef21bbee2946f9ab5` |
| Linux corresponding sources | 784,026,100 | `c0d5ef6f6e91e367f0a520b8276fc2c9abdc57e89a3a0e40e7b9d07d520921ca` |
| Windows portable ZIP | 84,780,301 | `d1659f49addaae84268261ed7e7b88b8d242ca1c4afd78424e5e7f1216a32d5c` |
| Windows corresponding sources | 1,468,906,172 | `bbc328cc61c2db09ea3c2f73cb8c902653490ede50e90e3743d33486237078e4` |

## Known limitations

- Native X11 keyboard input exposed a crash when Fedora's host
  `libxkbcommon-x11` used the AppImage's Debian `libxkbcommon` core.
  The matching Debian core, X11 companion and XCB keyboard libraries
  now travel together. The package check sends a real Space key
  and verifies the playhead and visible frames through the retimed VFR
  join. The first hosted check used two times that both mapped to the same
  source frame. The corrected test samples distinct source times and
  compares the actual timeline playhead to both expected clip intervals.
- Debian Mesa 25.0.7 llvmpipe failed the forced OpenGL integration checks
  in CI and in a local rootless Debian 13 container. Reproduction included
  blank previews and missing restarts after a seek/resize burst. Reduced
  llvmpipe threading and an OpenGL ES 3.0 cap yielded failures as well.
  The Intel hardware path and native software paths passed the visual
  assertions locally. CI records renderer checks separately from package
  generation and software validation.
  [Debian OpenGL-emulation trials](prototype-evidence/debian-opengl-emulation.txt)
- OpenGL context creation failure can restart the app with the software
  GUI before editing begins. In-progress playback recovery after GPU
  device loss remains unverified.
- Clipboard editing uses an application-local clip clipboard. Native text
  selection and copy are available in System Information. Inter-process
  clip clipboard transfer and detailed accessibility checks remain open.
- Playback advances by loading the next clip. The short smoke verifies the
  join and preserves timeline offsets. Frame-accurate A/V continuity across
  every join is a production parity requirement.
- Long or ambiguous media can hit probe time and output limits. Preview and
  editing eligibility are independent. The UI shows unresolved source
  placeholders when it cannot reconstruct an exact timeline.
- The bundled Linux media libraries link against the system Vulkan loader
  and desktop display libraries. The tested Intel and software renderers
  operate without a Vulkan-capable GPU. The AppImage ABI audit lists the
  system libraries and glibc requirement.
- Fedora's newer Fontconfig configuration produces parser warnings when
  read by the bundled Debian Fontconfig. The native Wayland and X11 tests
  displayed legible controls and project metadata.

## Production migration effort

Planning estimate after the prototype, in engineering weeks. The ranges
assume access to the production regression suite, the required physical
systems and confirmation from the maintainer on project compatibility.

| Work | Estimate | Primary risk |
| --- | --- | --- |
| Port media inspection, stream compatibility and packet boundaries | 2–4 | Closed-GOP proof, decoder configuration, AVC/HEVC side data and real-camera timing |
| Port exact retiming and codec level/tier constraints | 3–6 | Annex limits, VFR recovery and encoded-header semantics |
| Port AAC/PCM stream copy and three-container export | 3–6 | Priming, sample alignment, muxer rounding and staged verification |
| Complete project, timeline, accessibility and platform integration | 2–4 | Native dialogs/DnD, renderer recovery, Windows and high-DPI behavior |
| Rebuild regression oracle, CI, signed sources and release validation | 2–4 | Parity criteria, clean machines, package dependency and license changes |

The bands total 12–24 engineering weeks. They are an estimate, with the
native-platform and media rules as the widest sources of uncertainty.

## Manual validation checklist

- [ ] On Fedora KDE Wayland, test Dolphin file drops, rfd save/open and
  assistive technology. Repeat OpenGL and software preview on the RTX
  4070 Ti system. Intel playback and renderer fallback have automated
  evidence. The X11 tests covered KDE dialogs, relinking, the native
  clipboard and Dolphin drops.
- [ ] On Windows 11, relocate the ZIP to a Unicode path. Verify native
  Explorer drag/drop and dialogs, audio output, DPI, software GUI/video
  and optional OpenGL on a compatible physical machine.
- [ ] With synthetic AAC and PCM, listen through the selected hardware
  audio device. Compare joins and seek feel on the same display size and
  inspect dropped frames and A/V sync under load.
- [ ] Save a new project copy, move a synthetic source, reload and relink.
  Repeat trimming the first of two instances and inspect both exact cuts.
- [ ] Before sharing binaries beyond the experimental artifacts, review
  the matching corresponding source, notices and distribution terms.

## Recommendation

Retain Qt for production. Continue evaluating the Rust model and the
Slint stack if the remaining desktop and performance gates can be closed
on physical hardware. A production port should start only after confirming
native platform behavior and committing to explicit media parity gates.
