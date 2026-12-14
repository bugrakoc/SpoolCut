# SpoolCut 0.9.0-rc.1

This testing branch starts at the 0.8.0 publication record on main
(`f700b7b`). The stable download remains 0.8.0. Use a copy of your project
when testing markers. Older readers can reject the new optional markers field.

## Editing

- Left-click or right-click a bin row to see a matching teal outline and
  diamond on its timeline instances. Clicking a timeline clip gives the
  timeline sole primary selection. Waveforms use a muted green.
- Ctrl-click toggles a clip. Shift-click selects from the primary clip to
  the clicked clip. Ctrl+Shift adds the range. Drag a selected body to move
  the group. Disjoint clips pack together in timeline order. The drop
  boundary counts only unselected clips before it. Edge trims and splits
  still affect one clip.
- Ctrl+C copies the selected cuts, Ctrl+X cuts them, Ctrl+V inserts copies
  near the playhead and Ctrl+D duplicates after the last selected clip.
  Delete removes the group. Moving retains IDs and copies get fresh IDs.
  One undo restores the entire group edit.
- Press M to mark the playhead. Edit → Markers lets you name, recolor,
  remove and visit cues. Each distinct rational time has at most one cue.
  Markers stay at absolute project times through ripple edits, reorder
  and FPS changes. Shortening the sequence can place a marker beyond
  its end. It remains saved and becomes navigable again if the timeline
  grows. Marker changes support undo and redo. Chapter export is deferred.
- Press I or choose Edit → Inspect join. Choose the join by the number
  of the preceding clip. The two static thumbnails show the last retained
  presentation before the exclusive out point and first retained presentation
  from the next in point. PTS labels use each source's own time base.
  Extraction uses a separate bounded worker. Unavailable timestamps,
  changed media and decoder failures can leave a picture unavailable.
- J shuttles backward, K pauses and L plays forward on the timeline.
  Repeat J or L for 2× and 4×. Switching direction starts at 1×.
  Reverse is silent and uses paused seeks. Decoder latency, long GOPs and
  clip loads can skip intermediate preview pictures. Use join inspection
  for static boundaries. These controls leave project rates and exports
  unchanged.
- Edit → Keyboard shortcuts lets you select a binding and press a key
  with optional Ctrl/Cmd and Shift. Resolve conflicts by moving the existing
  binding first. Reset restores defaults. Preferences live in desktop
  storage. Focused text fields keep native editing commands.

## Qualification

Local Linux checks covered timeline gestures on an isolated X11 display,
disjoint movement, duplication, range deletion, undo, shuttle direction,
marker save and undo, and the Qt 0.6.0 H.264/AAC parity test. The join
test compared both RGB images with a full sequential decode of the VFR
H.264 fixture with B pictures. The native inspector displayed frames 47
and 48 at the two-second join. Reverse crossed that join. Reopening the
editor restored a renamed and recolored marker at 3/2 seconds and a
custom B binding for Add marker. The settings dialog rejected a conflicting
L binding. The X11 check also caught a missing diamond glyph, now drawn
directly in both views.

Run the join check after generating fixtures with
`cargo test --locked join_images_match_linear_vfr_decode -- --ignored`.

The GitHub Actions candidate workflow exercises Linux and Windows builds,
packaging, fixture tests and export parity. Check its results for the
exact revision being evaluated. Hosted desktop runs do not establish
physical hardware, interactive Windows acceptance, Wayland, mixed-DPI
or broad camera compatibility. Please test shortcut persistence across
restart, marker naming and color editing, and reverse navigation across
joins with your own footage.
