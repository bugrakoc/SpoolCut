# SpoolCut 0.9.0-rc.2

This candidate follows [rc.1](RELEASE_NOTES_0.9.0-rc.1.md) and its
source-highlight fix at `3013ab1`. The stable release remains 0.8.0.
Use a project copy for testing since older readers may reject markers.

## Editing changes

- **View → Markers** toggles a resizable panel at the bottom of the Media
  Bin. Press M to add a cue. **View → Audio waveforms** controls waveforms
  independently of thumbnails. Both choices are desktop preferences.
- Keyframe lines extend across the clip artwork with a translucent stroke.
  Trim grips run along the two edges. Dragging a bin item shows a copy of
  the row and requests a copy cursor over a valid insertion slot.
  Group moves show the clip count and proposed order directly, so disjoint
  selections no longer animate across one another.
- **Edit → Keyboard shortcuts** groups bindings into three columns.
  Left and Right jump to verified keyframes. Alt+Left and Alt+Right jump
  to the previous and next clip starts, skipping the current boundary.
  The exclusive end has no picture. Existing rc.1 keyframe and secondary
  redo bindings migrate to the renamed actions.
- Choose **Automatic** or a fixed [timeline rate](LOSSLESS_SPEED.md).
  The confirmation dialog previews speed and duration changes. Markers
  retain their frame coordinates, including fractional positions, when
  changing the rate. For example, frame 48 moves from 2 s at 24 fps to
  1.6 s at 30 fps. Ripple edits and reorder still preserve marker times.
  Returning to Automatic also rescales markers when both rates are known.
- Reverse shuttle skips repeated requests for the same paused frame,
  checks the playhead more frequently and allows libmpv to skip decoder
  preroll during reverse seeks. Reverse remains silent and seek-based.
  Long GOPs and high resolutions can still limit preview cadence.

## Qualification

The maintainer reported passing rc.1 Linux editing, shortcut persistence,
group transactions, join inspection with missing media, timeline resizing,
playback direction changes, shuttle steps, audible playback and A/V sync.
The maintainer tested rc.1 on an RTX 4070 Ti running Fedora 44 with KDE
on Wayland and reported choppy reverse playback. That finding and the
marker retiming failure prompted rc.2 changes.

Local rc.2 checks used synthetic fixtures and an isolated Linux X11
display with software rendering and muted playback. The marker navigation
check reached frame 48 at 1.600 s after confirmation, then Alt+Right and
Alt+Left reached the next and previous clip starts. The desktop smoke
test failed on HEVC with the system libmpv reporting no active video
decoder. It passed with the codec-enabled packaged libmpv.

Rust tests with and without default features, the VFR join-image comparison,
Qt 0.6.0 H.264/AAC parity, and the audio, speed and rational-rate CLI
regressions passed. The rational suite checks AVC packet hashes and
timestamps in MP4, MOV and MKV for native 240 and 120 to 240 fps, plus
decoded MP4 frames and a 240 to 120 fps case. Use a libx264-enabled
FFmpeg to generate the fixtures. Codec, audio and speed limits still apply.

Windows, native Wayland, physical audio, reverse smoothness on the reported
RTX 4070 Ti and real high-rate camera media remain unverified for rc.2.
