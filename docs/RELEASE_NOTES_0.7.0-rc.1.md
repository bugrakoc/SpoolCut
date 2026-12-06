# SpoolCut 0.7.0-rc.1

Release candidate prepared for Linux x86-64 AppImage and Windows 11
x86-64 portable ZIP qualification. Not a published or stable release.
The current published stable version remains 0.6.1.

## Changes since 0.6.1

- Magnetic single-track timeline: live clip displacement and insertion,
  both ripple trim edges, validated cut-point snapping, edge autoscroll,
  cancellation and one undoable commit per successful gesture.
- Asynchronous, bounded video thumbnails for visible intervals, with
  placeholders, reuse, cancellation and a visibility toggle. Decorative
  animations can be disabled independently of functional feedback.
- Broader verified video-only CFR/VFR timing compatibility and exact
  rational timeline mapping. Missing probe DTS in MP4/MOV can be
  recovered only when the independent ISO sample clock agrees with
  packet evidence. Unsupported or contradictory timing is rejected.
- Export Settings before the native Save As picker: compatible MKV, MP4
  and MOV choices, disabled-format reasons, remembered compatible
  selection and output resolution, frame rate, codecs and duration.

Video and audio remain stream-copy-only. The timeline remains single-track
and gapless. The supported video-only retiming range is unchanged
(0.4x–2x); there is no audio speed-change encoding in this milestone.
Output verification and no-overwrite publication remain in place.

## Qualification before the version bump

Evidence relates to commit
`69f9f4d4f48e6c14fbbe9ca95a83ad8487d02d59`, which reported 0.6.1.
The maintainer accepted the implementation on Fedora KDE with an RTX
4070 Ti. The supplied reports dated 2026-12-06 record:

- Fedora 45 isolated X11/llvmpipe on legacy hardware: tested CFR/VFR
  thumbnails, rate/trim updates, stale results, cache and worker limits,
  decode failure, and native timeline interaction. The prior thumbnail
  oracle used proportional source time; the audit identified an
  untested conformed-CFR discrepancy (M-01).
- POSIX fault injection: 12 mixed-container outputs, two successful
  missing-DTS recoveries, and four expected timing rejections without
  publication. The tests used archived codec-enabled FFmpeg/FFprobe
  7.1.5 after system fixture-generation limitations.
- Windows 11 QEMU: 17 CLI regression cases passed, with relocated
  package smoke, native reorder/trim/clipboard, missing-media relink,
  export dialog cancellation and MP4/MKV export. Original DJI Action 4
  footage retained selected compressed packet hashes across six outputs.
  The maintainer manually confirmed media-bin drag insertion.
  Software rendering and muted playback were used for automation.

These results are not a CI or native acceptance result for a newly
versioned rc.1 package. Rebuild and rerun the existing package workflow
on the exact candidate commit; verify artifact checksums and revision.

## Known limitations and release gates

The integrated source audit found no critical or high-severity issues,
but identified follow-up hardening required before stable 0.7.0.
The following are intentionally not fixed by rc.1:

- M-01: thumbnails can select the wrong picture for certain quantized
  CFR source clocks.
- M-02: normal exit during an active thumbnail decode lacks a guaranteed
  worker join and child cleanup.
- M-03: some committed-edit paths do not apply the same selected-interval
  checks as insertion/trim/split; export independently revalidates.
- M-05: replacing a source at the same path can leave preview/editing
  metadata stale until relink; export checks source identity.
- L-01: unexpected thumbnail worker disconnection lacks complete recovery.

All five are scheduled for rc.2, with deterministic regressions and
cross-platform qualification. M-04 is a safe workflow limitation:
a full source interval may be rejected even if a later subinterval
could safely be used. Source In/Out selection is planned for 1.1.0.
L-02 (per-sample duration verification) and L-03 (deterministic
preflight) are scheduled for 0.8.0; any proven lossless correctness
defect remains a stable-release blocker.

Further Windows native held-drag, cancellation/autoscroll, retimed
thumbnail, HiDPI, Explorer-drop, audible playback, physical OpenGL
and native MOV export checks remain outstanding. Controlled performance
comparison, broader original camera VFR coverage and other pending
qualification in the roadmap are not claimed complete. Consult
[ROADMAP.md](../ROADMAP.md) and the [compatibility matrix](COMPATIBILITY.md)
for scope and remaining work.

Do not tag or publish until the maintainer explicitly approves.
