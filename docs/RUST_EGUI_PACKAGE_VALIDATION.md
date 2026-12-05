# Rust + egui package validation

The 4 December 2026 package candidate was `6b1564ee37845134711f8193837de259cf61ac34` on `develop/rust-egui`. The Debian 13 and hosted Windows Server 2025 jobs both passed. [GitHub Actions run](https://github.com/bugrakoc/SpoolCut/actions/runs/47413596950)

| x86-64 package | Package SHA-256 | Corresponding source |
| --- | --- | --- |
| [Linux AppImage](https://github.com/bugrakoc/SpoolCut/actions/runs/47413596950/artifacts/15883492571) | `5808d759404ec6f4dc21ba578d6df3bb14449b27534b35c71b115644cd4735e8` | [Linux source bundle](https://github.com/bugrakoc/SpoolCut/actions/runs/47413596950/artifacts/15883941297) |
| [Windows portable ZIP](https://github.com/bugrakoc/SpoolCut/actions/runs/47413596950/artifacts/15885512142) | `266e64e97044e3de3a0edb254547dbaceea5499603d5259e71f91a80bff16506` | [Windows source bundle](https://github.com/bugrakoc/SpoolCut/actions/runs/47413596950/artifacts/15885167837) |

All four downloads matched the GitHub Actions archive digests and their
bundled checksums. Both packages and source bundles carried the candidate
revision. The two source bundles contained the exact CLI entry point and
Cargo lockfile from that revision. The downloaded Windows CLI was verified
as an x86-64 console executable.

## Package checks

- Debian passed the Rust tests, the 0.6.0 CLI comparison, all 15 shared stream-copy regressions, and relocated AppImage startup, keyboard playback, and export. The separate forced libmpv OpenGL diagnostic on Debian llvmpipe failed the composed-picture palette and orientation check. The software preview passed. The AppImage audit reported a glibc 2.39 symbol baseline. [Debian job](https://github.com/bugrakoc/SpoolCut/actions/runs/47413596950/job/145323337961)
- On Fedora 45 KDE, the downloaded AppImage passed FUSE startup and extract-and-run export after relocation to a Unicode path. It also passed software playback, X11 keyboard delivery, the KDE project save and relink workflow, and software recovery after an injected EGL startup failure.
- Windows Server 2025 ran the relocated ZIP with a system-only PATH. The automatic entry point recovered to the bundled Mesa WGL software renderer, and the direct software entry point rendered its startup window. The runner exercised AVC/AAC and HEVC/PCM playback, seek, and EOF. The bundled console CLI exported the H.264/AAC timeline to MKV and preserved an existing destination on retry. Explicit system OpenGL reported that the host lacked the required GL version. [Windows job](https://github.com/bugrakoc/SpoolCut/actions/runs/47413596950/job/145323338686)

## Legacy 4K playback

The Fedora 45 trials used isolated KWin Wayland sessions and a matched 771 × 353 render viewport. Each hardware trial played nine seconds of the same 3840 × 2160, 24 fps HEVC Main 10 and 24-bit PCM fixture with CPU decoding. The fixture was `bench-4k-hevc-pcm.mov` with SHA-256 `b1854f933056836b60e2687502dd2633db985e19f81b0310e5ed87c03cab854a`. The Qt reference was the released 0.6.0 AppImage at `2ac7a1f6f5ed00416d2cc334ffa0a5cf7ec6fbe6`.

| Renderer | Qt 0.6.0 presentation drops | Rust default presentation drops | Rust fast benchmark profile drops |
| --- | ---: | ---: | ---: |
| Intel HD Graphics 3000 | 0, 0 | 106, 105 | 0, 0 |
| GeForce GT 540M with Nouveau | 0, 0 | 151, 150 | 0, 0 |

Libmpv reported zero decoder drops in every trial. The Rust software preview also recorded zero presentation or decoder drops in one nine-second run. The default OpenGL results reproduce the legacy 4K presentation gap. The fast profile is available to the benchmark through `SPOOLCUT_EGUI_BENCHMARK_FAST=1`. [Benchmark procedure](prototype-v2-evidence/README.md#reproducing-the-egui-v2-evaluation)

## Hardware follow-up

For the Windows 11 QXL checks, use the ZIP above. Verify its checksum and `source-revision.txt`, then run both `bin/SpoolCut-egui-Prototype.exe` and `software/SpoolCut-egui-Prototype.exe` from the relocated archive. The QXL checklist covers warm startup, first valid picture, automatic Mesa fallback, memory during edits and playback, and maximize → 4K HEVC EOF → restore. The RTX 4070 Ti Wayland checklist covers playback, resize, panel dragging, 4K counters, and sustained playback. [Hardware test procedure](PROTOTYPE_V2_REPORT.md#windows-11-vm-reference-and-external-confirmation)
