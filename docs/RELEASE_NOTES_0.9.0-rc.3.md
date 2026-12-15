# SpoolCut 0.9.0-rc.3

This testing candidate builds on [rc.2](RELEASE_NOTES_0.9.0-rc.2.md).
The stable release remains 0.8.0. Use project copies when testing.

## Changes to try

- Choose **Save As…** in File or the toolbar, or press Ctrl+Shift+S.
  Pick a new filename. Existing files are protected. After success,
  Save updates the new project. Cancelling or failing leaves the original
  project active. The format remains SpoolCut JSON.
- **Save Copy…** now defaults to Ctrl+Alt+Shift+S. A copy of an already
  saved project leaves its active path unchanged. Custom bindings take
  precedence during migration. Check **Edit → Keyboard shortcuts** for
  the free combinations assigned in case of conflicts.
- **View → Markers** starts off on fresh profiles. Existing settings
  persist. Press M to place a marker and open the list. Fold the list
  with its header. Change color, edit the name or use the trash button
  on one row. Double-click the name to seek to the marker.
- Select long filenames in the Media Bin and check the diamond alongside
  wrapped text. Right-click **Reveal file location** to show the source
  in the file manager. If selection is unavailable, the editor requests
  the containing directory.
- With timeline animations enabled, drag adjacent or disjoint clips.
  The group and displaced clips should move into the proposed order.
  Escape cancels. One Undo restores a committed group move.
- The packaged guide uses the Cargo version. The Linux and Windows
  workflows check the guide in each extracted package.

See the [roadmap](../ROADMAP.md#release-candidate-hardening--090-rc3)
for the original rc.2 evidence and remaining qualification gates.
