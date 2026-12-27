# Maintainer regression checklist

Run this on the **Fedora KDE Wayland** desktop and the **Windows 11**
VM with the packaged AppImage and extracted portable ZIP. Use the same
candidate revision on both. A physical Windows 11 test is also welcome.
For each platform, record the package, renderer, version and result. See
the [five-minute checklist](TESTING.md) for step-by-step instructions.

## Timeline, project and queue

- [ ] Scroll and zoom across the one-minute and one-hour boundaries. Check
  elapsed hundredths on the ruler and compare with Export Settings.
  With irregular GOPs, zoom out until two visible keyframe lines would be
  under six display points apart. All keyframe lines should disappear.
  Zoom back in and check that they return together. Check snapping, keyframe
  jumps, trim handles and named markers at both scales.
- [ ] Save while paused between frames at a marker, move elsewhere and reopen.
  Compare the saved rational playhead and cuts. Also open a project from
  0.12.0 and check that the initial cursor is at zero.
- [ ] In Export Settings, enable MKV chapters, then switch to MOV and MP4.
  Check that chapters clear and disable. Edit a path rapidly while validation
  runs. A collision must block both buttons until a free name passes.
- [ ] Queue a split batch, switch projects and open **Queue**. Check the
  count. Edit a pending row, cancel, then edit and save. Check its original
  clips, queue order and metadata. Try a sibling filename and verify rejection.
  Run the queue with a late destination collision, then cancel a running job.
  Compare processed and published counts with the files and reports. Resume
  the unstarted jobs and check the final count.

## Audio timing and interactive preflight

- [ ] Test continuous and gapped AAC, previously exported files, cuts inside
  AAC packets and timelines with 1, 10, 50 and 100 joins across supported
  sample rates, frame rates and containers. Verify AAC hashes and timing.
- [ ] Use deterministic fixtures to check PCM against decoded source slices,
  exact silence placement, no artificial gaps and no cumulative drift.
  Check both WAV and video exports. Verify smoothing off and on, including
  short clips, stereo, continuous splits and unchanged export boundaries.
- [ ] Qualify on Linux and Windows, including queue edits, low disk space,
  cancellation and cleanup. Check playback, sync and reimport with SpoolCut,
  FFmpeg/FFprobe, mpv, VLC, GStreamer, Windows Media Player and independent
  editors where available. Record unverified combinations separately.
- [ ] Verify Export Settings on long, multi-source timelines on Windows and Linux. Switch
  audio modes and containers rapidly and edit metadata. Confirm no dialog
  resets, redundant source scans or repeated muxer queries. Verify changed
  sources and incompatible settings still block submission.

## Export and desktop regressions

- [ ] **DJI cover art and trimmed AAC.** Use the original DJI HEVC/AAC
  file with embedded cover art. Trim to the verified 4.280 s keyframe
  and repeat the segment twice. Select Original AAC. Export MKV, MOV and MP4, then check
  duration, packet hashes and A/V timing. The exports should contain
  one video and one AAC track. The original untrimmed cut still has
  a 32 ms AAC shortfall and should be rejected.

- [ ] **AAC export and re-import.** On Fedora, reopen the project that failed
  during “joining copied clips”, including the cut with the 46.785 s expected
  duration if it is in that project. On Windows, repeat the export whose MOV,
  MP4 and MKV could not be imported. Select Original AAC and export all three formats to new files.
  Check picture, sound, the join and the tail in VLC. In a new SpoolCut project,
  import each export and check that the bin shows **AAC-LC**. Append each one
  on its own, play across the internal join and export it again. Include
  a join where a video cut falls between AAC frames.
- [ ] **Native 24-bit PCM.** Import the exact camera MOV that produced
  “output video decoder configuration changed”. Export it by itself to MOV
  and MKV. If a second compatible PCM clip is available, trim at a safe cut
  and repeat across a join. Check video, audio and duration, then import both
  exports. Check that MP4 is disabled with a reason and that attempting to
  add AAC-LC to the PCM timeline leaves the AAC source in the bin.
- [ ] **Help links.** From the Fedora AppImage, click **Documentation**,
  **Report a Bug**, **Submit a Compatibility Report** and **GitHub Repository**.
  Each should open in the default browser. Check that the compatibility
  guide URL contains the build revision. Repeat one link on Windows.
- [ ] **Windows virtualization.** In the same QEMU Windows 11 VM, check
  **Help → System Information** for **Virtual machine (QEMU/KVM)**.
  Confirm preview still defaults to software and the report exposes no
  raw hardware identifiers.
- [ ] **Wrapped media bin filenames.** Narrow the bin until a long filename
  wraps. Select and deselect the row. Check that all lines stay readable,
  the diamond clears the text and the row height stays fixed. Widen the bin
  and repeat with a single line.
- [ ] **Marker labels.** Put a long label before another marker. Zoom out
  and pan across both. Labels must stay clear of their neighbors and the
  time scale. Zoom back in and confirm the full stored names are unchanged.
- [ ] **Windows EOF preview.** Repeat [#16](https://github.com/bugrakoc/SpoolCut/issues/16)
  with software rendering. Check the restored HEVC picture and confirm the
  smoke log reaches source-only EOF and `smoke_pass`.
- [ ] **Windows mapped output.** Repeat [#17](https://github.com/bugrakoc/SpoolCut/issues/17)
  on VirtIO and NTFS with local inputs. Verify CLI and queued MKV outputs,
  packet hashes and staging cleanup. Create a sentinel after preflight and
  confirm it survives the queued export attempt.
- [ ] **Trim at a fixed zoom.** On a multi-clip timeline, shorten a clip
  at a safe cut and extend it again. Repeat on both edges and at a zoomed
  and panned position. The time ruler must keep the same pixels per second.
  Undo and redo the trim, then check that **Fit**, zoom buttons and
  Ctrl+wheel can still change the scale.
- [ ] **Copy status.** Trigger a failed import or an incompatible timeline
  edit. Right-click the bottom status bar, choose **Copy status message**,
  and paste into a text editor. Check that the entire message is present,
  including any text clipped by the window. Ctrl+C on the timeline should
  still copy the selected clip.

## Package and editing smoke checks

- [ ] Verify the SHA-256, then launch the relocated AppImage or the freshly
  extracted ZIP from a path with spaces. Confirm **About** and **System
  Information** show the candidate version and that System Information shows the
  download's build revision. Check the icon, native picker and drag and drop.
- [ ] Check the default renderer on both platforms and repeat playback on
  Fedora with `SPOOLCUT_EGUI_VIDEO=software`. Verify **Copy Information**
  matches the report. Windows system OpenGL stays optional for the QEMU VM.
- [ ] Open a known 0.4.0 project. Verify cuts, undo and redo, playback
  across joins, then save and reopen with spaces and Unicode in the path.
- [ ] Reopen with a moved source and relink it. Repeat when a source
  disappears before playback reaches its join.
- [ ] Cancel an export after staging begins and check that no export or
  temporary files remain. Check that exporting to an existing path
  preserves that file. Try the Windows VirtIO share if available.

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
  On a retimed audio timeline, confirm that audio copy is unavailable.
  Test explicit PCM encoding and video-only export. Add incompatible audio
  or a different decoder configuration and check that the source stays
  in the media bin. For alternatives offered by the editor, inspect the
  proposed speed and duration of every existing clip, then test cancel,
  accept and undo.
- [ ] Open an older project whose clips already share one nominal timeline
  rate, and one with incompatible native rates or legacy clip speeds.
  Confirm that the first keeps its speed and cut points and the second
  gets a migration error. Open the original in the earlier version to
  confirm it is still readable.

Record each result as pass, partial, fail or skipped. For an export or
re-import problem, include the input container and codecs, FPS, clip and
cut, output container, and the copied status message.

For a local source build, run the camera regression with the supplied file:

```sh
recording=/absolute/path/to/SpoolCut-stream-0-video-hevc.mp4
python3 tests/stream_copy.py camera-retiming \
  --cli target/release/spoolcut --camera "$recording"
```

For preview validation, open the same source in the Rust editor and exercise
retimed playback, safe seeking, joins and EOF.
