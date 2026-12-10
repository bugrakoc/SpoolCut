# SpoolCut 0.7.0-rc.3

This candidate continues [PR #12](https://github.com/bugrakoc/SpoolCut/pull/12)
and implements the follow-up scope from the [rc.2 independent
audit](0.7.0-rc.2-INDEPENDENT-AUDIT.md). SpoolCut 0.6.1 remains the
published stable release.

## Changes

- POSIX source identity checks open files in nonblocking mode and check the
  opened handle. A FIFO replacing a media path no longer makes the thumbnail
  worker wait for a writer during shutdown. Other filesystem operations
  can still stall on an unresponsive filesystem.
- Deleting clips from a recovery timeline validates the remainder. Clips
  that still need repair remain available for further deletion and for undo
  and redo. A failed legacy cut preserves the clipboard.
- Starting or resuming timeline playback checks every referenced source.
  Observing a replacement at a preview or editing boundary keeps that
  source unavailable until explicit relink. Periodic refresh continues
  while the editor is idle.
- Saving records detected replacements and their original cut clocks
  when available. Reopening the project retains the relink requirement
  in the editor and CLI. Relative source paths still resolve against the
  project folder, including after relocation. Older project files open
  as before. Older SpoolCut versions may reject files containing the new
  recovery fields.

The project records confirmed replacements at save time. Replacements made
after the last save or while SpoolCut is closed can still be accepted on
reopen when the project has no saved change marker. SpoolCut does not store
portable media fingerprints. Export continues to validate selected packets,
source timing, codec compatibility and the staged destination independently.

## Qualification

The [rc.3 qualification report](0.7.0-rc.3-QUALIFICATION.md) records
regression results, CI and package evidence, and remaining release gates.
Stable release requires independent review and maintainer approval.
