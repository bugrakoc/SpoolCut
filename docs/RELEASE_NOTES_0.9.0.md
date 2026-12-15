# SpoolCut 0.9.0

SpoolCut 0.9.0 brings group editing, timeline markers, and customizable
keyboard shortcuts to the lossless editing workflow. The maintainer approved
0.9.0-rc.3 for stable publication on 2026-12-16.

- Select multiple clips with Ctrl or Shift and move contiguous or disjoint
  selections with live previews. Related Media Bin items and timeline clips
  highlight together.
- Press M to add a named, colored marker and open the collapsible marker list.
  Projects retain markers, and timeline rate changes preserve their frame positions.
- Use Save As to continue editing a separate project file. Use Reveal file
  location in the Media Bin to find source media.
- Control playback with J, K and L, customize shortcuts, and navigate keyframes
  and clip starts independently. Inspect joins and toggle audio waveforms.
- Choose exact timeline rate presets through 240 fps for eligible media.
  Existing video stream-copy constraints and audio export policies apply.

## Qualification and limitations

The [rc.3 qualification report](https://github.com/bugrakoc/SpoolCut/blob/v0.9.0/docs/0.9.0-rc.3-QUALIFICATION.md)
records automated Linux and Windows package checks, Linux editing checks,
and synthetic 240 fps export coverage. Reverse preview stalled on the
tested 4K HEVC footage in both rc.2 and rc.3. Long-GOP reverse preview
can advance unevenly. Interactive Windows coverage for the new controls,
physical desktop and audio acceptance, and real-camera 240 fps export
remain unverified.
