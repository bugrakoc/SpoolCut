# Maintainer regression checklist for 0.6.0-rc.4

Run this on the **Fedora KDE Wayland** desktop and the **Windows 11**
VM with the packaged AppImage and extracted portable ZIP. Use the same
candidate revision on both. A physical Windows 11 test is also welcome.
For each platform, record the package, renderer, version and result. See
the [five-minute checklist](TESTING.md) for step-by-step instructions.

## Package and diagnostics

- [ ] Check the package SHA-256 against the accompanying checksum. Move
  the AppImage or extract the ZIP to a fresh path with spaces. Launch without
  the development toolchain on PATH. Check the launcher or taskbar icon,
  window controls, native file picker and drag and drop.
- [ ] Open **Help → System Information** before loading media. Confirm the
  app version and build revision match the candidate. Qt, libmpv, FFmpeg and
  FFprobe should have versions. Missing hardware, display or renderer details
  should read **Unknown or unavailable**. Check the privacy notice.
- [ ] Play a clip and reopen the dialog. On Fedora, confirm OpenGL is active
  on the NVIDIA setup and the OpenGL renderer and version agree with the
  context. On Windows, confirm the default is software and the OpenGL
  fields are unavailable. Check that a hardware GPU can still be listed
  with software preview. The VM can identify itself as virtualized.
- [ ] Compare the visible report with clipboard text after selecting **Copy
  Information**. Confirm clipboard contents only change when copied.
  Inspect for personal filenames, paths, user and host names, hardware
  identifiers, addresses and raw tool output. Close the dialog immediately
  after opening it once, reopen it and ensure it still collects normally.
- [ ] Follow the Help links. Check the testing guide on the candidate
  revision and confirm the issue form appears after merging. Verify the
  reporting instructions lead to the pinned discussion after enabling it. Confirm About shows the same version.
- [ ] On Fedora, repeat with `SPOOLCUT_QT_PREVIEW=software` and check for a
  stable picture with no white fade. On Windows, try OpenGL only where the
  graphics driver can provide it or record the opt-in test as skipped.
  Check the dialog at typical display scaling and at 150% or 200% as
  available. Test a mixed-DPI move if you have two suitable displays.

## Editing, preview and export

- [ ] Do all eleven [basic checks](TESTING.md#test-spoolcut-in-five-minutes)
  with two compatible clips. Include the known HEVC recording on Windows
  and, on Fedora, the project that previously failed with 46.795 s vs
  46.785 s. Verify picture, sound and tail duration in VLC or another player.
- [ ] Play through several joins in the default renderer. Note stutters
  or glitches and retest the known joins in Fedora software preview.
- [ ] Reopen a known 0.4.0 project and confirm its clip order and cuts. Save
  and reopen paths with spaces and Unicode. Compare expected and exported
  content across joins.
- [ ] Repeat with a compatible MKV and MP4 or MOV on one timeline. Check
  that AAC-LC appears in the media bin. Export as MKV, MP4 and MOV, then
  verify picture, sound and joins in VLC or another regular player.
- [ ] Import your native 24-bit PCM MOV and another compatible PCM clip.
  Trim at a safe video cut and play through a join. Export to MKV and MOV.
  Confirm that MP4 is disabled with a reason and that adding an AAC-LC
  clip to the PCM timeline is rejected while both items stay in the bin.
- [ ] Rename a source while the project is closed, then reopen. Confirm
  the missing styling in the bin and timeline and the relink message in
  preview. Relink and confirm the existing window resumes playback.
  Repeat with a source that disappears before playback reaches its join.
- [ ] Cancel an export after it starts and confirm that no final output or
  staging files remain. Attempt export to a pre-existing destination and
  confirm the existing file is preserved. On the Windows VM, repeat export
  to the previously tested VirtIO share if available.


## Timeline FPS, video-only retiming and VFR

- [ ] Import the supplied HEVC Main 10 `hev1` MP4. The media bin should
  show nominal 25 fps and irregular timing. Add it to an empty timeline
  and confirm the native duration is 46.785 s. Change the timeline to 30 fps
  and confirm it shows 1.2× and variable timing. Scrub and seek near the end,
  then export MKV, MP4 and MOV. Check about 38.988 s, correct playback
  through the final frame and no audio track. Trim at a safe cut, then
  play and seek across a join with a compatible native 30 fps clip.
- [ ] Start a new project and import two sources. **Auto FPS** should
  remain unassigned. Append one, check the assigned FPS, remove it and
  check that automatic FPS clears. Repeat with a manual FPS and confirm
  that it stays selected when the timeline becomes empty.
- [ ] On Fedora KDE Wayland and Windows 11, open the original
  `SpoolCut-stream-0-video-hevc.mp4`. Try 48 and 50 fps on separate
  video-only timelines. Confirm 1.92× and 2.00×, respectively. Review
  the declaration in Export format, export MP4 and MOV, and inspect the
  output VPS/SPS with FFmpeg `trace_headers`. For an accepted Level 5.1
  High Tier export, both level IDs should be 153 and both tier flags
  should be 1. Record any rejection and its reported interval, buffer,
  or header constraint.
- [ ] Add a compatible native-speed clip to the promoted timeline. Verify
  playback and seeking across the join and export MKV as well as MP4.
  Compare decoded frame hashes or video packet SHA-256 hashes in order.
  Check cancellation leaves no output file and that any existing target
  stays intact.
- [ ] Conform 60 fps footage to 24 fps and 25 fps. Verify the displayed
  0.4× and approximately 0.416667× speeds, save, reopen, and confirm the
  rate, cut points and timing persist.
- [ ] Use a compatible video-only CFR source at 25 fps. Change the
  populated timeline to 30 fps and check the 1.2× speed and shorter
  duration in the confirmation. Cancel once and verify the clips are
  unchanged. Accept, then undo and redo. Include fractional FPS and
  B-frames in a second check if available.
- [ ] Check the retimed label and exact fractions in its tooltip. Scrub,
  split, trim, reorder and copy/paste. Seek and play across retimed joins.
  Save, reopen and relink a moved source. Confirm the rate and source cuts.
- [ ] Export retimed MKV, MP4 and MOV. Compare playback, seeking and
  duration in your normal player. Where compatible footage is available,
  join clips with different original rates on one timeline and verify
  that the result has the selected cadence.
- [ ] Try compatible video-only VFR at its nominal FPS and at a different
  FPS. Check native and retimed playback and preserved variable intervals.
  Confirm that changing audio-backed playback speed is rejected. Add incompatible audio
  or a different decoder configuration and check that the source stays
  in the media bin. For alternatives offered by the editor, inspect the
  proposed speed and duration of every existing clip, then test cancel,
  accept and undo.
- [ ] Open an older project whose clips already share one nominal timeline
  rate, and one with incompatible native rates or legacy clip speeds.
  Confirm that the first keeps its speed and cut points and the second
  gets a migration error. Open the original in the earlier version to
  confirm it is still readable.

The independent [0.5.0-rc.1 checklist](https://github.com/bugrakoc/SpoolCut/blob/73f64960bc1d80ae17492e7fd7b424d101ee1675/docs/MAINTAINER_TESTING.md)
is available on the preserved checkpoint.

For a local source build, run the camera regression with the supplied file:

```sh
recording=/absolute/path/to/SpoolCut-stream-0-video-hevc.mp4
python3 cpp/tests/stream_copy.py camera-retiming \
  --cli build/spoolcut --core-tests build/spoolcut-core-tests --camera "$recording"
SPOOLCUT_HEVC_REGRESSION="$recording" SPOOLCUT_QT_PREVIEW=software \
  build/cpp/desktop/spoolcut-desktop-tests cameraRetimedPreview
```
