# SpoolCut 0.11.0

SpoolCut now saves recovery snapshots of unsaved edits, even if you haven’t named your project yet. After an interruption, choose **Restore** to open an unsaved copy, **Discard** to remove the snapshot, or **Decide later** to keep it in **File → Recover Projects**. Save the restored copy under a new name.

## Project files and editing

- New projects use `.spoolcut` with the same JSON format. You can open existing `.spoolcut.json` files without renaming them. **Save** keeps the current filename. **Save As** and CLI `save-as` refuse to overwrite an existing destination.
- **File → Recent Projects** remembers up to ten paths. Use **Locate** to reconnect a moved project or **Forget** to remove an entry.
- **Edit → Undo History** lets you return to a retained editing state. Editing from an earlier state clears the redo branch.

The editor checks for changes once a minute. Edits since the last successful snapshot can be lost. Running editors and interrupted sessions share ten recovery slots. If all are occupied, autosave pauses for new sessions until a slot becomes available. Regular saves are still important.

## Downloads

Choose the Linux x86-64 AppImage or Windows 11 x86-64 portable ZIP. Both include FFmpeg, FFprobe and libmpv. Matching source archives and SHA-256 checksums are available below. No OS file association is installed.

## Testing and limitations

The Linux release candidate passed 79 tests in each Rust feature configuration, both additional fixture and parity tests, 45 timeline checks and 16 stream-copy scenarios. A forced termination test verified the recovery snapshot. Virtual X11 and Wayland playback used software rendering and muted audio. [Windows testing](https://github.com/bugrakoc/SpoolCut/blob/v0.11.0/docs/0.11.0-rc.1-WINDOWS-QUALIFICATION.md) covered recovery, original-file protection, recent projects, undo history and lossless export.

Actual power loss, physical audio, mixed DPI and some hardware configurations remain unverified. Windows desktop testing did not exhaust all recovery slots or cover every damaged snapshot and history case. Long timeline labels can overlap, and reverse preview on long-GOP footage can be uneven.
