# SpoolCut 0.5.0-rc.1

- Import compatible AVC or HEVC MKV alongside MP4 and MOV, including on the
  same timeline. The media bin shows the video and audio codecs.
- Import mono or stereo 24-bit little-endian PCM. MKV and MOV exports
  preserve selected PCM samples byte for byte. Each timeline uses a single
  compatible audio configuration.
- Export AAC-LC timelines as MKV, MP4 or MOV. MKV remains the default.
  The editor explains disabled formats and the CLI enforces the same rules.
- Linux AppImages now use a distribution-neutral filename. The hosted
  package workflow tests the shared AppImage across four Linux distributions.
- Existing 0.4.0 projects continue to store and use source-specific video PTS.

## Known limits

- The two supported audio codecs are AAC-LC and 24-bit little-endian PCM.
  PCM in MP4 is disabled. Surround PCM, audio requiring sample-rate conversion,
  and cuts with unsupported priming, padding or packet side data are rejected.
- MKV sources must carry AVC/HEVC parameter sets in the decoder configuration;
  in-band parameter sets and ambiguous audio timing are rejected.
  Laced AAC and PCM can be imported when the Matroska block timestamps
  fit a continuous sample clock. The timeline still requires closed IDRs
  and matching decoder configurations.
- Matroska packet timestamps round to milliseconds. AAC exports retain
  whole AAC frames, which can leave brief gaps around joins. MP4 and MOV
  may use fragments to preserve a leading AAC offset. PCM joins
  require a continuous sample clock.

For package checksums and corresponding source, use the matching files
from the candidate build. See the [maintainer checklist](MAINTAINER_TESTING.md)
and [compatibility matrix](COMPATIBILITY.md) for the status of manual and
automated validation.
