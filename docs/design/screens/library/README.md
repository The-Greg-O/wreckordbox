# Library

![Library with two lists](library-1280.png)

The view for curating and building playlists. Source: `../mock.html#library-1280` and `#library-640`.

**Behaviour**
- Clicking a playlist in the tree fills the active list. `Ctrl+\` shows or hides the second list; with it on, the tree marks the target playlist in orange.
- `Enter` adds the selected track to the target; dragging works too. `Alt+Up/Down` reorders in the target. One key swaps source and target.
- The Track Filter bar sits above the list. Active filters are outlined in the accent; "Key match" follows the loaded track.
- Keys light green or yellow against the track loaded in the player, not the selected row.
- `M` on a playlist row mutates it (see `../mutant/`).
- Wave on the player strip, or Alt+W, opens a detail waveform below the strip and pushes the lists down. Esc closes it. The existing detail renderer shows beats, downbeats, phrases and cue markers; named hot and memory cue chips seek without changing playback state. Click the detail to seek, drag it like a record to scrub, and use +/− or the wheel to zoom. The shared grid nudge and tap controls honour Library Protection.
- Drag the drawer's lower edge to choose a waveform height (140–400 CSS px, initially 240; capped at 32% of the window height, or 18% in narrow windows). Its height and open state are view preferences; it starts closed.
- Drag the tree's right edge to choose its width (150–420 CSS px, initially 186). Double-click resets. Both separators are keyboard accessible: arrows resize, Home resets, End chooses the maximum.

**States**
- One list (default) or two lists.
- A filter active or not. Filters persist across lists. A filtered list shows "n of m" plus an inline hidden count and Clear filter; playlists explain that clearing the filter enables reordering.
- Tags default to Any within each dimension and AND across dimensions; each dimension still offers Any/All. Full dimension labels stay stationary while picks appear in a reserved summary line. Count, Clear filter and Save as intelligent playlist travel together at the right.
- Energy has five inline chips: click one for a single level, then another for an inclusive range. Any resets Energy; Unrated includes tracks with no Energy.
- One Text field searches all fields; the search shortcut focuses it.
- Rows: Compact (24 px, default) or Comfortable (40 px), remembered in View preferences. Sleeves and preview waveforms fill the row height. Title and Artist share spare width two-to-one without changing saved column widths.
- A row can be selected, loaded, a Mutant, or missing its file.
- A Stick load in progress shows in the status line (`../stick/tray-1280.png`).

**Sizes**
- Full width: all default columns; with two lists the source drops date added and narrows MyTags.
- Half width (`library-640.png`): no tree (the playlist name becomes a breadcrumb), no second list, columns are title, BPM, key, Energy, time.
