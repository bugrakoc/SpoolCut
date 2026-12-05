# SpoolCut Rust + egui feasibility report

> **Historical report — superseded planning recommendations.** This report
> preserves the evidence and conclusions at the time of the prototype.
> The current architecture and development scope are defined in
> [ROADMAP.md](../ROADMAP.md) and [AGENTS.md](../AGENTS.md).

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
- [Sixteen Qt core and stream-copy regressions](prototype-evidence/qt-core-validation.txt)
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
null audio. The primary run used the three verified, extracted distribution
binaries. A separate repeat used an egui Fedora release build linked to
the same bundled media tools. Both reference binaries used Debian
FFmpeg 7.1.5 and mpv 0.40.0. GUI and compositor paths differ.

The outer clients were set to 1047 × 653 (Qt), 1100 × 675 (Slint) and
1065 × 631 (egui), targeting a 771 × 353 preview surface. The Qt
interposer and Slint diagnostics verified 771 × 353. The egui
target size follows from the measured 806 × 397 default render target
and the reduction in client size. A coarse saturated-pixel scan was
also recorded. That scan can include GUI colors and clip the top edge.

| 1080p AVC/AAC metric | Qt 0.6.0 | Slint 757196c | egui 131d21b |
| --- | ---: | ---: | ---: |
| First observed window, caches uncontrolled | 540 ms | 261 ms | 432 ms |
| Repeat window startup, median (range), five runs | 262 (256–307) ms | 281 (259–286) ms | 308 (286–330) ms |
| First sampled picture, one run | 1,128 ms | 714 ms | 888 ms |
| Loaded idle CPU, median % of one core | 1.17% | 0.96% | 0.00% |
| Loaded idle PSS / RSS | 172.1 / 176.7 MiB | 158.0 / 162.7 MiB | 222.7 / 257.3 MiB |
| Playback CPU, median (range), % of one core | 113.6 (90.6–126.0)% | 112.8 (95.7–124.6)% | 193.3 (188.7–201.1)% |
| Playback PSS / RSS, median | 193.6 / 198.3 MiB | 172.7 / 177.2 MiB | 238.3 / 272.9 MiB |
| Peak sampled RSS | 198.3 MiB | 177.4 MiB | 272.9 MiB |
| Changed picture samples during 60 seconds | 58 / 58 | 58 / 58 | 58 / 58 |
| Right-key to verified target patch, median (range) | 53.8 (40.2–57.3) ms | 44.0 (41.4–54.8) ms | 87.2 (77.3–97.9) ms |
| Ctrl+wheel to sampled timeline change, median (range) | 30.4 (23.4–44.4) ms | 39.1 (31.8–44.3) ms | 49.1 (43.1–78.4) ms |

The repeat startup increase for egui was about 17% relative to Qt.
The comparisons triggered review for playback CPU, sampled RSS and
seek response. egui uses a CPU rasterizer at the GUI layer in this
setup, with a separate software video buffer and texture upload.
The measurements cover all work in the application process tree.
They do not isolate the cost of any individual driver or GUI operation.
The sampling interval allows changed pictures between dropped frames.

For the verified target seek, a reference pass captured five settled
keyframe patches. A second native Right-key sequence compared the
first exact pixel-patch match with those targets at 10 ms polling
resolution. The timings include input delivery. Compositor flip
timestamps were unavailable. Pointer zoom uses the same X11 polling
interval and captures ruler, clip and keyframe geometry. The earlier Fedora source-build comparison
had median playback CPU of 91.9%, 98.8% and 194.0%. Its changed-picture
seek medians were 53.5, 45.0 and 73.5 ms for Qt, Slint and egui.

- [Exact-package 1080p raw samples](prototype-evidence/paired-final-package.csv)
- [Exact-package conditions](prototype-evidence/paired-final-package-conditions.json)
- [Exact-package ranges](prototype-evidence/paired-final-package-summary.json)
- [Five verified targets and pointer zoom samples](prototype-evidence/seek-target-final.json)
- [Initial target seek trial and narrow zoom sample](prototype-evidence/seek-target-trial.json)
- [Fedora source-build samples](prototype-evidence/paired-1080p.csv)
- [Host and toolchain inventory](prototype-evidence/host-inventory.txt)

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

The 4K software run produced far fewer presentation drops than Slint's
previous Intel OpenGL workload. The accelerated trials below test the
same source with the GPU presentation path restored. Qt selects
libmpv's fast profile. Property sampling and command delivery vary
across the three implementations.

- [Qt 1080p counters](prototype-evidence/qt-counters-hevc-1080p.txt)
- [Qt 4K counters](prototype-evidence/qt-counters-hevc-4k.txt)
- [Slint 1080p events](prototype-evidence/slint-counters-hevc-1080p.jsonl)
- [Slint 4K events](prototype-evidence/slint-counters-hevc-4k.jsonl)
- [egui 1080p events](prototype-evidence/egui-counters-hevc-1080p.txt)
- [egui 4K events](prototype-evidence/egui-counters-hevc-4k.txt)
- [Matched 1080p resource samples](prototype-evidence/paired-hevc-1080p.csv)
- [Matched 4K resource samples](prototype-evidence/paired-hevc-4k.csv)

### Accelerated 4K trials

With CPU decode and libmpv OpenGL video, both Rust prototypes dropped
frames on both legacy GPUs. The 110 Slint drops on Intel reproduce
the earlier 112-drop workload within two frames. The released Qt
renderer reached about nine seconds of source playback with zero
observed drops on both GPUs.

| Nine-second accelerated 4K trial | Qt 0.6.0 | Slint 757196c | egui 131d21b |
| --- | ---: | ---: | ---: |
| Intel HD 3000 presentation drops | 0 | 110 | 105 |
| Intel HD 3000 max sampled absolute A/V difference | 27.3 ms | 47.6 ms | 41.6 ms |
| Nouveau NVC1 presentation drops | 0 | 142 | 145 |
| Nouveau NVC1 max sampled absolute A/V difference | 27.3 ms | 47.6 ms | 39.1 ms |

The isolated Xwayland desktop initially failed to deliver a synthetic
Space key to any of the three windows. The Qt replay then unpaused
the existing libmpv session programmatically in the released binary.
Slint and egui used their built-in benchmark entry points. The Nouveau
trials used X11. All three Intel trials used native Wayland. Qt also
reproduced the zero-drop result on Intel Xwayland. Qt and Slint used
771 × 353, while egui's
built-in counter run used 806 × 397. Qt selects libmpv's fast profile.
The comparable Rust drop counts warrant investigation of shared libmpv
configuration and composition costs before assigning the slowdown to
either Rust GUI framework.

- [Nouveau hardware identification](prototype-evidence/nouveau-renderer.txt)
- [Intel hardware identification](prototype-evidence/intel-renderer.txt)
- [Initial Xwayland input trial](prototype-evidence/accelerated-xwayland-input-trial.csv)
- [Qt Nouveau renderer samples](prototype-evidence/qt-nouveau-4k.txt)
- [Qt Intel native Wayland renderer samples](prototype-evidence/qt-intel-wayland-4k.txt)
- [Qt Intel Xwayland renderer samples](prototype-evidence/qt-intel-4k.txt)
- [Slint Nouveau counters](prototype-evidence/slint-nouveau-4k.jsonl)
- [Slint Intel counters](prototype-evidence/slint-intel-4k.jsonl)
- [egui Nouveau counters](prototype-evidence/egui-nouveau-4k.txt)
- [egui Intel counters](prototype-evidence/egui-intel-4k.txt)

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
contains 244 resolved packages including the application. The lockfile has 404 entries across targets and feature options. Selected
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

### Controlled build and change exercise

Fresh source snapshots of all three revisions built sequentially on
the same laptop with two jobs. Cargo used the warmed dependency cache
in offline mode and empty target directories. Qt used a fresh CMake
Release/Ninja build. Configuration took 3.20 seconds and is excluded
from its clean-build timing. These builds use each application's normal
release optimization settings.

| Build exercise | Qt 0.6.0 | Slint 757196c | egui 131d21b |
| --- | ---: | ---: | ---: |
| Clean release build | 89.15 s | 624.94 s | 479.51 s |
| Clean peak per-process RSS | 818.0 MiB | 1,093.5 MiB | 871.4 MiB |
| Unchanged build, median of five | 0.03 s | 0.64 s | 0.34 s |
| Incremental preview module change | 7.66 s | 23.45 s | 8.40 s |
| Change Fit caption to Fit Timeline and rebuild | 15.55 s | 24.89 s | 8.11 s |

The preview change was one comment in the renderer source. The second
exercise made the same UI label change in each implementation and
compiled it within the 300-second timebox. It touched the Qt widget
construction, a Slint declarative control and an egui button. The small
scripted edit isolates iteration and generated-binding rebuild costs.
It provides little basis for comparing complex feature authoring.
All edits were confined to disposable copies. No maintainer
intervention was needed for the exercises.

- [Raw build timings, memory and exact revisions](prototype-evidence/build-comparison.json)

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

### Local package verification

Both downloaded binaries match their SHA-256 files. The extracted
AppImage and portable ZIP report the candidate source revision. The
Linux package was relocated to a Unicode path and opened as a normal
FUSE AppImage. The same bundle passed native Intel Wayland OpenGL,
the X11 Space-key VFR workflow, KDE FileChooser/relink, a Dolphin
Unicode-path drop and a 96-packet verified export. The Windows ZIP
passed a local CRC and expected-library check. Hosted Windows provides
its execution evidence.

| Distribution size | Qt 0.6.0 | Slint 757196c | egui 131d21b |
| --- | ---: | ---: | ---: |
| Linux AppImage | 117,320,184 bytes | 103,201,272 bytes | 99,412,472 bytes |
| Windows portable ZIP | 104,218,646 bytes | 84,780,301 bytes | 192,114,699 bytes |

The Linux AppImage has a glibc 2.39 symbol floor, 214 files in its
runtime library directory, 198 Debian inventory entries and 243
Rust crate entries. The Windows ZIP has 161 DLL files, 119 MSYS2
inventory entries and 148 Rust crate entries. It includes Mesa
26.3.1-1, LLVM runtime package 23.1.6-3, mpv 0.42.0-2 and FFmpeg
9.1-1 from UCRT64. Windows package size is a material cost of
providing the independent software GL driver.

| Local binary path under `prototypes/egui/dist/131d21b/` | SHA-256 |
| --- | --- |
| `linux/SpoolCut-Rust-egui-Prototype-Linux-x86_64.AppImage` | `e041c20fe8fd1ab68d4c78e40fab0c1236179cfae5c2f31870a1f65e165eb2d9` |
| `windows/SpoolCut-Rust-egui-Prototype-Windows-x86_64.zip` | `4abb484de865df390a2e5aaa73581460633ad5ea4b0c18a9b48c53f70a7b7015` |

The corresponding-source archives were downloaded and checksum verified.
Both contain the exact revision, vendored Cargo configuration and
offline build instructions. The Windows revision file uses CRLF.

| Local source archive under `prototypes/egui/dist/131d21b/` | Bytes | SHA-256 |
| --- | ---: | --- |
| `linux/sources/SpoolCut-Rust-egui-Prototype-Linux-sources.tar.zst` | 764,293,959 | `a55400bf9a3f2cae45c89dbf3e7656d201f0012feab2e8cbd8d28554dab43b87` |
| `windows/sources/SpoolCut-Rust-egui-Prototype-Windows-sources.tar.zst` | 1,725,728,419 | `4d92e5077c2e27e543ddc17a0b2037455dcce978ac7f79cbf1394ef5d52dc1d0` |

- [Reference binary sizes and SHA-256](prototype-evidence/reference-package-sha256.txt)
- [Corresponding-source verification](prototype-evidence/corresponding-source-verification.json)
- [ELF and glibc audit](prototype-evidence/linux-appimage-abi.txt)
- [Packaged OpenGL playback on Intel Wayland](prototype-evidence/appimage-wayland-intel.txt)
- [Normal AppImage FUSE startup](prototype-evidence/appimage-fuse-startup.txt)
- [Packaged keyboard test](prototype-evidence/appimage-keyboard.json)
- [Packaged KDE dialogs and editing](prototype-evidence/appimage-kde-portal.jsonl)
- [Dolphin Unicode-path drop](prototype-evidence/appimage-dolphin-drop.jsonl)
- [Packaged stream-copy verification](prototype-evidence/appimage-export.json)
- [Windows ZIP verification](prototype-evidence/windows-zip-validation.json)
- [Hosted Win32 Mesa evidence](prototype-evidence/hosted-windows-llvmpipe.txt)
- [Debian software smoke](prototype-evidence/hosted-debian-software.txt)
- [Debian forced OpenGL failure](prototype-evidence/hosted-debian-forced-opengl.txt)

### Remaining defects and validation limits

The native retimed playback captures showed a pause at the clip
boundary, followed by correct within-clip clock progress. At the last
sample in one local VFR test, the visible playhead was about 0.29 seconds
behind the wall clock. A production editor needs a gap and A/V check at
each join. Fedora's isolated D-Bus accessibility service could not
start under the available session permissions. AccessKit controls remain
enabled and assistive technology needs a manual validation pass.
The Linux package can emit Fontconfig parser warnings on the newer
Fedora configuration. Controls and project text displayed in the tested
sessions.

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
The binary and source package revision is fixed at `131d21b`. The
branch also carries the evidence and handoff commits.
[Final branch history](https://github.com/bugrakoc/SpoolCut/commits/prototype/rust-egui)
