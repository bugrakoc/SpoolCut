# Timeline frame rate and lossless retiming

Every populated timeline has a fixed nominal frame rate. Automatic mode
assigns the first successfully added clip's nominal rate and clears it when
the last clip is removed. Manual selection stays assigned on an empty
timeline. Importing a file into the media bin leaves the timeline FPS
alone. Use the toolbar to select a rate. A populated timeline shows the
proposed speeds and durations before applying a change. FPS changes and
confirmed additions that require a new FPS are single undoable edits.

In 0.9.0-rc.2 the timeline dropdown offers Automatic and fixed presets
of 23.976, 24, 25, 29.97, 30, 50, 59.94, 60, 100, 120 and 240 fps.
Automatic mode can also use verified nonstandard rates up to 240 fps.
Changing between known rates scales marker times by the exact old rate
divided by the new rate, preserving their timeline frame positions.

The project stores exact rates such as `30000/1001`, separately from
`30/1`. A compatible clip plays at timeline FPS divided by
source FPS. For example, 25 fps on a 30 fps timeline plays at 6/5× and
60 fps on a 24 fps timeline plays at 2/5×. Timeline labels show rounded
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
- A rate change requires an exact playback ratio
  from 2/5× through 2×, inclusive. The timeline stores the rational FPS
  and derives the ratio from it when opening the project, inserting a
  clip, trimming, changing FPS, and planning an export. Audio stream copy requires
  native speed. At other speeds explicitly select PCM encoding, supply
  exact-length replacement PCM or export video only. See the
  [audio controls](../README.md#audio-and-stream-selection-in-080-rc1).

## Codec level and tier

For video retiming, SpoolCut reads parameter sets with FFmpeg's
`trace_headers` bitstream filter. It obtains profile and compatibility
signaling, level, HEVC tier, coded dimensions and crop, sample format,
progressive coding flags, declared reference and reorder budgets, and
codec clock flags. A length-prefixed NAL walk verifies access-unit framing,
layer identifiers, referenced PPS and slice counts. These checks work
with FFmpeg builds that include the required demuxers, muxers and coded
bitstream filters and lack the AVC and HEVC decoders. A Matroska source
can require temporary space to inspect its demuxed video packet payload.

SpoolCut starts with the highest level and tier already present in the
timeline and tests candidates in ascending level order. At each HEVC
level it tries the original tier before High Tier. The check covers the
complete selection including the joins. It uses Annex A picture size and
dimension limits, the shortest decode and presentation intervals, slice
and tile limits, declared decoded picture buffer capacity and reordering,
minimum compression ratio where applicable, total video rate, and a
coded picture buffer bound over every window of access units at the
candidate peak ingress rate. The bit budget counts complete packets
against the VCL limit as a conservative bound. An entire packet's size
can cause a rejection even when its VCL bytes alone would fit. MP4/MOV
carry explicit decode timing. Matroska has millisecond presentation
timestamps, and verification uses the copied decode order and the
planned decode schedule for that container. Its coarser clock can
require a higher declaration than the ISO format preview.

Supported sources have one out-of-band SPS and PPS, also one VPS for
HEVC, and already conform to their encoded profile and picture syntax.
The verification envelope is progressive 4:2:0 AVC Baseline, Main, High,
or High 10 and single-layer, single-sublayer HEVC Main or Main 10. It
rejects Level 1b AVC signaling, in-band or conflicting parameter sets,
profile extensions, unsupported NAL or SEI messages, fixed codec
cadence, a nonzero hvcC average frame-rate declaration, and signaled HRD. It also rejects AVC promotions that would
tighten motion-vector or bi-prediction constraints that require
macroblock analysis to establish. The check relies on the source encoder
for unchanged coded-picture properties, including entropy data and
valid reference-picture lists. It verifies retiming against the checked
envelope and does not certify the input with the ITU reference decoder.

The only coded header fields changed are AVC SPS `level_idc`, HEVC VPS
and SPS `general_level_idc` and `general_tier_flag`, and their matching
AVC or HEVC decoder configuration record fields. Rewriting reconstructs
the parameter-set NAL's byte escaping and checks that its length remains
the same. Other decoder settings must match across sources. Export
writes the common declaration into the staged copies. Verification
compares the output decoder record to the expected rewrite and compares
every retained packet's SHA-256 hash, size, flag and order, including
metadata NALs inside packets. It also rechecks the muxed clocks before
publication. Original files and compressed pictures remain byte-identical.
The export dialog and CLI plan report promotions. The export result
reports the declaration used for the selected container. A higher level or tier
can raise the minimum playback-device requirements.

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
for release gates and planned compatibility work.

Decoder processing limits use the level tables in [ITU-T H.264 Annex A](https://www.itu.int/rec/dologin_pub.asp?id=T-REC-H.264-202408-I%21%21PDF-E&lang=e&type=items)
and [ITU-T H.265 Annex A](https://www.itu.int/rec/T-REC-H.265-202108-S/en).
