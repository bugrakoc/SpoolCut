# SpoolCut Rust + egui feasibility report

## Executive summary

Retain Qt for production. The Rust editor model transfers across GUI
frameworks and continues to preserve exact timing, independent repeated
source cuts and the narrow verified stream-copy export. egui provides a
native editor with integrated libmpv video, software OpenGL on Linux and
Windows, and straightforward callback-driven updates. The prototype
also requires an application-owned timeline widget, editing interactions
and graphics-state handling. Debian's intermittent forced OpenGL video
failures and the remaining physical-platform checks prevent a production
migration decision.

The production reference is released SpoolCut 0.6.0 at
`2ac7a1f6f5ed00416d2cc334ffa0a5cf7ec6fbe6`. The Slint distribution
reference is `757196c4f4fc5f36b8ac8af3cc886180dc25b220`. The egui
prototype lives in `prototypes/egui/`. The reference worktrees were read
only, with disposable source copies for build experiments.
[Released Qt packages](https://github.com/bugrakoc/SpoolCut/releases/tag/v0.6.0)
[Slint distribution workflow](https://github.com/bugrakoc/SpoolCut/actions/runs/46747866796)
[Slint feasibility report](https://github.com/bugrakoc/SpoolCut/blob/prototype/rust-slint/docs/PROTOTYPE_REPORT.md)

## Architecture and provenance

| Component | Origin and responsibility |
| --- | --- |
| Exact timing, edit transactions, probe, media processes, project JSON and export | Derived from the pinned Slint candidate, with checked-arithmetic method names, a zero default, and independent process-tool lookup. The GPL-3.0-only tests and fixture bytes carry forward. |
| libmpv client and playback session | Adapted client ABI, end-file and restart events, exact seek calculations, current clip identity and a single coalesced successor load. egui adds a client wakeup handler and passes pixels in an owned buffer. |
| egui controls and timeline | New immediate-mode desktop shell, resizable panels, custom timeline painter with visible-range indexing, native dialog dispatch and explicit pointer transactions. The model retains authoritative PTS and rational times. |
| Preview rendering | New eframe/glow integration with a registered texture backed by a root-context FBO. Software video renders RGB0 into an aligned, bounded libmpv target and transfers RGB to an egui texture. Both decode on the CPU. |
| Validation and release | Adapted package dependency collection, Rust vendoring and corresponding source, native keyboard tests, FFprobe differential, fixture generation and process-tree sampling. Windows adds a distinct Mesa WGL launch directory. |

On-screen size is measured in device pixels. egui registers the preview
texture once and owns its deletion. The preview owns its framebuffer and
releases that and the libmpv render context before eframe tears down its
current GL context. The adapter restores framebuffer bindings, viewport,
scissor box, texture selection, clear color and blend state around libmpv.
Renderer and client callbacks request repaint from their thread. Media
probe and export send their results back to the UI and support
cancellation. Rendering and libmpv commands run on the UI thread.
[Source and build guide](../prototypes/egui/README.md)

## Rendering validation

| Video decode | Video presentation | GUI | Observed result |
| --- | --- | --- | --- |
| CPU | libmpv OpenGL | Intel HD 3000 OpenGL ES 3.0, virtual KWin Wayland | AVC/AAC, HEVC Main 10/PCM, valid composed image, edited join, twelve seeks and resizes passed. |
| CPU | libmpv software | Intel HD 3000, virtual KWin Wayland | Same smoke passed with software video. |
| CPU | libmpv software | Mesa 26.2.7 llvmpipe, isolated Fedora X11 | Same smoke passed with CPU GUI rasterization. |
| CPU | libmpv OpenGL | Mesa 26.2.7 llvmpipe, isolated Fedora X11 | Same smoke passed. |
| CPU | libmpv software | Mesa llvmpipe, native Win32 on Windows Server 2025 runner | Relocated ZIP passed the composed image, clocks, edited join and seek/resize assertions in trial `46763571029`. |
| CPU | Forced libmpv OpenGL | Mesa 25.0.7 llvmpipe, Debian 13 X11 | Earlier hosted trials failed the AVC or HEVC composed-preview check. Slint reported similar failures on this driver. Driver-level cause remains unresolved. |
| Hardware | Any | Any | Outside the controlled CPU-decoding experiment. |

OpenGL presentations in software Mesa exercise the OpenGL API but use
CPU rasterization. Selecting software video independently on the Intel
GUI verifies the distinction between video presentation and the GUI
renderer. Windows uses an app-local Mesa `opengl32.dll` and
`libgallium_wgl.dll` from MSYS2 and checks the reported renderer.
Linux uses the host's Mesa. Fedora Wayland recovered from forced EGL
initialization failure by relaunching with Mesa llvmpipe and software
video. In-session device-loss recovery remains unverified.

- [Intel Wayland OpenGL](prototype-evidence/wayland-intel-gl.txt)
- [Intel Wayland software video](prototype-evidence/wayland-intel-mixed.txt)
- [Fedora llvmpipe software video](prototype-evidence/x11-mesa-mixed.txt)
- [Fedora llvmpipe OpenGL video](prototype-evidence/x11-mesa-gl.txt)
- [Injected EGL startup failure and recovery](prototype-evidence/gui-startup-fallback.txt)
- [Known Debian driver behavior in Slint](https://github.com/bugrakoc/SpoolCut/blob/prototype/rust-slint/docs/prototype-evidence/debian-opengl-emulation.txt)

## Functional and automated validation

| Requirement | Evidence |
| --- | --- |
| Editing and timing | Thirteen library tests and one timeline geometry test passed with default and software-video-only builds. Coverage includes exact arithmetic, anchor zoom, retiming, safe boundaries, repeated source instances, missing sources, cancellation and no-clobber output. |
| Media parity for fixture subset | Qt and egui agree on internal safe boundaries and exclusive source end for the supported MP4/MOV fixtures. Matroska is preview-only in egui. VFR and shortened-tail fixtures retain their exact timings. |
| Native dialogs and input | Isolated X11 drove the KDE portal, internal bin drag, open/save-copy, trim and relink. The trimmed first clip retained its new source start, and the second clip retained both original source cuts. Native Space advanced the retimed VFR project across the join. |
| Export demonstration | The two allowlisted native-speed AVC fixtures produced a 4.000-second MP4 with 96 verified compressed packets and decoded frames. The process verifies configuration and DTS, PTS and duration, then publishes without replacing a destination. |
| Lifecycle | AVC and HEVC preview and 48 kHz AAC/PCM clocks passed with null audio. The smoke exercised seek and resize bursts and closed active preview contexts. |
| Native Wayland desktop | Renderer and video smoke passed in isolated KWin. File chooser and Dolphin drop coverage in the physical Wayland session remain open. |
| Windows 11 and RTX 4070 Ti | Hosted Windows Server is the Windows runtime evidence. Physical Windows 11 VM and RTX 4070 Ti access were unavailable. Exact placement of native accessibility focus and mixed-DPI behavior remain manual checks. |

The local Rust toolchain was 1.100.1. Formatting, Clippy for all
targets with warnings denied, both feature configurations, and the
release build passed. Testing used decoder-enabled FFmpeg and libmpv
from the verified reference bundle, since Fedora's system build lacks
the requested HEVC decoder. The X11 portal run succeeded after shortening
the isolated runtime socket pathname for KDE's KIO workers.

- [Rust results](prototype-evidence/rust-validation.txt)
- [Qt differential](prototype-evidence/fixture-differential.json)
- [KDE portal and native edit results](prototype-evidence/kde-portal.jsonl)
- [Synthetic HEVC preview](prototype-evidence/screenshots/wayland-synthetic-hevc.png)
- [Exact fixtures](prototype-evidence/fixture-manifest.json)
- [Reproduction commands](prototype-evidence/REPRODUCE.md)

## Three-way performance comparison

The benchmark ran on AC power with the Core i7-2630QM, 7.6 GiB RAM,
Mesa 26.2.7 and Fedora KDE 45. One editor ran at a time on an isolated
1280 × 800, 24-bit Xvfb display. All three used the same synthetic
1080p AVC/AAC fixture, CPU decoding, software video presentation and
null audio. Qt and Slint used their verified distribution binaries.
egui used a release build with the candidate's exact Rust source and
lockfile, plus the verified Debian media runtime. The AppImage build
uses Debian instead of Fedora. Controls and compositor paths differ.

The outer clients were set to 1047 × 653 (Qt), 1100 × 675 (Slint) and
1065 × 631 (egui), targeting a 771 × 353 preview surface. The
application and interposer measurements below give the actual render
target sizes. A coarse saturated-pixel scan was also recorded. That
scan can include GUI colors and clip the top edge. It is insufficient
to measure the underlying render target.

| 1080p AVC/AAC metric | Qt 0.6.0 | Slint 757196c | egui |
| --- | ---: | ---: | ---: |
| First observed window, caches uncontrolled | 689 ms | 358 ms | 401 ms |
| Repeat window startup, median (range), five runs | 256 (251–276) ms | 258 (255–259) ms | 290 (280–309) ms |
| First sampled picture, one run | 1,079 ms | 745 ms | 911 ms |
| Loaded idle CPU, median % of one core | 0.97% | 0.00% | 0.00% |
| Loaded idle PSS / RSS | 172.3 / 177.0 MiB | 158.3 / 162.8 MiB | 219.0 / 253.5 MiB |
| Playback CPU, median (range), % of one core | 91.9 (74.1–105.0)% | 98.8 (53.9–114.5)% | 194.0 (189.1–206.4)% |
| Playback PSS / RSS, median | 193.7 / 198.6 MiB | 173.3 / 177.7 MiB | 234.2 / 268.5 MiB |
| Peak sampled RSS | 198.6 MiB | 177.8 MiB | 268.5 MiB |
| Changed picture samples during 60 seconds | 58 / 58 | 58 / 58 | 58 / 58 |
| Right-key to first changed picture sample, median (range) | 53.5 (51.1–54.6) ms | 45.0 (39.4–54.0) ms | 73.5 (72.2–77.7) ms |

The repeat startup increase for egui was about 13% relative to Qt.
The comparisons triggered review for playback CPU, sampled RSS and
seek response. egui uses a CPU rasterizer at the GUI layer in this
setup, with a separate software video buffer and texture upload. The
measurements do not assign the whole difference to immediate-mode
programming or to a specific driver operation. The sampling interval
allows changed pictures between dropped frames. The 60-second
software runs do not determine frame pacing on a physical GPU.

- [1080p raw samples](prototype-evidence/paired-1080p.csv)
- [Test conditions](prototype-evidence/paired-1080p-conditions.json)
- [Host and toolchain inventory](prototype-evidence/host-inventory.txt)
- [Ranges and resource measures](prototype-evidence/paired-1080p-summary.json)
- [Five native seek samples](prototype-evidence/seek-comparison.json)

### HEVC counter comparison

Both HEVC workloads use 24 fps Main 10 with PCM at the same duration,
and use CPU decode and software video. The three black-box candidates
all opened the same copy of each fixture. The released Qt executable
also ran with a measurement-only interposer on its existing libmpv
renderer. Slint and egui used their built-in counters in separate runs.
The Qt and Slint render targets were 771 × 353. The built-in egui
counter run used its default 806 × 397 target.

| Nine-second counter run | Qt 0.6.0 | Slint 757196c | egui |
| --- | ---: | ---: | ---: |
| 1080p presentation drop count | 0 | 3 | 0 |
| 4K presentation drop count | 0 | 7 | 0 |
| 1080p decoder drop count | 0 | Unavailable | 0 |
| 4K decoder drop count | 0 | Unavailable | 0 |
| 1080p max sampled absolute A/V difference | 41.7 ms | 41.4 ms | 41.5 ms |
| 4K max sampled absolute A/V difference | 41.7 ms | 41.4 ms | 41.6 ms |
| 1080p seek-to-render callback median | Unavailable | 51 ms | 133 ms |
| 4K seek-to-render callback median | Unavailable | 164 ms | 396 ms |

The 4K software run did not reproduce the 112 presentation drops from
Slint's previously recorded Intel OpenGL workload. The earlier result
used a different presentation path and a different GUI driver. This
experiment establishes a matched CPU-presentation comparison. It leaves
the original hardware result open until all three candidates can use
the same physical graphics path and capture equivalent counters.
Qt also selects libmpv's fast profile. Respect the different property
sampling and command delivery when interpreting these counts.

- [Qt 1080p counters](prototype-evidence/qt-counters-hevc-1080p.txt)
- [Qt 4K counters](prototype-evidence/qt-counters-hevc-4k.txt)
- [Slint 1080p events](prototype-evidence/slint-counters-hevc-1080p.jsonl)
- [Slint 4K events](prototype-evidence/slint-counters-hevc-4k.jsonl)
- [egui 1080p events](prototype-evidence/egui-counters-hevc-1080p.txt)
- [egui 4K events](prototype-evidence/egui-counters-hevc-4k.txt)
- [Matched 1080p resource samples](prototype-evidence/paired-hevc-1080p.csv)
- [Matched 4K resource samples](prototype-evidence/paired-hevc-4k.csv)

### Ten-minute shared-project soak

Each editor opened the same 650-second project with ten instances of the
same 65-second 1080p AVC/AAC source on independent cuts. The first 600
seconds were sampled on the same Xvfb configuration as the paired run.
Qt, Slint and egui all reached the end of the 600-second sample window.

| Soak metric | Qt 0.6.0 | Slint 757196c | egui |
| --- | ---: | ---: | ---: |
| Changed preview samples | 574 / 574 | 575 / 575 | 577 / 577 |
| Median CPU, % of one core | 104.6% | 104.8% | 194.1% |
| Median PSS | 258.9 MiB | 224.6 MiB | 298.1 MiB |
| Peak sampled RSS | 269.9 MiB | 240.7 MiB | 353.1 MiB |

Snapshot changes establish progress through the measured window.
This protocol lacks frame-level gap and A/V measurements at clip joins.

- [Soak project](prototype-evidence/shared-soak.spoolcut.json)
- [Raw soak samples](prototype-evidence/shared-soak.csv)
- [Soak conditions](prototype-evidence/shared-soak-conditions.json)
- [Soak summary](prototype-evidence/shared-soak-summary.json)

## Developer experience

The transferable Rust model supplies 1,912 lines for timing, editing,
media, processes, project storage and export. The egui source has 5,063
Rust lines overall, including 552 for the libmpv ABI, 415 adapted
playback-session lines, and 330 validation lines. The shell, timeline and
OpenGL integration account for 1,847 lines including startup and
platform glue. These figures count blanks and inline tests. Slint has
4,936 Rust lines and 298 declarative UI lines. The Qt baseline has 3,818
desktop and 3,994 core source lines in the prior feasibility inventory.
The implementations have different feature scope.

Measured development differences include direct Rust composition of
layout and input, and eframe's public root context and native texture
registration. Slint needed a render notifier, a borrowed texture
lifetime and software image adapter. Qt supplies native widgets, menu
integration, mature accessibility and a current-context widget paint
lifecycle. egui still needed custom selection, scroll and trim behavior,
plus a source-level renderer ownership contract. The timeline's pixel
coordinates can be changed independently of the exact Rust model.
The Slint adapter uses generated declarative callbacks and bindings.
Both Rust implementations share useful regression tests, which reduces
reuse effort without establishing an inherent GUI framework advantage.

The Rust compiler and Clippy surfaced API differences in file drop,
image storage, screenshot borrowing and fallible numeric trait method
names during this experiment. The release-mode tests cover actual runtime
rendering beyond compile-time guarantees. The Linux normal/build graph
contains 244 resolved packages including the application. Selected
eframe features enable glow, X11, Wayland, accessibility and persistence.
The active renderer graph selects glow. There are 32 explicit unsafe blocks. The libmpv API adapter has 26,
the GL context/state code has five, and Win32 console attachment
has one. Code that changes project cuts and verifies exports
runs in safe Rust.

The explicit GUI thread ownership makes the eframe integration easier
to trace than Slint's notifier and queued callbacks in this prototype.
This is an engineering assessment. It does not establish an advantage
for full desktop maintenance. The Qt baseline remains the most mature
platform shell, and the Slint software GUI avoids an OpenGL dependency
on its CPU rendering path.

| Maintenance area | Qt Widgets | Slint | egui |
| --- | --- | --- | --- |
| App and view state | Retained widgets and event dispatch through signals and slots | Declarative properties and generated Rust callbacks | Rust view reads the editor session directly each pass. Pointer gestures and timeline painting are application code. |
| Media threading | Player events and timers integrate with Qt's event loop | Render notifier and queued callbacks hand off to the UI | libmpv event and render callbacks request eframe repaint. A bounded worker handles probe, project and export work. |
| GL lifecycle | The toolkit owns the paint FBO and current context boundaries | Explicit notifier phases, borrowed texture ownership and a separate no-GL GUI option | A public root-context resolver and texture registration simplify the adapter. Context state restoration and startup fallback remain application responsibilities. |
| API and compiler feedback | Stable Qt Widgets APIs and native build tooling already exercised by production | Pinned generated bindings and winit adapter require coordination during upgrades | eframe is pre-1.0. Its creation-context, texture and input APIs need regression checks on upgrades. Rust and Clippy diagnosed API and ownership mismatches during implementation. |
| Test boundary | Core and desktop regressions cover a broader shipping scope | Exact Rust model can be tested independently of graphics | Same independent model tests, with additional native-window pixel oracles for the integrated renderer. |
| Distribution | Mature production dependency and source bundle | Smaller Windows software GUI runtime | Windows CPU rasterization requires the isolated Mesa and LLVM package closure. Linux uses the system Mesa runtime for GUI rendering. |

The adapter hands libmpv borrowed render parameters and pixel storage.
Each native handle is freed by the library that created it. This keeps
allocator ownership within the correct side of the ABI on MSVC/UCRT64.
The app owns the shared desktop state on the UI thread. Media workers
return values through a channel and receive cancellation via an atomic
flag. Native file chooser operations have their own platform lifetime
and the app does not join them during shutdown.

## Licensing and distribution

The project and reused Slint experiment are GPL-3.0-only. The egui
framework stack uses MIT or Apache-2.0 terms, with distributions
inventoried from the locked target graph. The native dependencies,
including libmpv and the FFmpeg toolchain, are matched to source
packages and build configuration. Packaging rejects a nonfree FFmpeg
configuration. Debian xkbcommon core and its matching X11 and XCB
keyboard companions travel together. The system supplies the Linux
graphics driver and ABI libraries listed by the ELF audit. Some bundled
media libraries link to the system Vulkan loader. The preview needs
no Vulkan device or Vulkan rendering path.

Windows uses the Mesa and LLVM runtime supplied by the selected UCRT64
packages. Corresponding signed source recipes and notices are collected
for the redistributable runtime. The software launch directory isolates
the WGL DLLs from normal driver lookup. The package does not require
installing a host graphics driver. Both packages retain their Linux
or Windows runtime inventories, vendored locked Cargo sources and
revision records.
[Mesa license information](https://docs.mesa3d.org/license.html)
[Mesa llvmpipe builds](https://docs.mesa3d.org/drivers/llvmpipe.html)
[MSYS2 Mesa package](https://packages.msys2.org/packages/mingw-w64-ucrt-x86_64-mesa)

## Hosted distribution candidate

Both hosted jobs passed at binary and corresponding-source revision
`131d21b93a1d9070afb73aceb2d5c572d3e9a0b5`. Linux exercised the relocated
AppImage on Debian Xvfb with software video, a native X11 Space-key VFR
check and the verified no-clobber export. Windows Server 2025 exercised
the relocated ZIP with a system-only PATH and verified Mesa llvmpipe,
software video, AVC and HEVC, the two audio clock checks and resize/seek
sequences. The Debian forced OpenGL video diagnostic retained the full
smoke assertions. It reported failure in this run and remains a
separate diagnostic because both supported software paths work.

- [Distribution workflow](https://github.com/bugrakoc/SpoolCut/actions/runs/46897871301)
- [Linux job](https://github.com/bugrakoc/SpoolCut/actions/runs/46897871301/job/143519076826)
- [Linux AppImage and validation](https://github.com/bugrakoc/SpoolCut/actions/runs/46897871301/artifacts/15614513246)
- [Linux corresponding source](https://github.com/bugrakoc/SpoolCut/actions/runs/46897871301/artifacts/15615222028)
- [Windows job](https://github.com/bugrakoc/SpoolCut/actions/runs/46897871301/job/143519076117)
- [Windows portable ZIP and validation](https://github.com/bugrakoc/SpoolCut/actions/runs/46897871301/artifacts/15611973475)
- [Windows corresponding source](https://github.com/bugrakoc/SpoolCut/actions/runs/46897871301/artifacts/15612473335)

## Migration estimate and manual validation

Planning estimate in engineering weeks. These ranges assume access to
the established Qt regressions, Windows 11 and the physical GPU targets.

| Work | Estimate | Main uncertainty |
| --- | ---: | --- |
| Port source compatibility, AVC/HEVC decoder configuration and safe partitioning | 2–4 | Mixed real-camera GOP and timestamp behavior |
| Port exact retiming, tier and level rules, and advanced VFR recovery | 3–6 | Codec limits and packet-preserving transformed clocks |
| Complete AAC/PCM and three-container export | 3–6 | Audio priming, gaps, sample alignment and mux rounding |
| Complete desktop integration, accessibility and GPU recovery | 3–6 | System dialogs and device changes across Windows and Wayland |
| Rebuild parity CI, source distribution and physical release validation | 2–4 | Clean-image native dependency coverage |
| Total | 13–26 | Remaining production parity and platform validation |

- [ ] Verify the package on the RTX 4070 Ti with GPU video and GUI under KDE Wayland.
- [ ] Relocate the ZIP on Windows 11 and exercise Explorer drops, Open/Save, relink, audio and mixed DPI.
- [ ] Try the normal and software WGL launch paths on Windows 11 with hardware acceleration unavailable.
- [ ] Verify Dolphin external drops and portal FileChooser on native Wayland.
- [ ] Check keyboard-only clip editing, screen reader announcements and contrast.
- [ ] Listen to synthetic AAC and PCM on physical output and compare A/V synchronization at joins.
- [ ] Confirm GL device-loss recovery and the Debian forced-OpenGL failure before considering it supported.

Remaining production work includes broad native-speed and retimed export
parity, cross-container audio constraints and real camera verification.
The experiment uses synthetic media and publishes Actions artifacts.
