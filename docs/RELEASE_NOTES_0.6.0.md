# SpoolCut 0.6.0

SpoolCut 0.6.0 adds fixed timeline frame rates and lossless video-only retiming. It also improves compatibility with camera recordings and exports that contain AAC-LC or 24-bit PCM.

## Editing and export

- Set one nominal FPS for the timeline, automatically or manually. The editor previews changes to clip speeds and durations and supports undo and redo. Compatible older projects retain their source cuts when migrated.
- Conform compatible video-only footage at exact playback ratios from 0.4× to 2× while keeping the compressed picture packets byte-identical. Supported variable frame intervals scale proportionally. The timeline shows the source rate, target rate and playback speed.
- SpoolCut can raise AVC or HEVC level and HEVC tier within its verified limits. It checks the whole video-only timeline before changing the decoder configuration. A real HEVC Main 10 recording was verified at 30, 48 and 50 fps.
- Import compatible AVC and HEVC in MKV, MP4 and MOV, including eligible `avc3` and `hev1` sources with complete out-of-band decoder configuration.
- Export AAC-LC to MKV, MP4 and MOV and mono or stereo 24-bit little-endian PCM to MKV and MOV. Trimmed DJI AAC exports with short gaps at safe cuts can be re-imported and exported again. ISO exports verify the last AAC frame against the fragment table when FFprobe omits its duration.
- Scroll horizontally in the media bin, trim without changing the timeline scale, and copy complete status messages from the status bar. AppImage Help links open in the host browser.

## Compatibility and known issues

Audio stays at its original playback speed. SpoolCut requires compatible stream configurations and validated video timing. Some reordered Matroska footage requires the original MP4 or MOV.

The maintainer verified smooth playback and audible audio with real HEVC and 24-bit PCM footage on Fedora with an NVIDIA RTX 4070 Ti. The compatibility matrix records additional test coverage.

Work deferred to 0.6.1 includes investigating incorrect In/Out marker updates on the second timeline instance of the same recording after trimming the preceding instance, QEMU virtualization detection, and remaining Windows OpenGL and clipboard checks.

See the [timing guide](LOSSLESS_SPEED.md), [compatibility matrix](COMPATIBILITY.md) and [maintainer checklist](MAINTAINER_TESTING.md).
