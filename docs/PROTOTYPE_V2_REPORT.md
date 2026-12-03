# SpoolCut Rust + Slint prototype V2

## Executive summary

V2 fixes the source-only EOF display and System Information layout,
adds a bounded retry for pending OpenGL frames, and selects software video
automatically when Mesa reports llvmpipe. Software rendering remains
available independently for both the GUI and the video. The exact editing
model and verified stream-copy export remain in use.

The local export reproduced all 96 compressed packets and decoded frames
for the four-second demonstration. The packaged regression also checks
source hashes and destination preservation. AVC/AAC and HEVC/PCM reached
their exact source-only endpoints in software smoke, including paused resize.

The accelerated 4K gap largely follows libmpv rendering settings. Matching
Qt's `fast` profile in a separate build cut Intel drops from 109–111 to
10–12 and Nouveau drops from 140 to 2. The profile also changes scaling
and other image-processing settings. V2 uses the existing quality settings.
Forced OpenGL video still has a reproducible llvmpipe failure. Native
Windows 11 and RTX 4070 Ti validation require the external machines.

## Baselines and environment

| Candidate | Distribution revision | Linux AppImage SHA-256 | Windows ZIP SHA-256 |
| --- | --- | --- | --- |
| Qt 0.6.0 | `2ac7a1f6f5ed00416d2cc334ffa0a5cf7ec6fbe6` | `015744356feb8ce96f3810bfae7b75a8151aa5d196432a431c012b45d2949c8d` | `19cb75bbe4c0a913c932467cff5a7aca4ea00aa853784e44b2423b6f275fceb3` |
| Slint V1 | `757196c4f4fc5f36b8ac8af3cc886180dc25b220` | `877d4e23052338e91e6bcd156ee04ed9cc651885895d93cef21bbee2946f9ab5` | `d1659f49addaae84268261ed7e7b88b8d242ca1c4afd78424e5e7f1216a32d5c` |
| egui V1 | `131d21b93a1d9070afb73aceb2d5c572d3e9a0b5` | `e041c20fe8fd1ab68d4c78e40fab0c1236179cfae5c2f31870a1f65e165eb2d9` | `4abb484de865df390a2e5aaa73581460633ad5ea4b0c18a9b48c53f70a7b7015` |

The V1 handoff is `1c2760db5d2c1603ba081c551dedf142f320951c`.
The application and workflow sources at that handoff match the V1 binary
candidate. The local package hashes match the handoff records. The
[Slint V1 workflow](https://github.com/bugrakoc/SpoolCut/actions/runs/46747866796)
and [egui V1 workflow](https://github.com/bugrakoc/SpoolCut/actions/runs/46897871301)
succeeded at their distribution revisions. The original corresponding
sources and inventories are recorded with the
[V1 package hashes](prototype-evidence/verified-package-checksums.json).

Fedora 45 ran on an Intel i7-2630QM with eight logical CPUs, 7.6 GiB
reported RAM, and a SATA SSD. The machine was on AC with SELinux enforcing.
KWin 6.8.3 used native Wayland. The laptop has Intel HD 3000 with i915 and
GT 540M with Nouveau. The V1 package and local V2 tests used Debian FFmpeg
7.1.5 and libmpv API 2.5. The V1 trials logged a 771 × 353 preview, CPU
decoding and null audio. Separate isolated KWin Wayland and Xvfb X11
sessions were used for renderer and native-interaction checks. The three
Windows comparison files were absent in the approved workspaces.
[Environment inventory](prototype-v2-evidence/environment.txt),
[package identities](prototype-v2-evidence/baseline-identities.txt),
[fixture hashes](prototype-v2-evidence/fixture-sha256.txt).

## Architecture and defect investigation

| Issue | Finding | Correction and confidence |
| --- | --- | --- |
| WIN-SLINT-001 | EOF cleared the active libmpv entry, and the source duration label depended on that entry. The source branch also lacked an exact endpoint assignment. | Source metadata supplies the duration. Source-only loads retain the last decoded frame and EOF sets the exact endpoint from the inspected source clock. Timeline clips continue their ordinary end-file transition. Both codecs passed on Linux. |
| WIN-SLINT-002 | The Close control used free positioning with a minimum width. Parent layout could extend its hit region beyond the panel. | A bounded footer lays out the selectable diagnostics and Close button. The text remains scrollable and Tab switches between text and Close. Escape dismisses the panel. Native smoke reached the Close hit target at 100% and 150% scale. |
| Untouched video and resize-only refresh | One instrumented physical Wayland V1 trial submitted 43 preview redraw requests during nine wall-clock seconds while the position reached 7.708 s. FemtoVG entered no render-notifier phases in that window. | Redraw requests are coalesced, and an unconsumed OpenGL update can be retried at the Winit boundary every 125 ms while visible. This addresses a missed repaint request. The trace cannot identify why Winit supplied no redraw, and the RTX failure remains pending. |
| Forced OpenGL on Mesa llvmpipe | Both V1 and V2 repeatedly failed the existing forced OpenGL smoke on Fedora Mesa 26.2.8. The failures included no playback restart after a seek/resize burst and incorrect or absent preview pixels. V1 also recorded this class of failure under Debian Mesa 25.0.7. | The mixed path passed. V2 automatically selects it on llvmpipe. Forced OpenGL still returns an actual failure on the affected configuration. The driver or renderer-integration root cause remains open. |

Slint 1.19.1 exposes `NativeOpenGL` inside the notifier. libmpv and
FemtoVG use that context on the UI thread. The libmpv callback only
marks an update atomically and queues a Slint event. The notifier takes
that flag before reading libmpv's update bits. It reuses the preview
texture at a stable size and releases the render context and texture in
the original context at teardown. V2 retries through Winit when a frame
remains outstanding. The retry still respects Winit's Wayland wait for a
compositor frame callback. No full-speed repaint loop was added.
[Pinned Slint API](https://docs.rs/slint/1.19.1/slint/struct.Window.html),
[pinned libmpv API](https://github.com/mpv-player/mpv/blob/v0.40.0/include/mpv/render.h),
[physical V1 stall trace](prototype-v2-evidence/v1-profile-ab.txt),
[local forced-OpenGL repeats](prototype-v2-evidence/llvmpipe-local-repeats.txt).

The unsafe boundary remains in the libmpv ABI and the current-context
OpenGL adapter. The EOF reader requests `MPV_FORMAT_FLAG` into a C `int`
on the client-owning thread. Diagnostic strings use libmpv's returned
string pointer and are copied and freed through the same library. The
GL loader uses Slint's resolver while `NativeOpenGL` is current. Frame
buffer recycling uses Slint's safe copy-on-write API.

The native X11 regression reads frame numbers embedded in the footage
and a separate timeline playhead in the editor at 12 Hz. It verifies
progress across three joins, pointer movement, resize, pause, paused
resize, resume and seek. The V2 software run found no qualifying freeze.
An isolated X11 run with a window manager also verified playback clock
and numbered-frame progression after native minimize and restore.
The forced llvmpipe run returned one frame identity and one picture patch
while the playhead advanced through more than twelve seconds. The
automatic llvmpipe smoke passed end to end on the same host.
Frame submissions and sparse screenshots cannot count all displayed or
dropped frames. [V1 numbered footage samples](prototype-v2-evidence/v1-numbered-x11.jsonl),
[V2 software samples](prototype-v2-evidence/candidate-numbered-x11-software.jsonl),
[native minimize and restore](prototype-v2-evidence/candidate-package-minimize-x11-retry.txt),
[forced llvmpipe samples](prototype-v2-evidence/candidate-numbered-x11-opengl.jsonl),
[automatic llvmpipe smoke](prototype-v2-evidence/candidate-smoke-auto.txt).

## Effective libmpv settings and legacy graphics

| Setting | Qt profile and overrides | Slint default | Slint `fast` diagnostic |
| --- | --- | --- | --- |
| Decode | CPU, `hwdec=no` | CPU, `hwdec=no` | CPU, `hwdec=no` |
| Upscale and downscale | `bilinear` and `bilinear` | `lanczos` and `hermite` | `bilinear` and `bilinear` |
| Correct and linear downscaling | Off | On | Off |
| Sigmoid upscaling | Off | On | Off |
| Chroma scale | libmpv default | empty override, inherits renderer default | empty override |
| Deband and interpolation | No explicit override | Off | Off |
| Timing | Audio sync, normal timing offset and nonblocking render | Audio sync, explicit zero timing offset and nonblocking render | Same as Slint |
| Output | Qt widget FBO, internal format unspecified in the render parameter | Offscreen RGBA8, borrowed by FemtoVG | Same as Slint |
| Color | Profile disables dithering and HDR peak computation. Automatic output primaries and transfer apply unless overridden. | Automatic target primaries and transfer, automatic dithering depth and `fbo-format=auto` | Pinned `fast` overrides plus the same target and FBO arrangement |

The egui V1 adapter also uses CPU decode and the standard libmpv scaling
defaults. Its original accelerated counter target was 806 × 397. Slint
used the 771 × 353 target for this experiment. Qt and Slint both asked
libmpv for a nonblocking render. There is no application-side GL readback
in the normal Slint playback path, and neither this implementation nor
Qt's adapter explicitly calls `glFinish` for each frame. Compositor wait,
driver work and GPU execution remain distinct from measured call times.
[Qt 0.6.0 preview source](https://github.com/bugrakoc/SpoolCut/blob/2ac7a1f6f5ed00416d2cc334ffa0a5cf7ec6fbe6/cpp/desktop/preview.cpp),
[libmpv `fast` definition](https://github.com/mpv-player/mpv/blob/v0.40.0/etc/builtin.conf).

| 4K HEVC Main 10, nine wall-clock seconds | Qt 0.6.0 prior | egui V1 prior | Slint V1 local released binary | V1 diagnostic default → `fast` | V2 diagnostic default |
| --- | ---: | ---: | ---: | ---: | ---: |
| Intel HD 3000 OpenGL | 0 | 105 | 118–120 | 109–111 → 10–12 | 108–111 |
| GT 540M Nouveau OpenGL | 0 | 145 | 143–144 | 140 → 2 | 139–142 |
| Software video | 0 | 0 | 1–2 | 1 → 1 | 1–2 |

The Qt counts were reproduced in this iteration by replaying the exact
release on both GPUs with the 771 × 353 target. The A/B trials alternated
`default`, `fast`, `fast`, `default`
with the same media and isolated Wayland session. The reference Qt run
reached about 9 s of source time. Instrumented Slint reached about 8.0–8.5 s,
so the counts also reflect different source time covered. V1 did not
sample decoder drops. V2 measured zero decoder drops across the software,
Intel and Nouveau 1080p and 4K trials. [Raw released V1 trials](prototype-v2-evidence/v1-renderer-benchmark.txt),
[isolated V1 option and profile samples](prototype-v2-evidence/v1-profile-isolated-wayland.txt),
[isolated V2 profiling and counter data](prototype-v2-evidence/candidate-profile-isolated-wayland.txt),
[Qt Intel replay](prototype-v2-evidence/qt-replay-intel.json),
[Qt Nouveau replay](prototype-v2-evidence/qt-replay-nouveau.json),
[egui comparison and Qt reference trials](https://github.com/bugrakoc/SpoolCut/blob/prototype/rust-egui/docs/PROTOTYPE_REPORT.md).

The matched 1080p HEVC Main 10/PCM trials used the egui evaluation fixture
with SHA-256 `cb4dd8d34a49dd39cda28b28e1a0a500d73c0cec6109bcc7b8c7bb245325a7c2`.
Both Slint versions had 0–1 Intel presentation drops and 32–33 Nouveau
drops. V1 software reported one presentation drop in each run and V2
reported zero and one. V2 measured zero decoder drops on all routes.
[Raw 1080p HEVC samples](prototype-v2-evidence/1080p-hevc-repeats.txt).

## Optimization ledger

| Change | Evidence before | Correction | Correctness and maintenance | Commit |
| --- | --- | --- | --- | --- |
| Repaint delivery | V1 had a pending-update interval with callbacks and requests but no notifier work. | Handle the returned frame flag, independently retain resize refresh, and retry outstanding work through Winit. | Keeps the single UI-thread render context and limits repeated requests. The native compositor can still defer delivery. | `b7079e1` |
| Source EOF and modal layout | Active-entry loss explained the duration reset. The free-positioned button reproduced the layout risk. | Keep the inspected source endpoint and retained picture. Constrain the diagnostics footer and focus transitions. | Exact source time remains authoritative. Native smoke covers both codecs, resize and pointer hit target. | `b7079e1`, `74f51a1` |
| Software picture ownership | V1 allocated one RGB image per frame on top of its aligned staging buffer. | Reuse two Slint-owned buffers with copy-on-write protection. Count allocations and RGB copy bytes in diagnostics. | Keeps the same pitch, channel conversion, image size and renderer independence. Peak ownership can include one additional RGB image. | `74f51a1` |
| Playback properties | V1 formatted source metadata and polled drop/A/V statistics on ordinary clock ticks. | Update changing clock properties separately and collect drop/A/V counters during benchmark runs. Coalesce resize-driven model updates. | The editing model and per-clip exact PTS mapping remain authoritative. Geometry updates follow edits and layout changes. | `74f51a1` |
| Mesa software OpenGL | Forced video failed V1/V2 on local llvmpipe. Software video with a FemtoVG GUI passed. | Select software video automatically when the GL renderer reports llvmpipe. | Uses the existing supported fallback with the same viewport. Forced OpenGL remains testable and can fail. | `cdcf871` |
| Qt `fast` preset | Repeated profile comparison showed a large drop reduction with different scaling and HDR options. | Retained only as a diagnostic experiment. | Preserves the default render quality and reduces platform-specific overrides. | `1a37b08` |
| Desktop GL context | The default Slint context reports GLES on the test hosts. | Tested a request for desktop OpenGL 3.3 in a disposable copy. | All three llvmpipe smoke runs still failed. Legacy 4K presentation drops were 102 on Intel and 140 on Nouveau in one run each. The context override was discarded. | Disposable copy of `cdcf871` |

In one matched software 4K profile, V1 allocated 209 RGB images and copied
170,646,201 bytes during playback. V2 reused existing slots across 197
frames, with zero new RGB image allocations or copy-on-write clones and
160,848,333 bytes copied. The different frame counts explain the total
byte difference. The conversion still writes 816,489 bytes per frame.
Allocation plus conversion averaged 0.83 ms per frame in V1 and 0.37 ms
in V2. The aligned input buffer kept its existing bounds and alignment.
V1 updated the full playback property set 348 times in the example.
V2 updated the full set seven times, with 334 lightweight clock updates.
Timeline geometry ran once in each playback window.

For the same software profiles, backend selection took about 46–48 ms,
Slint component creation 3–7 ms, loading libmpv 136–138 ms, creating the
client 6 ms, and creating its software context 9–10 ms. These are local
CPU-side scopes with warm or prevailing caches. Media probing is a
worker duration recorded separately. Median V2 probe time across
renderer runs was 274 ms for the 4K sample and 331 ms for the 1080p AVC
sample. The timing to a visible picture comes from external X11 capture.

At the fixed 771 × 353 OpenGL viewport the application allocated one
1,088,652-byte RGBA8 target during setup and reused it through playback.
The application did not copy pixels to the CPU in these runs. The
measurements cover application-owned frame storage and CPU-side call
scopes. External whole-process allocation and GPU profilers were
unavailable on the laptop. V2 made no idle redraw retries in
the measured intervals. It made 1–2 retries per 4K Intel run and 49–51
per 4K Nouveau run, where pending frame delivery was slower. Average
CPU-side time inside libmpv per V2 4K draw was about 13 ms on Intel and
14 ms on Nouveau. GPU synchronization and exact compositor presentation
latency require an external GPU trace. In the desktop GL llvmpipe
smoke, one libmpv render call exceeded one second within the startup
and playback sequence. [Desktop OpenGL smoke](prototype-v2-evidence/desktop-gl-experiment-smoke.txt),
[desktop OpenGL accelerated samples](prototype-v2-evidence/desktop-gl-experiment-legacy.txt).

## Tests, startup, build and distribution

The same Linux Xvfb display and AVC/AAC fixture were used for each
candidate, with matched 771 × 353 preview targets, CPU decode, software
video and null audio. Slint V1 and Qt used their released AppDirs. V2
used the local candidate binary with the same bundled Slint V1 runtime.
The order rotated between three 20-second playback trials per editor.
The startup median uses five repeat launches. The first launch occurred
under the prevailing cache conditions.

| Metric | Qt 0.6.0 | Slint V1 | Slint V2 local |
| --- | ---: | ---: | ---: |
| First observed startup | 743 ms | 365 ms | 258 ms |
| Repeat startup | 256 ms | 258 ms | 258 ms |
| First sampled picture, six trials | 1,071 ms | 756 ms | 721 ms |
| Empty idle CPU, one-core normalization | 0.00% | 0.48% | 0.48% |
| Empty idle PSS | 74.7 MiB | 71.4 MiB | 71.9 MiB |
| Loaded idle CPU | 1.53% | 0.48% | 0.95% |
| Loaded idle PSS | 172.5 MiB | 158.1 MiB | 157.8 MiB |
| Playback CPU | 142.3% | 142.2% | 137.4% |
| Playback PSS | 193.6 MiB | 172.6 MiB | 172.0 MiB |
| Peak sampled playback RSS | 198.6 MiB | 177.3 MiB | 177.8 MiB |
| Changed playback samples | 57 / 57 | 57 / 57 | 57 / 57 |

V2 used 3.3% less playback CPU than V1 in this run and its median first
picture arrived 35 ms sooner. The first-picture ranges overlap. Loaded
idle CPU varied from zero to 3.8% in V2. The median difference of 0.48
percentage points is near the resolution of one-second process ticks.
Longer idle sampling would be needed to attribute the difference.
[Paired conditions](prototype-v2-evidence/conditions.json),
[raw resource and latency data](prototype-v2-evidence/measurements.csv).

The same protocol with the downloaded V2 AppImage yielded median playback
CPU of 93.8% for V2 and 95.9% for V1. Playback PSS was 172.3 MiB and
172.9 MiB, respectively. Median first picture was 755 ms for V2 and 722 ms
for V1 in this repeat. The two sessions gave opposite first-picture
differences, so the evidence supports similar latency. The absolute CPU
levels differed across sessions. [AppImage paired conditions](prototype-v2-evidence/candidate-package-paired-conditions.json),
[AppImage raw measurements](prototype-v2-evidence/candidate-package-paired.csv),
[AppImage summary](prototype-v2-evidence/candidate-package-paired-summary.json).

The final `f4e1a34` AppImage was measured in two 15-second playback runs,
with the same target, native input, audio mode and rotating order. Each
editor again had five warm startups and six first-picture trials.

| Final package comparison | Qt 0.6.0 | Slint V1 | Slint V2 AppImage |
| --- | ---: | ---: | ---: |
| First observed startup, caches uncontrolled | 1,309 ms | 818 ms | 261 ms |
| Repeat startup | 259 ms | 258 ms | 281 ms |
| First sampled picture | 1,068 ms | 744 ms | 764 ms |
| Empty idle CPU | 0.00% | 0.48% | 0.96% |
| Empty idle PSS | 74.7 MiB | 71.8 MiB | 76.1 MiB |
| Loaded idle CPU | 1.91% | 0.95% | 0.95% |
| Loaded idle PSS | 172.5 MiB | 158.1 MiB | 163.3 MiB |
| Playback CPU, one-core normalization | 142.0% | 142.2% | 139.3% |
| Playback PSS | 194.0 MiB | 172.8 MiB | 177.2 MiB |
| Peak sampled playback RSS | 199.5 MiB | 178.1 MiB | 182.0 MiB |

Compared with V1, the final V2 sample used 2.0% less playback CPU and
4.4 MiB more playback PSS. Repeat startup took 23 ms longer in that
session. The previous package comparison had effectively equal repeat
startup and slightly lower V2 PSS. The short idle CPU difference is
near the resolution of the one-second sampler.
[Final raw measurements](prototype-v2-evidence/final-package-paired.csv),
[final conditions](prototype-v2-evidence/final-package-paired-conditions.json),
[final summary](prototype-v2-evidence/final-package-paired-summary.json).

The first verified target trial measured seek medians of 53.36 ms for
Qt, 47.00 ms for V1 and 47.62 ms for V2. The timeline Ctrl+wheel medians
were 37.52 ms, 34.20 ms and 42.51 ms respectively. Each median covers five
native inputs. The 24% V2 zoom difference triggered a second trial with
the Slint candidate order reversed and the downloaded V2 AppImage.
That trial measured median zoom at 31.66 ms in V2 and 32.19 ms in V1.
Median seeks were 41.57 ms and 40.94 ms. The first zoom difference did
not repeat. The seek target is a settled picture patch established by
repeating the same keyframe sequence.
[First verified seek and zoom samples](prototype-v2-evidence/verified-seek-zoom.json),
[reversed order samples](prototype-v2-evidence/verified-seek-zoom-reversed.json).

A five-repeat native trim measured mouse release to the clip boundary
at the expected fitted timeline coordinate. The median was 28.51 ms in
V1 and 26.82 ms in V2. Undo restored the original repeated-source clips
between inputs. [Trim latency samples](prototype-v2-evidence/trim-latency.json).

The downloaded Linux package completed a ten-minute run with the shared
650-second project and null audio. The Qt and V1 columns use the raw V1
handoff runs with the same project, fixture and Xvfb sampling procedure.
The runs occurred in separate sessions. Picture changes measure sampled
progress across the soak window.

| Ten-minute soak | Qt 0.6.0 | Slint V1 | First V2 AppImage | Final V2 AppImage |
| --- | ---: | ---: | ---: | ---: |
| Changed picture samples | 570 / 570 | 571 / 571 | 571 / 571 | 571 / 571 |
| Median CPU, one-core normalization | 156.5% | 147.2% | 143.8% | 144.3% |
| Median PSS | 252.6 MiB | 226.9 MiB | 214.8 MiB | 228.9 MiB |
| Peak sampled RSS | 276.0 MiB | 261.2 MiB | 235.2 MiB | 255.7 MiB |

[Soak summary](prototype-v2-evidence/final-soak-summary.json),
[first V2 raw soak](prototype-v2-evidence/candidate-package-soak.csv),
[final V2 raw soak](prototype-v2-evidence/final-package-soak.csv),
[shared project](prototype-evidence/shared-soak.spoolcut.json).

The local release was compiled with the candidate revision embedded and
Rust 1.100.1. Default tests passed 15 cases and the software-only variant
passed 14. Clippy passed for default, software-only and diagnostics.
The differential oracle covers CFR, VFR, shortened tail and source
boundaries against the production Qt CLI. The exporter verifies packet
hashes, decoded frames, DTS, PTS, durations and no-clobber publication.
[Local candidate build and tests](prototype-v2-evidence/candidate-local-checks.txt),
[Qt differential evidence](prototype-v2-evidence/v2-production-oracle.json),
[local export verification](prototype-v2-evidence/v2-local-export.json).
The production Core CTest oracle passed all 16 scenarios, including
AVC, HEVC Main 10, VFR, short tail, PCM, cancellation and retiming.
Native X11 focus, diagnostics copy, Tab followed by Return, and Escape
also passed. [Qt Core CTest output](prototype-v2-evidence/qt-production-ctest.txt),
[native dialog keys](prototype-v2-evidence/candidate-native-modal-keys.jsonl).

The two-job offline build used a fresh target and a disposable full V2
source snapshot. Incremental runs changed one preview comment or the
same Fit caption used in the prior Qt and Rust comparison. The prior
candidate timings come from that comparison. Maximum RSS is GNU time's
per-process measure.

| Build workload | Qt 0.6.0 prior | Slint V1 prior | egui V1 prior | Slint V2 |
| --- | ---: | ---: | ---: | ---: |
| Clean release | 89.15 s | 624.94 s | 479.51 s | 596.36 s |
| Clean peak per-process RSS | 818.0 MiB | 1,093.5 MiB | 871.4 MiB | 1,094.6 MiB |
| No-change median, five runs | 0.03 s | 0.64 s | 0.34 s | 0.61 s |
| Incremental preview | 7.66 s | 23.45 s | 8.40 s | 23.35 s |
| Incremental UI caption | 15.55 s | 24.89 s | 8.11 s | 25.67 s |

The clean V2 run was 4.6% faster than the previous V1 measurement.
Incremental costs were similar. Application-only optimization level 1
took 24.12 s and produced a 31,836,200-byte executable. A single
application code generation unit took 31.95 s and produced 30,705,424
bytes, compared with 31,467,632 at the default settings. The extra
compilation cost and modest size reduction did not justify changing
the code generation setting. Thin and full LTO were left out of the
measured comparison. The normal release retains optimization level 2,
the locked graph, accessibility and platform dialogs.
The level 1 runtime trial used about 11.4–11.5 s of process CPU across
the 1080p playback and seek sequence, compared with 11.4–11.6 s at the
default. Both variants reported zero drops in the two trial pairs.
[Controlled build and symbol experiment](prototype-v2-evidence/controlled-build-v2.txt),
[profile runtime trials](prototype-v2-evidence/build-profile-runtime-ab.txt).

## Maintainability exercise

The Fit/Restore Zoom exercise used a disposable snapshot at `74f51a1`.
It added 41 lines and replaced two across `src/edit.rs`,
`src/application.rs` and `ui/editor.slint`, including the model test.
The model stores the two manual view values and clamps saved scroll
against the edited duration. The Slint changes were a boolean property,
a generated setter and a conditional caption on the existing action.
The first focused test build took 15.93 s and the release rebuild took
28.49 s. No compiler or API corrections or maintainer intervention were
required. Native X11 pointer input fitted the timeline and Return
restored the previously scrolled view. Start to final native check was
22 wall-clock minutes, including time spent waiting for other tests,
within the 45-minute active-work timebox. The distribution excludes the
experiment. [Change inventory](prototype-v2-evidence/fit-restore-experiment.json),
[build and model test](prototype-v2-evidence/fit-restore-build-and-test.txt),
[native pointer and keyboard result](prototype-v2-evidence/fit-restore-native.jsonl).

## Distribution and hosted validation

The first verified package build was
`cdcf8711b741fe2ea5d1fe2d439691f060877168`. The final rebuild at
`f4e1a341c4a2542684d3d79f1480669d345dfe39` corrects the bundled README's
application ID and Windows executable name. These revisions use identical
Rust, UI, workflow and packaging script inputs.
Version `0.2.0-prototype.2` uses separate AppImage, ZIP and desktop identity
names. The build and packager check the same Git revision. Both native
packages retain codec-enabled media tools, corresponding source and
license/dependency inventories. The Windows 11 VM CPU result supplied by
the maintainer remains unverified. The supplied V1 VM baseline measured
127.1 ms repeat startup, 430.2 ms first picture, 98.2 MiB idle working set
and 79.6 MiB idle private commit. The hosted Windows evaluation covers
functionality and relocation. Comparable Windows 11 resource and latency
measurements remain external validation work.

Both hosted jobs passed on `cdcf871`. Linux ran Debian software
smoke at normal and 150% scale, verified export, native X11 input,
automatic llvmpipe selection and the independent renderer smoke.
The forced renderer passed this hosted trial. The previous revision
failed the forced renderer step, and the final binary reproduced the
failure locally under Fedora. Windows Server 2025 ran the relocated
portable executable with a system-only PATH and checked playback, EOF,
layout and export. The local ZIP audit checked CRCs, the DLL inventory
and the revision embedded in the executable.
[Workflow](https://github.com/bugrakoc/SpoolCut/actions/runs/46983841923),
[Linux job](https://github.com/bugrakoc/SpoolCut/actions/runs/46983841923/job/143832032761),
[Windows job](https://github.com/bugrakoc/SpoolCut/actions/runs/46983841923/job/143832033299),
[Windows ZIP audit](prototype-v2-evidence/candidate-windows-zip-audit.json).

On the README rebuild, Windows passed the hosted job. Linux passed
relocation, software at both scales, export, native keyboard and
automatic fallback. The forced OpenGL subtest reproduced an AVC preview
with only two colors, and the independent-renderer step failed. The
mixed and software subtests passed. The same-revision Linux retry
repeated the two-color AVC failure and again passed mixed and software
rendering. The forced renderer assertion remains an enforced CI check.
[Final workflow](https://github.com/bugrakoc/SpoolCut/actions/runs/47043622538),
[first-attempt Linux failure](prototype-v2-evidence/final-hosted-linux-first-attempt.txt),
[Linux retry](https://github.com/bugrakoc/SpoolCut/actions/runs/47043622538/job/144048106601),
[retry logs](prototype-v2-evidence/final-hosted-linux-retry-failure.txt),
[final Windows validation](prototype-v2-evidence/final-hosted-windows.txt).

The final AppImage's embedded revision and bundled launch instructions
matched the candidate. The relocated copy passed native FUSE smoke,
keyboard, verified export and X11 minimize/restore with numbered footage.
The final package also passed OpenGL smoke on Intel and Nouveau under
isolated native Wayland, startup recovery with EGL unavailable, and the
released CLI fixture comparison.
The final ZIP passed CRC, revision, executable-name and library checks.
[Final AppImage identity](prototype-v2-evidence/final-linux-package-identity.txt),
[final FUSE smoke](prototype-v2-evidence/final-linux-fuse-smoke.txt),
[final native keyboard](prototype-v2-evidence/final-linux-keyboard.jsonl),
[final native minimize and restore](prototype-v2-evidence/final-package-minimize-x11.txt),
[final Intel Wayland smoke](prototype-v2-evidence/final-package-intel-wayland.txt),
[final Nouveau Wayland smoke](prototype-v2-evidence/final-package-nouveau-wayland.txt),
[final startup recovery](prototype-v2-evidence/final-package-fallback.txt),
[final production oracle](prototype-v2-evidence/final-package-production-oracle.json),
[final Linux export](prototype-v2-evidence/final-linux-export.json),
[final ZIP audit](prototype-v2-evidence/final-windows-zip-audit.json).

The downloaded AppImage mounted through FUSE. The relocated copy passed
the clean Debian software smoke, native X11 retimed VFR playhead, source
oracle, Intel and Nouveau Wayland OpenGL smoke, forced EGL startup
recovery, and verified export. The source archives match their hashes
and contain the candidate revision. [Clean Debian run](prototype-v2-evidence/candidate-package-clean-debian.txt),
[native packaged keyboard](prototype-v2-evidence/candidate-package-keyboard.jsonl),
[Intel Wayland](prototype-v2-evidence/candidate-package-intel-wayland.txt),
[Nouveau Wayland](prototype-v2-evidence/candidate-package-nouveau-wayland.txt),
[startup fallback](prototype-v2-evidence/candidate-package-renderer-fallback.txt),
[Linux package and source checks](prototype-v2-evidence/candidate-package-linux-checks.txt),
[Windows package and source checks](prototype-v2-evidence/candidate-package-windows-checks.txt).

Final local files are under
`prototypes/slint/dist/v2/f4e1a341c4a2542684d3d79f1480669d345dfe39/`.
The first V2 packages and measurements are retained separately under
`prototypes/slint/dist/v2/cdcf8711b741fe2ea5d1fe2d439691f060877168/`.
The binary and corresponding source files each have a matching
`.sha256` file. The archives include the native licenses and the
locked Rust crate inventory. The Linux ELF audit lists a glibc 2.39
symbol floor and host libraries including EGL, GL, DRM, GBM, Wayland and
the Vulkan loader. The software path exercises neither an OpenGL
context nor a Vulkan device. The AppImage retains the matching Linux
X11 keyboard library closure. Linux contains 214 library files, 198
Debian inventory entries and 364 Rust inventory entries, the same counts
as V1. Its final extracted regular files occupy 267,465,271 bytes versus
267,443,993 for V1. Windows contains 140 DLLs. Its extracted file payload
is 213,653,749 bytes versus 213,623,461 for V1.

| Artifact | Bytes | SHA-256 | Download |
| --- | ---: | --- | --- |
| Linux AppImage | 103,209,464 | `64041b10a90b0499049ce9680c978b868809df7ea76fed3fec225572c2baee88` | [Linux package](https://github.com/bugrakoc/SpoolCut/actions/runs/47043622538/artifacts/15688708494) |
| Windows ZIP | 84,803,411 | `e70f8f58b52d3518820234062cf91f2fa577c85f9dae4bad82b188b4a652bfdb` | [Windows package](https://github.com/bugrakoc/SpoolCut/actions/runs/47043622538/artifacts/15690152867) |
| Linux sources | 785,052,172 | `fc51136598395d374ab746a56292d4499d7564c9ddbb8dee00d991c16cf8b9bb` | [Linux corresponding sources](https://github.com/bugrakoc/SpoolCut/actions/runs/47043622538/artifacts/15690032364) |
| Windows sources | 1,469,687,792 | `1d7caf5745a633d6113b4901e4a8047caed6b1d177b98c320cafc36c5228e8c2` | [Windows corresponding sources](https://github.com/bugrakoc/SpoolCut/actions/runs/47043622538/artifacts/15690432975) |

All four files matched their SHA-256 manifests locally. Both source
archives contained the final candidate revision. [Linux final hashes](prototype-v2-evidence/final-package-linux-checks.txt),
[Windows final hashes](prototype-v2-evidence/final-package-windows-checks.txt).

The binary package size increased by 8,192 bytes on Linux and 23,110
bytes on Windows. The inherited compressed AppImage and Deflate ZIP
layouts preserve the native dependency closures. The software GUI,
accessibility support, media components and platform dialogs are included.
The Linux ELF has no debug sections. Stripping the remaining symbols in
a disposable executable reduced its standalone Zstandard level 15 size
by 770,250 bytes. That measurement excludes the AppImage packer's other
files and block structure. Retaining the symbols preserves diagnostics
at a small package-size cost.

## External validation and suitability

The exact Rust timing and editing model is a maintainable basis for
continued work. Slint's independent software GUI and video path is a
practical fallback on systems where accelerated presentation is unreliable.
The accelerated path still requires physical RTX 4070 Ti validation,
modern Wayland frame-callback investigation, and a verified Windows 11
run with native input, audio and mixed DPI. The measured quality-preserving
configuration does not yet approach Qt's accelerated 4K counter result.
The [reproduction guide](prototype-v2-evidence/REPRODUCE.md) gives the
exact playback, data capture, minimize/restore, EOF and layout procedure.

The final evidence handoff is the tip of
[`prototype/rust-slint-v2`](https://github.com/bugrakoc/SpoolCut/commits/prototype/rust-slint-v2/).
The distributed binaries and corresponding sources embed the fixed
candidate revision listed in the distribution section.
