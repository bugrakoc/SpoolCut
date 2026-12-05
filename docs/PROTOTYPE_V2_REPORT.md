# SpoolCut Rust + egui prototype V2

> **Historical report — superseded planning recommendations.** This report
> preserves the evidence and conclusions at the time of the prototype.
> The current architecture and development scope are defined in
> [ROADMAP.md](../ROADMAP.md) and [AGENTS.md](../AGENTS.md).

## Executive summary

V2 retains the egui interface, glow renderer, CPU decoding, libmpv
preview, FFmpeg/FFprobe and exact Rust editing model. The two preview
defects have separate fixes. The source clock uses the inspected source
duration, and the renderer preserves a valid texture when a timeline or
source reaches EOF. Software video updates one reusable texture. The
Windows package has one LLVM/Gallium closure for the app-local Mesa route.

The final Windows ZIP is 139.9 MB, down 27.2%, with automatic Mesa
fallback preserved. The Linux AppImage has the same byte count as V1.
In a matched run of the final packages, short software playback CPU
fell from 202.1% to 196.3% of one logical core and empty idle PSS
fell from 151.0 to 136.7 MiB. Loaded and playback PSS changed by
about 1–2 MiB. Warm startup stayed close to V1, and the ten-minute
CPU and PSS medians rose. The allocation test
measured a 76% reduction in bytes requested from Rust's allocator.

Both platforms passed hosted verification. Lossless export passed
through each downloaded package. The final Linux package passed three
cold retimed-keyboard trials and the ten-minute soak. Forced OpenGL
video on Debian llvmpipe and full-quality accelerated 4K on legacy
GPUs remain limitations. The Windows 11 QXL VM and RTX 4070 Ti
require external confirmation.

## Source and package provenance

| Reference | Binary revision | Linux AppImage SHA-256 | Windows ZIP SHA-256 |
| --- | --- | --- | --- |
| Qt 0.6.0 | `2ac7a1f6f5ed00416d2cc334ffa0a5cf7ec6fbe6` | `015744356feb8ce96f3810bfae7b75a8151aa5d196432a431c012b45d2949c8d` | `19cb75bbe4c0a913c932467cff5a7aca4ea00aa853784e44b2423b6f275fceb3` |
| Slint V1 | `757196c4f4fc5f36b8ac8af3cc886180dc25b220` | `877d4e23052338e91e6bcd156ee04ed9cc651885895d93cef21bbee2946f9ab5` | `d1659f49addaae84268261ed7e7b88b8d242ca1c4afd78424e5e7f1216a32d5c` |
| egui V1 | `131d21b93a1d9070afb73aceb2d5c572d3e9a0b5` | `e041c20fe8fd1ab68d4c78e40fab0c1236179cfae5c2f31870a1f65e165eb2d9` | `4abb484de865df390a2e5aaa73581460633ad5ea4b0c18a9b48c53f70a7b7015` |

The egui handoff `dd4da7a699d4bdda157976b0c0c250701aef2ea7` contains
the V1 distribution revision and has the same application, dependency and
packaging sources. V2 was branched from that remote handoff.
[Qt release](https://github.com/bugrakoc/SpoolCut/releases/tag/v0.6.0),
[egui V1 workflow](https://github.com/bugrakoc/SpoolCut/actions/runs/46897871301),
[Slint V1 workflow](https://github.com/bugrakoc/SpoolCut/actions/runs/46747866796).

The legacy host ran Fedora 45, kernel 7.3.6, KWin 6.8.3, Mesa 26.2.8,
i915 and Nouveau, an Intel i7-2630QM and 7.6 GiB RAM. The desktop was on
AC with SELinux enforcing. Software tests used isolated 1280 × 800 Xvfb
at 24-bit depth, two llvmpipe workers and a null audio output. Hardware
tests used isolated KWin Wayland, CPU decoding and a null audio output.
The V1 and local V2 egui trials used the same Debian libmpv API 2.5
media bundle. Qt and Slint ran with their own release libraries.
[Environment](prototype-v2-evidence/environment.txt),
[V1 fixture generator and manifest](prototype-evidence/fixture-manifest.json).

## Playback and graphics reliability

| Issue | Root cause and change | Evidence |
| --- | --- | --- |
| WIN-EGUI-001 source duration | The preview always read the timeline duration. A source-only view has no timeline spans. Source playback now has a separate inspected rational duration and position. EOF assigns its exact endpoint. Source keyframe seeks update that clock. | Unit test plus composed AVC/AAC, HEVC/PCM and 4K HEVC/PCM source smoke. |
| WIN-EGUI-002 black after EOF and restore | The end-file path discards the active timeline entry. The old draw path reallocated and submitted a texture on every size change, including after libmpv no longer had a frame. V2 retains and aspect-fits the last valid image for ended timelines and sources. Source-only mpv loads also keep the picture while paused. | Native render smoke checks the paused source image and both EOF paths after resizing. The hosted Windows runner sends maximize and restore for a HEVC timeline. The exact QXL sequence requires the VM. |
| Retimed joins | Clips are still loaded as separate, exact cuts. The next clip is loaded once, and the last texture survives while it loads. The existing native VFR checker samples the playhead and pictures around the join. | The measured join gap is reported with raw samples. Audio continuity at physical output remains open. |
| Windows direct Mesa entry point | The software executable could run without the launcher's renderer environment and select Mesa D3D12. Both supported entry points now restart the app-local Mesa process with `GALLIUM_DRIVER=llvmpipe` and a trusted WGL DLL path. The bin entry point retains automatic fallback and explicit system GL. | Hosted Win32 renderer checks. |
| Debian forced OpenGL video | The known llvmpipe route remains a distinct diagnostic. The auto route selects libmpv software video on llvmpipe. | The failing route remains enabled in CI and can report a failure independently of the software package validation. |

The V2 source has roughly 5,800 application-owned Rust lines, including tests
and diagnostics. The default build has 40 explicit unsafe blocks, up from 32
in V1. They are confined to the libmpv event/FFI adapter, current-context
preview code and the existing Windows console attachment. The optional
allocator adds two delegations to Rust's system allocator. The reusable
project, edit and timing modules carry forward directly.

The OpenGL and software paths use the current root GL context on the UI
thread. The renderer callback requests work through egui, and libmpv
publishes clock and EOF changes through observed properties. The UI drains
events without a per-pass vector and samples drop/A/V properties during
benchmarks. The 100 ms playback clock timer remains a bounded fallback.
Idle scheduling remains event-driven.

## Memory, texture lifetime and CPU

In V1 a 771 × 353 software preview needs an aligned 1,107,008-byte RGB0
render buffer, an 816,489-byte RGB conversion buffer, a 1,088,652-byte
Rust color image and a 1,088,652-byte texture. The image allocation and
texture store repeated on frames in the full-delta upload path. V2
still uses the aligned render buffer and equivalent texture storage. ES
3.0 and GL 3.3 can upload the borrowed source rows directly with an
opaque alpha swizzle. Subsequent frames use a subimage write. Older
contexts convert directly to the managed color image and also use a
subimage write at stable dimensions. No driver or decoder view outlives
the buffer. The visible preview and image quality remain at the same size.

Preview storage is lazy until a frame is ready. On a larger resize it
reallocates to the new viewport. A large shrink releases obsolete buffer
capacity. Clearing media releases the backing image and reuses the
registered GL name. The two renderer paths release the render context
before painter teardown. Native software staging uploads approximately
26.1 MB/s at 24 fps and 771 × 353, counting the submitted pixels.
Actual driver copies, padded row transfers, GPU memory and compositor
traffic require driver tracing.

### Linux process accounting

| V1 mapped group, one sampled process | Empty PSS | Loaded PSS | Playing PSS |
| --- | ---: | ---: | ---: |
| Editor file | 11.6 MiB | 11.8 MiB | 11.8 MiB |
| LLVM file | 41.7 MiB | 41.5 MiB | 41.5 MiB |
| Mesa and GL-related files | 10.0 MiB | 9.7 MiB | 9.7 MiB |
| libmpv and media files | 9.4 MiB | 14.3 MiB | 14.3 MiB |
| Other file mappings | 37.6 MiB | 39.2 MiB | 39.2 MiB |
| Anonymous and special mappings | 40.6 MiB | 116.9 MiB | 131.0 MiB |

These are proportional resident file mappings. Anonymous pages also
include decoder buffers, allocator arenas, graphics driver storage,
stacks and JIT data. The mapping name cannot establish the owner of those
allocations. The app uses shared immutable media metadata and bounded
edit history and load queues. The opt-in Rust allocator measures requested
bytes, while the software frame counter measures retained Rust capacity.
The precise font atlas, Mesa driver caches, compositor and GPU allocations
remain outside those measurements.

The local V2 paired profile reduced empty PSS from 151.0 to 145.6 MiB.
Loaded PSS was 229.3 to 228.3 MiB and active 244.5 to 242.6 MiB.
The drop in software CPU was much larger. Playback redraws benefit
from fewer egui passes and from removing the RGB copy, image allocation,
per-frame texture replacement and ordinary drop/A/V property queries.
A component-level attribution for CPU inside Mesa and the compositor
would require separate driver/graphics tracing.
[Linux V1 process profile](prototype-v2-evidence/v1-profile.json),
[local V2 process profile](prototype-v2-evidence/local-v2-profile.json).

### Measured Rust allocations and rendering scopes

The same 771 × 353 software viewport, nine seconds of CPU-decoded
1080p AVC/AAC and 215 submitted video frames yielded the following.
The V1 diagnostic binary adds the same counters to a disposable copy
of `131d21b` and sets its client to 1065 × 631. The V2 binary uses
the optional `allocation-profile` feature. Neither is a distribution
binary. V1's diagnostic polls every 25 ms throughout playback, while V2
uses the ordinary callback path and a benchmark deadline.

| Metric | V1 diagnostic | V2 diagnostic |
| --- | ---: | ---: |
| Rust allocations | 158,742 | 110,057 |
| Rust requested allocation bytes | 356,022,105 | 84,068,333 |
| Live bytes at end of playback | 7,441,719 | 3,998,474 |
| Peak live Rust bytes in the interval | 7,617,377 | 4,171,672 |
| Software staging capacity | 1,107,008 bytes plus 816,489 RGB bytes | 1,107,008 bytes |
| New software color images at stable size | 215, from the V1 code path and observed render count | 0 |
| Texture store allocations at stable size | 215, from the V1 full-image path | 0 |

V2 logged 216 egui passes and 863 attempted repaint requests in the
interval. The requests include app, eframe and libmpv activity. The
aggregate eframe CPU-side scope was 1.887 s, including egui and
composition calls and excluding buffer swap. The libmpv software
scope took 0.740 s, or 3.44 ms per submitted frame. The native upload
scope took 0.071 s, or 0.33 ms per frame, and submitted 234.1 MB.
The timing also includes the relevant GL calls on the UI thread.
Mesa's other threads and GPU or compositor work are outside this
scope. A disposable build of the corrected revision measured the timeline
widget directly. Across 216 calls, its scope accounted for 9,936
allocations, 563,112 allocated bytes, and 25.1 ms of wall time, or
0.12 ms per pass. This scope includes the widget's painting work
and can include concurrent Rust allocations. Spans persist across
passes, and the widget paints visible entries and cut markers.
Caching the widget's display list would add invalidation complexity
for a small measured cost in this fixture.

The profiler recorded a 16,384 × 32 managed font atlas, or 2 MiB of
texels. The renderer's atlas allocation is separate from Rust storage.
A 1065 × 631 RGBA8 GUI color surface requires about 2.69 MB per
buffer. The swapchain buffer count and driver staging memory were
outside the probe. [UI and atlas profile](prototype-v2-evidence/ui-profile.txt).
[V1 allocator trace](prototype-v2-evidence/allocator-v1.txt),
[V2 allocator trace](prototype-v2-evidence/allocator-v2.txt).

## Startup and first picture

Native graphics initialization precedes libmpv loading. That ordering
also keeps media loading out of a failed system-GL attempt on Windows.
An alternating five-plus-five startup experiment put the first UI pass
at a median of 319 ms with serial loading and 337 ms with concurrent
loading. The concurrent loader was removed after the measured regression.
Each launch reruns renderer selection.

V2 logs eframe graphics readiness, libmpv library loading and client
and renderer initialization. Serial warm samples took 146–178 ms for
graphics, 122–132 ms for library loading and 14–15 ms to initialize the
client and software renderer. The 1080p AVC/AAC probe worker took 384–805 ms in separate
diagnostic runs on this host. The first UI pass is an internal marker.
The X11 comparison measures window mapping and a visible pattern
externally. [Alternating startup samples](prototype-v2-evidence/startup-ab.txt).

The initial-load correction described below removed a first-picture
regression found in the package trial. In the final matched packages,
repeat window mapping was essentially unchanged and the five-run
first-picture medians were 801 ms and 806 ms for V1 and V2. The
Windows hosted startup log begins inside each editor process.
It cannot estimate the full QXL launcher's wall time.
[Final V1 startup and playback samples](prototype-v2-evidence/final-v1-profile.json),
[Final V2 startup and playback samples](prototype-v2-evidence/final-v2-profile.json).

## Effective libmpv options and accelerated 4K

| Area | Qt 0.6.0 | egui V1 and V2 default | Diagnostic experiment |
| --- | --- | --- | --- |
| Decode | CPU, `hwdec=no` | CPU, `hwdec=no` | CPU |
| Profile and scaling | `fast`, bilinear scale and downscale, correction and linear downscale disabled | Lanczos scale, Hermite downscale, correction, linear downscale and sigmoid upscaling enabled | V2 `fast` profile only |
| Chroma / interpolation / debanding | Profile chroma defaults, interpolation and debanding off in the tested options | App leaves these at libmpv defaults | Same `fast` profile as Qt |
| Color | Automatic target color and dithering depth, dynamic HDR peak calculation disabled | Automatic target color, dithering depth and peak calculation | `fast` color settings |
| Timing | Audio sync, normal offset, nonblocking render | Audio sync, `video-timing-offset=0`, nonblocking render | V2 timing retained |
| Output target | Qt widget FBO | RGBA8 native texture on an offscreen FBO | Same egui FBO |

The application performs no normal OpenGL readback, per-frame FBO
reallocation or explicit `glFinish`. GL state queries and libmpv
render timing are included in the CPU scope. Hardware GPU execution
and actual flip timing are outside those timings.

| Nine-second HEVC trials | Qt 0.6.0 prior | Released egui V1 repeat | V2 default | V2 diagnostic `fast` |
| --- | ---: | ---: | ---: | ---: |
| Intel HD 3000 4K | 0 | 108–109 | 113–114 | 2 |
| GT 540M Nouveau 4K | 0 | 150–151 | 153 | 2 |
| Intel HD 3000 1080p | — | 0 | 1 | 1 |
| GT 540M Nouveau 1080p | — | 32–33 | 34 | 1 |

These are libmpv presentation-drop counters. Decoder drops were zero.
The released egui V1 opened at 806 × 397 on Wayland, while V2 and its
own profile comparison used 771 × 353. The Qt values reference the
earlier trials. The two V2 settings kept viewport and decoding fixed.
The profile changes explain much of the configuration gap. Applying
the whole profile would change image processing and was left outside
ordinary playback. Separate X11 picture samples test visible progression.
[Raw accelerated trials](prototype-v2-evidence/legacy-gpu-trials.txt),
[Qt option values](prototype-v2-evidence/mpv-qt.json),
[egui option values](prototype-v2-evidence/mpv-egui.json),
[egui fast option values](prototype-v2-evidence/mpv-egui-fast.json),
[Qt pinned adapter](https://github.com/bugrakoc/SpoolCut/blob/2ac7a1f6f5ed00416d2cc334ffa0a5cf7ec6fbe6/cpp/desktop/preview.cpp),
[libmpv `fast` profile](https://github.com/mpv-player/mpv/blob/v0.40.0/etc/builtin.conf),
[libmpv render ABI](https://github.com/mpv-player/mpv/blob/v0.40.0/include/mpv/render.h).

## Windows package and source compliance

In V1 `opengl32.dll` was traversed as an MSYS2 dependency of the standard
route. The packager later removed the DLL itself but kept its transitive
software dependencies in `bin`. V2 resolves that DLL against System32
during traversal. App-local Mesa remains complete under `software`.
The same compatible MSYS2 source and package license checks are retained.

| V1 duplicated component | Bytes per copy | ZIP bytes per copy |
| --- | ---: | ---: |
| LLVM 23 | 152,428,617 | 45,170,485 |
| Gallium WGL | 23,634,738 | 6,270,715 |
| Editor executable | 9,325,568 | 3,838,860 |

The second editor remains necessary with the selected glutin WGL
integration and Windows app-directory DLL resolution. Replacing glutin's
static WGL imports, materializing the executable at launch or using ZIP
links adds maintenance and relocation risks for a much smaller saving.
The primary ZIP uses the existing compression and complete fallback.
Stripping or deleting individual runtime dependencies lacked an
equivalent tested and redistributable closure.

A minimal llvmpipe-only build can restrict the Mesa Gallium drivers
and LLVM targets. It still needs LLVM JIT support and a maintained
native toolchain and signed corresponding-source recipe. Softpipe
uses a shader interpreter. The isolated Fedora Xvfb trial returned
`GLXBadFBConfig` during startup, before media playback. It supplied no
CPU or package measurements and was not selected. D3D12 requires a compatible driver and the QXL validation
observed failure. Keeping the existing universal package avoids a
second variant and preserves offline startup.
[Mesa llvmpipe build documentation](https://docs.mesa3d.org/drivers/llvmpipe.html),
[Mesa driver classes](https://docs.mesa3d.org/systems.html).

## Optimization ledger

| Problem and evidence | Correction | Before and after | Correctness and maintenance | Commit |
| --- | --- | --- | --- | --- |
| Software frames traversed an RGB buffer and a new egui image before full texture storage replacement. | Upload aligned RGB0 rows directly to a stable native texture. Use the opaque alpha swizzle and subimage upload at the same size. | At 771 × 353, 215 V1 image allocations and full storage writes became zero at stable size. Across the workload Rust requested allocation bytes fell from 356 to 84 MB. | The borrowed input stays live until the GL call returns. Older contexts retain managed subimage upload. Window resize and EOF smoke inspect displayed pixels. | `7fa6a64` |
| Immediate callbacks asked egui for a settling pass after each video notification. Ordinary passes polled three diagnostic properties. | Request a single pass and observe clock and EOF with libmpv. Sample diagnostic counters only during benchmarks. | The final packaged short comparison reduced CPU from 202.1% to 196.3%. V2 diagnostic playback produced 216 UI passes in 9.0 seconds. | The callback continues to wake an idle editor for new frames. Video cadence, accessibility and the clock fallback remain. The CPU result includes the upload changes. | `7fa6a64` |
| Empty or ended preview draws could allocate storage and replace a valid image. The source label used the timeline clock. | Lazily create targets, preserve final images, release backing storage when media is cleared and use independent source timing. | Empty PSS fell by 14.3 MiB in the final paired package test. The native smoke now observes exact four- and twelve-second source endpoints, paused images and resized EOF images. | Preview timing is independent of project timing. The app retains the bounded final texture at EOF. | `7fa6a64` |
| The system GL package traversal copied a software-only LLVM and Gallium closure a second time. | Treat Windows system OpenGL as a terminal PE dependency in the hardware directory. | V1 used 192.1 MB compressed. The final ZIP uses 139.9 MB with the Mesa closure present. | The software directory retains a complete dependency closure. The production packager defaults use the existing import policy. | `8d57513` |
| Direct software launches could inherit Mesa D3D12 selection on QXL. | Route direct and explicit software starts through the same controlled llvmpipe environment and give system GL its own failure diagnostic. | Earlier QXL direct launch returned `0x80070057`. Hosted Windows V2 tested the direct route with D3D12 in the parent environment. | App-local only. The hardware route still selects system GL and can fail independently. | `8d57513`, `7fa6a64`, `f28c34d` |
| Legacy accelerated 4K drops were similar in both Rust prototypes. | Diagnose Qt's `fast` profile at the same V2 viewport. | 113–114 to two on Intel and 153 to two on Nouveau. Decoder drops were zero. | The default profile remains in editor playback. The diagnostic uses an explicit benchmark opt-in because it changes image processing. | `7fa6a64` |
| Parallel library loading could contend with native graphics initialization. | Compare five serial and five overlapping runs and retain serial startup. | 337 ms overlapping versus 319 ms serial median to the first UI pass. | Keeps renderer selection and library lifetime on the initialization thread. Failed system GL does not load media first. | `f28c34d` |
| Initial loading waited for playback readiness before permitting preview rendering. The package trial showed late first pictures and retimed keyboard starts. | Give libmpv a target as soon as there is a source to render. Show frames once valid and hold the previous image at joins and EOF. | Isolated first-picture median fell from 1,004 ms to 805 ms. All three cold final-package keyboard trials passed. | Allocates only with active media. One state test covers priming, join retention and EOF. | `30a533c` |

## Dependencies and build performance

The locked graph still contains 404 package entries. Cargo resolves 244
Linux and 149 MSVC normal/build entries including the editor, and the
packager inventories third-party crates separately. Glow, Wayland,
X11, AccessKit, clipboard, bundled fonts, persistence and native dialogs
remain enabled. The runtime graph resolves no WGPU renderer. Lint and
tests cover the software-video-only feature configuration as well.
Release optimization remains at level 2. The Rust allocation instrumentation
is opt-in and no dependency was added for it.

| Two-job build, seconds | Qt 0.6.0 prior | Slint V1 prior | egui V1 prior | egui V2 |
| --- | ---: | ---: | ---: | ---: |
| Clean | 89.15 | 624.94 | 479.51 | 458.22 |
| No change, median of five | 0.03 | 0.64 | 0.34 | 0.33 |
| Preview change | 7.66 | 23.45 | 8.40 | 8.45 |
| Same Fit label change | 15.55 | 24.89 | 8.11 | 8.41 |

The V2 trial used the existing protocol, a fresh target in a disposable
source snapshot and a warm package cache. The release profile and crate
features stayed the same. The small timing differences are consistent
with preserved incremental performance and normal run-to-run variation.
[V1 build comparison](prototype-evidence/build-comparison.json),
[V2 build comparison](prototype-v2-evidence/build-comparison.json).

### Fit/Restore Zoom exercise

The exercise used a disposable snapshot at `7fa6a64`. It added 55 lines
and replaced three across `edit.rs`, `timeline.rs` and `app.rs`.
The model stores zoom and scroll together, preserves the current client
width and clamps restored scroll after edits. The egui code switches
the caption and maintains keyboard focus on the same button. Manual
zoom and project opening reset the saved view.

The focused model test built and passed in 6.88 seconds. The first
release rebuild took 16.62 seconds. The native pointer test fitted the
ruler, but Return initially lacked button focus. The focus correction
rebuilt in 9.13 seconds and Return restored the previous sampled ruler
geometry exactly. The initial attempt to share a Cargo target also
reused a binary whose timestamps predated the experiment. Reflinking
the warm target and forcing recompilation of the three changed sources
produced the verified test run. The exercise finished within the
45-minute active-work timebox with no maintainer input. The V2
distribution excludes it.
[Change inventory](prototype-v2-evidence/fit-restore-changes.json),
[Model test and builds](prototype-v2-evidence/fit-restore-build.txt),
[Native pointer and keyboard result](prototype-v2-evidence/fit-restore-native.jsonl).

## Windows 11 VM reference and external confirmation

These are the maintainer's V1 QXL observations. The Windows raw
comparison files were absent from the approved local workspaces.
Working set and private commit have Windows accounting semantics.

| Maintainer's V1 VM reference | Qt 0.6.0 | Slint V1 | egui V1 |
| --- | ---: | ---: | ---: |
| Warm startup, default | 140.1 ms | 127.1 ms | 310.8 ms |
| First valid picture, default | 605.8 ms | 430.2 ms | 638.5 ms |
| Warm startup, explicit software | 137.2 ms | 130.9 ms | 282.0 ms |
| First valid picture, explicit software | 627.5 ms | 435.0 ms | 628.8 ms |
| Loaded idle working set, default | 111.4 MiB | 98.2 MiB | 166.7 MiB |
| Loaded idle private commit, default | 113.6 MiB | 79.6 MiB | 139.3 MiB |

The explicit-software egui V1 first picture was within 1.3 ms of Qt in
that run. The native playback resource comparison was blocked.
The application's diagnostic CPU figures and the 12 fps visible capture
are useful reference signals with different sample rates and accounting.

On the Windows 11 QXL VM, repeat warm startup and first-picture timers
for both shipped entry points, verify automatic fallback with system GL
unavailable, measure working set and private commit over repeated edits
and playback, and repeat maximize → 4K HEVC EOF → restore with frame
capture. The hosted Windows Server 2025 results cover the shipped Win32
software renderer and fixed lifecycle. Explorer, physical audio and
the exact QXL driver remain external checks.

The maintainer observed smoother interaction and preferred the egui
interface on RTX 4070 Ti. Repeat normal Wayland playback, resize,
panel dragging, 4K counters and prolonged untouched playback there.
The full-quality OpenGL path remains the default when supported.
The accessibility features remain enabled. The isolated Fedora
AT-SPI service returned a permission error, so manual assistive
technology coverage is still needed.

## Final V2 distribution

The distribution candidate is `30a533c117df8c79de4cc83aa05edf9514bda904`.
It reports version 0.2.0. Both jobs passed in the
[distribution workflow](https://github.com/bugrakoc/SpoolCut/actions/runs/47199069952).
The [portable export verification workflow](https://github.com/bugrakoc/SpoolCut/actions/runs/47201096207)
downloaded that Windows ZIP and verified 96 copied packets and decoded
frames, the four-second duration, destination no-clobber and unchanged
source fixture hashes.

| Final artifact | Bytes | SHA-256 |
| --- | ---: | --- |
| Linux AppImage | 99,412,472 | `70bbc8a824add1d2410a7bf07ea1f41667fb8b5760936becd1dfd2a6f99f13c4` |
| Windows ZIP | 139,945,613 | `e7adec6febce4c2506f1790df72188c37e90ad2719fda15f38c250c165d0cd8e` |
| Linux corresponding source | 764,877,310 | `87c3b5147be31d506ce7a1afaab95484c99423160cec7cfe6d3eab5c9c73c2e3` |
| Windows corresponding source | 1,725,882,318 | `1b694cbc6ab10495786a788515926d243251b0b2a83db21c5bc81d2df993b1bf` |

The Windows ZIP shrank by 27.2%, and its extracted payload shrank by
30.8%, from 578,423,542 to 400,348,088 bytes. The software directory
occupies 194.5 MB extracted and 59.2 MB of compressed file data.
LLVM and Gallium account for 176.1 MB extracted and 51.4 MB compressed.
The ZIP contains 156 DLLs, 119 MSYS2 inventory entries and 148 Rust
dependency entries. The AppImage contains 214 runtime library files,
198 Debian package entries and 243 Rust entries. Corresponding
source and binary inventories match on both platforms. The AppImage
retains the glibc 2.39 symbol floor. Its media
closure uses system display libraries and the Vulkan loader where
linked. Both tested editor routes operate without a Vulkan-capable GPU.
[Windows ZIP audit](prototype-v2-evidence/final-windows-package.json),
[Linux checksums](prototype-v2-evidence/final-linux-artifacts.txt),
[Windows checksums](prototype-v2-evidence/final-windows-artifacts.txt).

Local files are under
`prototypes/egui/dist/v2/30a533c117df8c79de4cc83aa05edf9514bda904/`.
The platform directories contain the binaries and checksums. Each
`sources/` directory contains its corresponding source archive and
checksum. All four downloaded digests matched. The binary and source
archives identify the candidate through their embedded
`source-revision.txt`. The source archives contain the build guidance,
vendored Cargo input and target-specific license and native inventories.
Rust offline metadata resolution ran in packaging. A separate full
rebuild of the upstream native dependency sources was outside local
validation. The repository publishes the report and its exact commit on
[prototype/rust-egui-v2](https://github.com/bugrakoc/SpoolCut/tree/prototype/rust-egui-v2).

- [Linux AppImage and verification logs](https://github.com/bugrakoc/SpoolCut/actions/runs/47199069952/artifacts/15771222518)
- [Linux corresponding source](https://github.com/bugrakoc/SpoolCut/actions/runs/47199069952/artifacts/15770963360)
- [Windows ZIP and verification logs](https://github.com/bugrakoc/SpoolCut/actions/runs/47199069952/artifacts/15771932166)
- [Windows corresponding source](https://github.com/bugrakoc/SpoolCut/actions/runs/47199069952/artifacts/15771987066)
- [Windows packaged export verification](https://github.com/bugrakoc/SpoolCut/actions/runs/47201096207/artifacts/15773096651)

Hosted Windows ran the Unicode-relocated archive with a system-only
PATH. Automatic startup detected insufficient system OpenGL and
restarted with app-local llvmpipe and libmpv software video. The direct
software route selected llvmpipe with D3D12 in the parent environment.
Forced system OpenGL identified the capability failure and suggested
the software flag. The smoke verified source durations, paused resizes
and HEVC timeline maximize/restore after EOF. Linux forced OpenGL video
on Debian llvmpipe failed its independent diagnostic. The required
relocated software route passed.
[Windows renderer log](prototype-v2-evidence/final-hosted-windows-renderers.txt),
[Windows export log](prototype-v2-evidence/final-windows-export.json),
[Linux software checks](prototype-v2-evidence/final-hosted-linux-software.txt),
[Debian forced-OpenGL failure](prototype-v2-evidence/final-hosted-linux-forced-opengl.txt).

## Initial-load correction

The earlier package trial at `f28c34d` passed hosted checks and showed
a reproducible local X11 keyboard regression.
In a fresh display session the first 550 ms wall-clock sample could
show only 264–330 ms of timeline progress. Alternating tests with V1
passed its 200 ms startup-lag limit. The same V2 binary could pass
when capture sampled pictures continuously or when a display session
had already been exercised. The Qt, native export and retimed
within-clip checks stayed valid.

Reverting only the callback request interval, restoring synchronous
clock polling and using the managed texture path each reproduced the
lag. Allowing libmpv to draw during the initial load recovered both
cold keyboard trials and reduced the median first-picture measurement
from 1,004 to 805 ms in the isolated configuration test. Starting
with a preallocated empty preview produced 803 ms. That extra empty
allocation was unnecessary.

Commit `30a533c` primes the render target once there is an active media
load. The UI still waits for a valid frame before displaying the
picture. If a previous valid picture is held at a clip join, it is
retained until the successor is loaded. The EOF and empty-window
guards remain in place. Three cold native keyboard runs of the
corrected local build all passed. Their first samples reached
463–500 ms on the timeline, and the last samples lagged wall time by
90–124 ms. The local corrected build recorded a median first picture
of 806 ms over five launches, including the first uncontrolled-cache
sample. The downloaded final package passed all three repeated cold keyboard
trials. [Final keyboard samples](prototype-v2-evidence/final-local-keyboard.jsonl).

[Cold native A/B](prototype-v2-evidence/keyboard-cold-ab.txt),
[Sampled onset trace](prototype-v2-evidence/keyboard-onset.jsonl),
[Initial-load priming trials](prototype-v2-evidence/keyboard-priming-ab.txt),
[Stock trial timing](prototype-v2-evidence/priming-stock.json),
[Media-only timing](prototype-v2-evidence/priming-early.json).

With the corrected source revision, the nine-second local software
tests reported zero presentation and decoder drops for both 1080p
and 4K HEVC. Intel hardware OpenGL reported zero and 112 presentation
drops. Nouveau reported 15 and 151. The hardware tests reported
zero decoder drops. They are consistent with the earlier finding
that full-quality legacy 4K requires further rendering work.

An isolated 4K comparison changed only `video-timing-offset` from
zero to Qt's 50 ms. It gave 115 versus 113 drops on Intel and 151
versus 151 on Nouveau. The isolated timing change had little effect
compared with the 4K `fast` profile. V2 retains the existing timing
offset and the full-quality defaults.
[Corrected renderer counters](prototype-v2-evidence/primed-renderer-counters.txt),
[Single-option timing trials](prototype-v2-evidence/qt-timing-isolation.txt).

## Regression coverage

| Area | Evidence |
| --- | --- |
| Rational and integer source timing, stable clip instances, transactions, split/trim, repeated sources, undo/redo, zoom anchoring, hit testing and project JSON | Sixteen Rust tests passed with default and software-video-only features. Formatting, strict Clippy and the release build passed. [Local validation](prototype-v2-evidence/primed-local-validation.txt) |
| Production oracle | All 16 tests passed in the disposable Qt build. The fixture differential probes CFR, VFR, shortened-tail handling and media eligibility against the released Qt CLI. [Qt oracle](prototype-v2-evidence/qt-oracle.txt), [final-package differential](prototype-v2-evidence/final-oracle-fixtures.txt) |
| Verified lossless export | The relocated Linux AppImage verified 96 copied packets and decoded frames for the four-second example. The suite also verifies codec configuration, source preservation, cancellation, cleanup and destination no-clobber. [Hosted Linux packaged export](prototype-v2-evidence/final-hosted-linux-export.json) |
| Source duration and final picture | The corrected local build exercised AVC/AAC and HEVC/PCM source duration, exact EOF, paused resize and timeline EOF restoration. It also exercised the 12-second 4K HEVC/PCM source. Hosted tests use shorter portable fixtures. [Local software smoke](prototype-v2-evidence/primed-local-smoke.txt), [hosted Linux](prototype-v2-evidence/final-hosted-linux-software.txt) |
| Real packaged input, missing media and relink | The final relocated AppImage passed the KDE portal round trip, save copy, repeated-instance trim, missing-media relink, and external Dolphin Unicode filename drop. [Portal and trim](prototype-v2-evidence/final-portal.jsonl), [Dolphin](prototype-v2-evidence/final-dolphin.txt) |
| Renderer routes and fallback | The final AppImage passed FUSE startup, injected EGL failure recovery, and native Intel Wayland with CPU video and hardware GL GUI. Forced Debian llvmpipe OpenGL video still fails the AVC composed-palette check. [Linux local routes](prototype-v2-evidence/final-linux-native-renderers.txt), [Debian failure](prototype-v2-evidence/final-hosted-linux-forced-opengl.txt) |
| Idle wakeups and retained resources | The matched software run showed no CPU ticks at median in empty and loaded idle. Retained textures survive pause and EOF. The resize/seek burst checks monitor valid pixels and restart counts, and the memory sampler measures idle, playing and post-pause PSS. |

The production-compatible retimed VFR keyboard test samples the painted
playhead and visible picture at five wall times. It can detect a stalled
join or incorrect within-clip rate in the sampled ranges. It does not
measure audio on a physical device. The painted playhead at the end of the corrected
local trials was about 0.09–0.12 seconds behind wall time. The wider
rendering and null-audio configuration should be retained when repeating
those measurements.

Use [the V2 reproduction commands](prototype-v2-evidence/README.md) for
package builds, fixture verification, graphics modes, external X11
timing and Rust allocation profiling. The native packages and matching
source have separate checksums and license inventories.

## Final controlled benchmarks

### Matched software playback

This comparison used the released and final AppImages, extracted to
avoid FUSE startup overhead. Both egui versions ran in the same
Xvfb session at 1065 × 631, with the same 1080p AVC/AAC fixture
and a 628 × 340 sampled colored region. It used CPU decoding, null
audio and two llvmpipe workers. Each version had five window and
media starts and two 12-second playback trials. The sampler reports
process-tree RSS and PSS.

| Metric | egui V1 | egui V2 |
| --- | ---: | ---: |
| First window observed, caches uncontrolled | 1,429 ms | 777 ms |
| Repeat window mapping, median after first observation | 278.9 ms | 277.8 ms |
| First sampled picture, median of five imports | 801.0 ms | 806.5 ms |
| Empty idle CPU / PSS | 0% / 151.0 MiB | 0% / 136.7 MiB |
| Loaded idle CPU / PSS | 0% / 230.9 MiB | 0% / 229.5 MiB |
| Playback CPU, one-core normalization | 202.1% | 196.3% |
| Playback PSS / peak sampled RSS | 245.7 / 268.0 MiB | 243.6 / 265.6 MiB |
| Post-pause CPU / PSS | 0.5% / 245.8 MiB | 0% / 243.8 MiB |

The exact A/B shows a 2.8% reduction in playback CPU and a 9.5%
reduction in empty idle PSS. Loaded and playing proportional memory
improved by less than 1%. The final package showed a smaller gain than the initial 28.5% local result. Host load and renderer
behavior differed across sessions. The first unconstrained window
sample is included as an observation with uncontrolled caches. The
repeat window and first-picture metrics remained close. The software
CPU, loaded memory and startup targets were above the observed gains.
[Final V1 raw samples](prototype-v2-evidence/final-v1-profile.json),
[Final V2 raw samples](prototype-v2-evidence/final-v2-profile.json).

The cross-framework 20-second trial below ran Qt 0.6.0, verified Slint
V2 `f4e1a341c4a2542684d3d79f1480669d345dfe39` and egui V2 in that
order. The Slint V1 and egui V1 columns show the preceding P0 results
from the same hardware in a separate session. The per-framework client
sizes were calibrated against earlier renderer measurements. Sampled
picture bounds still differ across frameworks. Media bundles and
software GUI implementations also differ. The A/B above is the
strongest match for isolating the egui change.

| Metric | Qt 0.6.0 | Slint V1 P0 | Slint V2 | egui V1 P0 | egui V2 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Repeat window mapping | 254 ms | 262 ms | 256 ms | 287 ms | 279 ms |
| First sampled picture, one trial | 1,079 ms | 752 ms | 840 ms | 1,266 ms | 880 ms |
| Loaded idle PSS | 172.5 MiB | 157.7 MiB | 158.4 MiB | 232.4 MiB | 233.8 MiB |
| Playback CPU, one-core normalization | 144.5% | 91.4% | 139.0% | 194.8% | 198.2% |
| Playback PSS | 193.5 MiB | 172.4 MiB | 172.7 MiB | 248.0 MiB | 247.5 MiB |
| Peak sampled playback RSS | 198.4 MiB | 177.1 MiB | 177.1 MiB | 267.9 MiB | 265.8 MiB |

[P0 raw comparison](prototype-v2-evidence/p0-baseline-measurements.csv),
[Final raw comparison](prototype-v2-evidence/final-paired-measurements.csv),
[Final matched conditions](prototype-v2-evidence/final-paired-conditions.json),
[Reference artifact and fixture checksums](prototype-v2-evidence/reference-checksums.txt).

### Native interaction and retimed playback

| External X11 timing | Qt 0.6.0 | Slint V1 | egui V1 | egui V2 |
| --- | ---: | ---: | ---: | ---: |
| Verified seek, median of five | 50.8 ms | 43.8 ms | 87.2 ms prior | 81.3 ms |
| Ctrl+wheel zoom, median of five | 37.9 ms | 41.0 ms | 49.1 ms prior | 50.9 ms |
| Resize to changed visible patch, median of ten | — | — | 71.2 ms | 70.1 ms |
| Trim release to changed timeline, median of five | — | — | 69.4 ms | 59.9 ms |

The trim test measures the redraw after pointer release, the point
where the editor commits the cut. The KDE portal
test independently verifies exact output cuts for both instances.
The trim and resize observations include input and X11 polling.
The V1 trim and resize trials ran in a separate session with the
same fixture, window geometry and capture script.

The final retimed test passed three fresh X11 sessions from the
downloaded AppImage. First playhead samples reached 463–500 ms and
final samples trailed their wall-time targets by 91–124 ms. The
earlier packaged V1 reference ended about 322 ms behind. Both
completed the synthetic join. Physical audio continuity and exact
flip timestamps stay open. On a separate final 20-second untouched
AVC playback sample, 239 of 240 picture observations changed.
The longest interval between changed samples was 88 ms, below
the 500 ms freeze threshold. Sampling at about 12 Hz cannot establish
each presented frame's identity.
[Seek and zoom samples](prototype-v2-evidence/final-seek.json),
[V1 interactions](prototype-v2-evidence/v1-interaction.json),
[V2 interactions](prototype-v2-evidence/final-interaction.json),
[Retimed samples](prototype-v2-evidence/final-local-keyboard.jsonl),
[Visible AVC progression](prototype-v2-evidence/final-visible-playback.json).

### Ten-minute shared-project soak and resource retention

The final downloaded AppImage played the same 650-second synthetic
project for 600 seconds. Each of the 571 playback samples showed a
changed picture. The Qt, Slint V1 and egui V1 reference rows come from
the earlier comparison. A background Windows source artifact transfer
and verification overlapped part of the final soak. The follow-up
short A/B ran after it finished.

| Ten-minute shared project | Qt 0.6.0 prior | Slint V1 prior | egui V1 prior | egui V2 |
| --- | ---: | ---: | ---: | ---: |
| Median CPU, one-core normalization | 104.6% | 104.8% | 194.1% | 200.4% |
| Median PSS | 258.9 MiB | 224.6 MiB | 298.1 MiB | 312.3 MiB |
| Peak sampled RSS | 269.9 MiB | 240.7 MiB | 353.1 MiB | 352.3 MiB |
| Changed playback samples | 574/574 | 575/575 | 577/577 | 571/571 |

V2 median PSS increased across successive clips, from about 254.5
MiB in minute one to 324.9 MiB in minute ten. It was 326.0 MiB after
pause. V1 also stepped up across joins, from about 239.2 to 318.3 MiB.
Part of the difference reflected sharing. Minute-one median RSS was
273.9 MiB in V1 and 273.1 MiB in V2. The cross-session PSS increase
and the CPU increase in the soak remain unresolved. The available
mapping breakdown cannot assign anonymous growth to a specific library.

In the separate edit burst, five resize-and-restore cycles added
about 0.4 MiB of PSS in V2 and 2.5 MiB in V1. Repeated trim/undo
raised V2 from 164.8 to 226.2 MiB and V1 from 179.8 to 241.4 MiB.
The last two V2 snapshots were equal. This series establishes
retained process memory after reloads. More repetitions and native
allocation tracing are needed to distinguish decoder buffering,
allocator arenas and a leak.
[V1 soak samples](prototype-evidence/shared-soak.csv),
[V2 soak samples](prototype-v2-evidence/final-soak.csv),
[V2 soak summary](prototype-v2-evidence/final-soak-summary.json),
[Background transfer times](prototype-v2-evidence/final-soak-timing.txt).

## Migration assessment

egui remains a viable candidate for the framework comparison. The
prototype delivered stable source transport and verified stream-copy
export, a much smaller Windows compatibility package, and substantially
less Rust allocation churn. The matched data show modest gains in
short software playback and empty idle memory. Warm startup stayed
close to V1, and the extended playback results leave resource usage
open. The mapped LLVM and Mesa footprint and the whole-window glow
composition are costs of the selected software route. The anonymous
memory growth and the CPU split between the decoder, renderer workers
and compositor remain partly unexplained.

The renderer decision still depends on the full-quality 4K gap and
external QXL and RTX validation. The profile experiment makes libmpv
rendering choices the clearest source of the legacy 4K difference.
V2 keeps the chosen image settings, native desktop interaction and
accessibility controls. The distribution is an evaluation prototype.
