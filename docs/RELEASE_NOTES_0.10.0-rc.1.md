# SpoolCut 0.10.0-rc.1

Testing branch based on main at aea0f06. Stable downloads remain at 0.9.0.
The project format and export modes are unchanged.

## Candidate checks

- Select File → Import order, then import a nested folder with duplicate
  names, Unicode paths and a broken file. Verify both directions and the
  failure list. Cancel during inspection and check that nothing was added.
- Compare bin status and Inspect compatibility before and after changing
  FPS. Check incompatible audio, mixed dimensions, preview-only sources
  and missing files. Export still checks actual selected packets.
- Move a project’s source tree. Use Find Missing Media, deliberately
  leave one name unresolved and choose between duplicate names. Try a
  replacement with invalid cuts. Verify no selected path changes on
  failure and compare saved source ticks and rational rates on success.
- Zoom in and click an offscreen marker in the list. Check its clock,
  preview and red indicator. Rename, recolor and remove independently.
  Resize the window and check the overview thumb and right-aligned
  Export. Confirm Help → About SpoolCut reports 0.10.0-rc.1.

## Local cache

GUI import and project open hash the complete file and check identity,
schema, application version and FFmpeg/FFprobe build output. Cache hits
still read the media. The inspection directory under the user cache
(XDG cache or ~/.cache on Linux, LOCALAPPDATA on Windows, then
spoolcut/inspection) holds up to 512 completed records or 256 MiB,
with a 16 MiB per-record limit. Delete it while the editor is closed
to start cold. Relink and export bypass the cache.

Hosted package tests and native input evidence are tracked separately
from physical Windows 11, GPU, audio and mixed-DPI qualification.
