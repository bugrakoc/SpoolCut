# Timeline frame rate and lossless retiming

Every populated timeline has a fixed nominal frame rate. Automatic mode
assigns the first successfully added clip's nominal rate and clears it when
the last clip is removed. Manual selection stays assigned on an empty
timeline. Importing a file into the media bin leaves the timeline FPS
alone. Use the toolbar to select a rate. A populated timeline shows the
proposed speeds and durations before applying a change. FPS changes and
confirmed additions that require a new FPS are single undoable edits.

Manual presets are 23.976, 24, 25, 29.97, 30, 47.952, 48, 50, 59.94,
60, 100, 119.88 and 120 fps. Automatic mode can also use verified
nonstandard source rates up to 120 fps.

The project stores exact rates such as `30000/1001`, separately from
`30/1`. A compatible video-only clip plays at timeline FPS divided by
source FPS. For example, 25 fps on a 30 fps timeline plays at 6/5× and
60 fps on a 30 fps timeline plays at 1/2×. Timeline labels show rounded
values for readability. Hover over a retimed clip for the exact values.

## Source timing

- **CFR.** The nominal rate must agree with every presentation timestamp
  and the exclusive end on a rational frame grid, to within a source time
  base tick. This accounts for source container quantization. SpoolCut
  verifies the actual cadence after muxing, including fractional rates.
- **Minor irregularities.** A reliable nominal rate can coexist with a
  shortened final frame or small interval deviations. The tested 25 fps
  `hev1` recording has 40 ms intervals, one 35 ms interval and a 30 ms final
  frame. At a 30 fps timeline rate each interval and the full duration
  scale by 5/6. The 25 ms retimed tail is preserved.
- **Genuine VFR.** At least three quarters of the presentation intervals
  must support the declared nominal rate. Where the muxer reports an
  average without a reliable nominal rate, a single standard rate can be
  inferred from a packet grid that also accounts for longer gaps. Sources
  without adequate evidence remain in the bin and cannot join the
  timeline. Compatible CFR and VFR can share a timeline. A conformed VFR
  clip scales its original presentation and decode intervals by the same
  exact ratio. Its measured average FPS can differ from the nominal FPS.
  Variable or irregular timing needs a usable decode timestamp at each
  selected cut and a decode clock that fits the clip.
- A rate change requires video-only footage, progressive AVC or verified
  frame-coded HEVC, and a ratio from 0.5× to 2×. The editor checks codec
  timing, HRD and SEI, a maximum effective rate of 120 fps, and the declared
  decoder level. Acceleration requires at least level 4. It screens
  sustained picture load and burst load on the planned decode clock,
  allowing one picture of lookahead. For HEVC Main and Main 10 it also
  checks the declared tier and level's bitrate and coded-buffer budget.
  AVC and other HEVC profiles keep the conservative 12 Mbit/s estimate.
  Audio-backed clips retain their native rate on separate timelines.

## Codec and output compatibility

The editor checks configuration and stream properties independently of
the container tag. It accepts AVC and HEVC in MP4, MOV and MKV, including
`avc3` or `hev1` sources with complete out-of-band parameter sets. In-band
parameter sets anywhere in a stream are rejected. MP4 and MOV output
uses verified `avc1` or `hvc1` configuration. AAC-LC and compatible
24-bit PCM remain at their original rate. MP4 output is disabled for PCM.

Stream copy stages selected packets and supplies timestamps to the muxer.
Verified CFR uses the frame clock. Variable timing uses individual
presentation and decode timestamps, scaled from the source time base to
the planned clock. A common decode lead lets video-only joins preserve
decode order and valid composition offsets. Verification checks encoded
payloads, codec configuration, unique presentation times, and tail
duration before publication. Matroska uses millisecond timestamps with
the supported muxer. MP4 and MOV use finer clocks and carry decode timing
explicitly. Tests compare decoded frame hashes and seek results.

## Older projects

Projects from 0.4.0 or 0.5.0 infer a rate only if the clips can retain
their native playback. Projects from 0.6.0-rc.1 infer a rate only if their
previous clip speeds produce one common effective rate and still pass the
stream safety checks. SpoolCut reports a migration failure when a common
rate is impossible. Use the previous version to open the original
project. Opening or planning a project leaves the original project file
on disk. An explicit save writes an accepted migration in the new format.

See the [maintainer checks](MAINTAINER_TESTING.md) and [roadmap](../ROADMAP.md)
for the release gates and future VFR and audio retiming work.

Decoder processing limits use the level tables in [ITU-T H.264 Annex A](https://www.itu.int/rec/dologin_pub.asp?id=T-REC-H.264-202408-I%21%21PDF-E&lang=e&type=items)
and [ITU-T H.265 Annex A](https://www.itu.int/rec/dologin_pub.asp?id=T-REC-H.265-201304-S%21%21PDF-E&lang=e&type=items).
