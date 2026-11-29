# Lossless playback speed

## Supported combinations

Right-click a timeline clip and choose **Playback speed**. The initial
presets are 0.5×, 1× and 2×. A project can contain several instances of
the same source at different speeds. Clips with audio keep 1× playback.
Start a separate timeline for video-only clips.

Video-only editing accepts progressive H.264 or HEVC with a verified
constant frame clock and matching decoder configurations in MKV, MP4
or MOV. Retimed timelines export to MKV, MP4 or MOV. 2× is available
within the verified decoder level limits and conservative ceilings of
120 effective fps and 12 Mbit/s for the largest packet at the effective
frame cadence. Streams with fixed codec timing or HRD, incompatible
SEI, in-band parameter sets, variable frame rate, ambiguous timestamps
or an incomplete final frame are rejected. Existing audio-backed 1×
timelines use the 0.5.0 compatibility rules.

## Engineering findings

- Dividing PTS, DTS and duration alone is insufficient across clip joins.
  Reordered GOPs at different speeds can overlap their decode clocks,
  and muxers can infer a frame duration from the original stream.
  SpoolCut verifies the source frame grid, gives all stages a common
  decode lead and sets the final presentation and decode durations.
- MPEG-4 and QuickTime output use a finer clock than the bundled
  Matroska muxer. Matroska presentation timestamps round to milliseconds.
  VUI, codec configuration and compressed payloads are preserved.
- Compatible mixed-rate sources are supported when their decoder
  configuration and presentation properties match. An equal effective
  frame rate is insufficient. Ordinary encodes at different rates can
  carry different VUI and remain incompatible.
- In a 48 kHz AAC fixture, halving compressed timestamps changed the
  reported duration but preserved the decoded sample count and sample
  rate. PCM stream copy with a requested higher output rate kept its
  original rate. Speed changes are limited to video-only footage.
  SpoolCut keeps audio tracks on every audio-backed timeline.
- Generated constant-rate H.264 and HEVC fixtures exercised MP4, MOV
  and MKV, including B-frames, fractional rates and a nonzero edit-list
  start. The regression suite checks decoded frames, packet hashes,
  timing, long fractional timelines, incompatible inputs and the editor.
  VLC and hardware playback are part of maintainer validation.

See the [maintainer checklist](MAINTAINER_TESTING.md) and
[roadmap](../ROADMAP.md) for candidate validation and the preserved 0.5.0
checkpoint. Timing references include the
[FFmpeg bitstream filter documentation](https://ffmpeg.org/ffmpeg-bitstream-filters.html#setts)
and the [Matroska timestamp specification](https://www.rfc-editor.org/rfc/rfc9559.html#section-11).
