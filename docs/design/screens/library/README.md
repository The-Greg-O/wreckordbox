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
- A filter active or not. A filtered list shows "n of m".
- A row can be selected, loaded, a Mutant, or missing its file.
- A Stick load in progress shows in the status line (`../stick/tray-1280.png`).

**Sizes**
- Full width: all default columns; with two lists the source drops date added and narrows MyTags.
- Half width (`library-640.png`): no tree (the playlist name becomes a breadcrumb), no second list, columns are title, BPM, key, Energy, time.
