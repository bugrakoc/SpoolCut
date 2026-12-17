# SpoolCut 0.10.0

SpoolCut 0.10.0 improves media management and timeline usability without changing its lossless video export policy. The maintainer approved rc.2 for stable publication on 2026-12-17.

## Changes

- Ordered multi-file import and recursive folder import, with responsive inspection, cancellation and individual file failures.
- Media Bin compatibility indicators and an inspector explaining stream and timing constraints.
- Find Missing Media searches moved folders, disambiguates duplicate filenames and validates selected replacements atomically before updating a project.
- Bounded persistent media inspection cache with source-change detection, checksummed records and safe recovery. Export and relink still validate the actual media.
- Clicking a marker seeks to its exact timeline position; marker rows retain accessible pencil and delete controls at narrow widths.
- Wider timeline overview scrollbar, zoom-aware thumb and red playhead indicator.
- Right-aligned Export, matching Save/Save As icons, and an About dialog with version, app artwork and repository link.
- Retiming-aware export settings: native-speed timelines hide audio encoders, retimed timelines default to video-only lossless copy and permit explicit audio encoding. PCM replacement remains available where applicable.

## Qualification and known limitations

The [rc.1 qualification](https://github.com/bugrakoc/SpoolCut/blob/v0.10.0/docs/0.10.0-rc.1-QUALIFICATION.md) and [rc.2 qualification](https://github.com/bugrakoc/SpoolCut/blob/v0.10.0/docs/0.10.0-rc.2-QUALIFICATION.md) record Fedora, hosted Linux and Windows package checks, all 17 shared stream-copy scenarios and Qt 0.6.0 CLI comparisons. The separate Windows 11 VM qualification of rc.2 additionally verified persistent cache reuse, corruption and stale-content recovery, record and size eviction, invalid batch relink rollback, exact cut and marker preservation, successful retry, and an actual GUI export with all 96 selected H.264 packet hashes preserved in order. The maintainer authorized stable publication after reviewing qualification.

Known minor issues: very long timeline ruler labels may overlap adjacent labels; the marker list itself remains usable. Reverse long-GOP preview can be uneven. Native default-browser launch, physical text input and audio, external Explorer drag/drop, mixed DPI, and some hardware configurations remain incompletely verified. Distinct-backend cache invalidation and mixed-speed GUI coverage were not independently repeated in the Windows VM; automated and Fedora coverage exists. Project files retain the existing JSON extension; the dedicated .spoolcut migration is planned for 0.11.0.

Linux x86-64 AppImage and Windows 11 x86-64 portable ZIP include FFmpeg, FFprobe and libmpv. Download the matching SHA-256 checksums and corresponding source archives from the release assets.
