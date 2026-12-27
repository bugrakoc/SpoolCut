# Compatibility matrix

Linux x86-64 and Windows 11 x86-64 are the primary targets. For supported
media, see the [format guide](../README.md#supported-footage).
Record 0.13 results against the exact package and revision as they become available.

| Build | Environment | Observed results |
| --- | --- | --- |
| [1.0.0-rc.4](1.0.0-rc.4-QUALIFICATION.md) | Local Linux | Both Rust configurations passed 100 active tests each. VFR, Qt parity and the native-audio, audio and PCM scenarios passed. Export Settings tests used simulated input. |
| 1.0.0-rc.4 | Hosted Windows | AAC tail and preflight tests passed. A queue path assertion failed and was corrected. The report does not establish a complete Windows package pass. |
| [0.12.0 release candidate 2](RELEASE_NOTES_0.12.0.md) | Linux and Windows | All 18 stream-copy scenarios passed on both platforms. Windows retests covered HEVC preview, local and mapped exports, collisions and marker labels. |

## Coverage still needed

Check physical GPUs and drivers, audible playback, mixed DPI, native file
pickers and long camera projects on both platforms. Include legacy hardware,
real-camera VFR and 240 fps footage, removable drives and exFAT.
Use the [maintainer checklist](MAINTAINER_TESTING.md) for regression runs
or [submit a compatibility report](TESTING.md#submit-a-compatibility-report).

The [earlier matrix](https://github.com/bugrakoc/SpoolCut/blob/030c0c7564ccd5cb7c22145d26c20f2d5f2527f5/docs/COMPATIBILITY.md)
records older renderer, platform and camera tests.

## Recording a result

Include the exact SpoolCut version, OS and session, GPU, actual preview
renderer, package method, what was tested and a link to the original report
or CI run. Use **Unknown** for missing details. Retain older results when a
newer build changes the outcome.
