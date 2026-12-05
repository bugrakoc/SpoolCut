# Compatibility matrix

These entries describe observed results and their test scope. Use
the [five-minute guide](TESTING.md) to report a new configuration.

## 0.6.1 release candidate

These tests qualified the packages for the
[SpoolCut 0.6.1 release](https://github.com/bugrakoc/SpoolCut/releases/tag/v0.6.1)
at source revision [`69da3da`](https://github.com/bugrakoc/SpoolCut/tree/69da3da8b9bb04c68aeef08808d12f0c10ee33c0).

The [candidate workflow](https://github.com/bugrakoc/SpoolCut/actions/runs/47518085288)
provides revision-specific test logs and artifacts during its retention
period. The Linux launcher, application binaries and bundled libraries
matched the earlier `ecf24aa` AppImage byte for byte. That AppImage ran the
original-camera export checks below.

| Package | Artifacts |
| --- | --- |
| Linux x86-64 | [AppImage and checksum](https://github.com/bugrakoc/SpoolCut/actions/runs/47518085288/artifacts/15932670770) · [Corresponding source](https://github.com/bugrakoc/SpoolCut/actions/runs/47518085288/artifacts/15931389772) |
| Windows x86-64 | [Portable ZIP and checksum](https://github.com/bugrakoc/SpoolCut/actions/runs/47518085288/artifacts/15931619620) · [Corresponding source](https://github.com/bugrakoc/SpoolCut/actions/runs/47518085288/artifacts/15932750307) |

| Environment | Verified scope |
| --- | --- |
| Debian 13, hosted Linux | Formatting and Clippy, 20 Rust tests per feature configuration, all 15 shared synthetic export scenarios against the relocated AppImage, and the released Qt 0.6.0 AppImage comparison. Xvfb verified native keyboard playback, composed previews and software-video recovery. The package's glibc symbol baseline is 2.39. |
| Windows Server 2025, hosted Windows | Rust tests, all 15 shared synthetic export scenarios, and differential CLI comparison with the released Qt 0.6.0 Windows portable build. The relocated ZIP ran with a system-only PATH. The default launcher recovered to bundled Mesa, and forcing system OpenGL reported its unsupported capability. Native copy, paste, cut, undo and redo preserved the saved source cuts. |
| Fedora 45, AppImage FUSE | The checksum-verified candidate opened and painted its window from a relocated Unicode directory under isolated Wayland with normal AppImage launch. |
| Fedora 45, isolated KWin Wayland | Native Dolphin drops with single and multiple Unicode filenames. A batch containing an invalid file left the bin unchanged. A separate Wayland client read the status message copied by the editor. |
| Fedora 45, isolated X11 and KDE file picker | Native keyboard and pointer input, media-bin insertion, trim, split, reorder, playhead following, clipboard and undo/redo. Open, save, save copy, and relink preserved exact source PTS and rational FPS. FPS confirmation, cancel, apply and undo/redo preserved both cuts. GUI export packet hashes and timestamps matched the verified CLI, and GUI cancellation removed staging without publishing. |
| Fedora 45, isolated XWayland | Nouveau NVC1 passed the composed OpenGL preview, resize, seek and EOF checks. On Mesa llvmpipe, an explicit request for libmpv OpenGL video recovered to libmpv software video and passed the same checks. |
| Fedora 45, isolated X11 at 2× scaling | AVC/AAC and HEVC/PCM passed composed software preview, resize, seek and EOF. This test used one synthetic scale factor. |
| Fedora 45, original DJI Action 4 HEVC/AAC | Trim and join passed in MKV, MOV and MP4. Re-import and re-export matched packet hashes, decoded frames and audio samples. The untrimmed cut remained rejected with an AAC diagnostic. |
| Fedora 45, supplied camera-derived video-only Main 10 HEVC | Three retimed exports preserved 1,170 encoded packets and decoded frames. Three mixed native/retimed exports preserved 90. Verified timestamp scaling and seeks in MKV, MOV and MP4. |
| Sony ZV-E1 camera clips | The two supplied recordings both rejected unsupported `pcm_s16be`, matching the Qt primary diagnosis. |

The nine-second 4K HEVC/PCM recheck used a 771 × 353 render target with
audio muted. Intel HD Graphics 3000 recorded 111 presentation drops and
GeForce GT 540M with Nouveau recorded 153 in OpenGL preview. Software
preview recorded zero presentation drops in its trial. All three reported
zero decoder drops.

Windows Explorer file drops and system text clipboard, physical Windows
OpenGL, audible playback and A/V synchronization, the QEMU guest's
processor count, mixed-DPI displays and extended full-resolution playback
remain maintainer checks. The long 507.120-second DJI original was
unavailable locally. The original-camera suites still need a Windows
rerun.

## 0.6.0

| Environment | Verified scope |
| --- | --- |
| Fedora with NVIDIA RTX 4070 Ti | Maintainer playback of real HEVC with 24-bit PCM. Video was smooth and audio was audible. |
| Fedora 45 KDE Wayland | Real DJI HEVC/AAC trim and join, re-import and re-export in MKV, MP4 and MOV. Strict preview ran on Intel HD Graphics 3000 and Nouveau NVC1. |
| Real HEVC Main 10 camera recording | Verified 25 → 30 fps retiming and mixed native/retimed joins. Verified MP4 and MOV exports at 48 and 50 fps with Level 5.1 High Tier headers and preserved picture packets. |
| Windows 11 | Portable package smoke uses software preview. Further OpenGL, clipboard and QEMU checks are tracked for 0.6.1. |

## 0.6.0-rc.4

| Fixture | Test scope |
| --- | --- |
| Synthetic 3840 × 2160 Main 10 25 fps High Tier Level 5.0 | 48 and 50 fps with Level 5.1, packet and decoded-frame equality, and a mixed native/retimed timeline. The fixture is CFR with synthetic noise and two closed GOPs. |
| Synthetic 1920 × 1080 AVC and HEVC | AVC Level 4.1 retained at 30 fps in MP4 and promoted to 4.2 at 50 fps. HEVC Main-to-High tier promotion, with and without a level change. |
| Debian 13, FFmpeg/FFprobe 7.1.5 built without decoders | The 4K HEVC fixture reports level `-99` and omits the probe profile and coded dimensions. SpoolCut reads its parameter sets and exports with Level 5.1 High Tier. |
| Original camera recording | Maintainer testing pending at 48 and 50 fps. The synthetic fixture differs in encoder, GOP structure and timing. |

## 0.6.0-rc.3

| Environment | Test scope |
| --- | --- |
| Debian 13, Qt 6.8.2, FFmpeg 7.1.5 | Native source build. Checks cover rational CFR and variable-timing retiming, reordered AVC and HEVC, migration, and preserved codec configuration. |
| Debian 13, FFmpeg 7.1.5 | Camera regression for the supplied Main 10 High-tier `hev1` source at 25 → 30 fps, including a short interval, a short final frame, safe trimming and joins with a native 30 fps clip. |
| Fedora KDE Plasma / Wayland and Windows 11 | Physical desktop and VM checks are on the [combined maintainer checklist](MAINTAINER_TESTING.md). |

Hosted Linux and Windows checks and package artifacts are available from
the [0.6.0 branch workflows](https://github.com/bugrakoc/SpoolCut/actions?query=branch%3Afeature%2F0.6.0-lossless-speed).
See the [release notes](RELEASE_NOTES_0.6.0.md) for scope and limits.

## 0.5.0-rc.1

| OS and session | Package | Test scope |
| --- | --- | --- |
| Debian 13, Qt offscreen | Native source build | Local core and desktop tests cover AAC-LC, PCM, mixed-container timelines and verified MKV, MP4 and MOV export. |
| Fedora KDE Plasma / Wayland and Windows 11 | AppImage and portable ZIP | Maintainer checks pending. |

The 0.5.0 AppImage build measured a minimum glibc symbol version of
2.39. The host also provides the GL/EGL, DRM/GBM, Vulkan and Wayland
libraries listed in the build's ABI report.

| Host distribution | Display | Renderer | Automated package result |
| --- | --- | --- | --- |
| Fedora 44 | Headless Weston / Wayland | Software and Mesa OpenGL | Passed |
| Debian 13 | Xvfb / X11 | Software and Mesa OpenGL | Passed |
| Ubuntu 24.04 | Xvfb / X11 | Software and Mesa OpenGL | Passed |
| Arch Linux rolling | Xvfb / X11 | Software and Mesa OpenGL | Passed |

These runs used the same relocated AppImage and bundled media tools.
They covered mixed-container import and verified AAC export to MKV,
MP4 and MOV. Hardware drivers and physical desktops require their own
test evidence. [Hosted AppImage checks](https://github.com/bugrakoc/SpoolCut/actions/runs/46270971121)

## 0.4.x

### Maintainer-tested

| SpoolCut | OS and session | GPU and renderer | Package | Test scope and result |
| --- | --- | --- | --- | --- |
| 0.4.0-rc.1 | Fedora KDE Plasma / Wayland | Details unavailable for this run | AppImage | Maintainer checks passed. [Report](https://github.com/bugrakoc/SpoolCut/pull/5) |
| 0.4.0-rc.1 | Windows 11 | Details unavailable for this run | Portable ZIP | Maintainer checks passed. [Report](https://github.com/bugrakoc/SpoolCut/pull/5) |

### Automated verification

| SpoolCut | OS and session | GPU and renderer | Package | Test scope and result |
| --- | --- | --- | --- | --- |
| 0.4.0-rc.1 | Debian 13, Qt offscreen | GPU unavailable in the test environment. Software and automatic fallback. | Source build | Core and desktop CTest suites, including diagnostics, clipboard, missing-media recovery, editing and lossless export. [Candidate PR and hosted CI](https://github.com/bugrakoc/SpoolCut/pull/5) |

### Community-reported

No community reports have been recorded. Mark any future entry **Partial**
if it covers only some workflows. Mark a verified incompatibility **Known
problem**, cite the bug, and say which workflow and version it affects.

## Historical evidence

| SpoolCut | Tester and scope | OS and session | GPU and preview | Package | Observed result |
| --- | --- | --- | --- | --- | --- |
| 0.3.0 | Maintainer acceptance and automated checks | Fedora 44 / Weston Wayland and Windows hosted runner | Hosted Mesa software OpenGL on Fedora. Windows software default. | Linux AppImage and Windows portable ZIP | Both relocated packages passed the production smoke checks. The maintainer approved the candidate. [Release candidate PR](https://github.com/bugrakoc/SpoolCut/pull/4) |

## Priority configurations still needed for 0.4.x

- AMD Radeon, Intel integrated graphics, older NVIDIA GPUs and hybrid-GPU laptops.
- Physical Windows 11 systems, including software preview and optional OpenGL.
- Ubuntu, Linux Mint, Debian and Arch-based Linux on physical systems, plus
  GNOME Wayland and X11 on a range of GPUs.
- Lower-end hardware, high DPI and mixed-DPI monitors.
- Real recordings across supported codecs and containers, long recordings,
  high resolutions, variable frame rates and different recording devices.
- Other destination filesystems, including exFAT and removable media.

macOS is outside this campaign.

## Recording a result

Include the exact SpoolCut version, OS and session, GPU, actual preview
renderer, package method, what was tested and a link to the original report
or CI run. Use **Unknown** for missing details. Retain older results when a
newer build changes the outcome.
