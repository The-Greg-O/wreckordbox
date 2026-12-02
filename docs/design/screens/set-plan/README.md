# Set plan

![Set plan](plan-1280.png)

Source: `../mock.html#plan-1280`.

**Behaviour**
- **Set view** is shared between draft **Set plans** and ordinary Library playlists.
  - Draft Set plans live at the top of the **Playlists** section in the Tree inside a collapsible **"Set plans"** group (collapsed state remembered in the session, hidden entirely when there are no plans). Each draft row shows a dashed draft mark, track count, tooltip with the full name, middle-ellipsis for long shared prefixes, and a context menu (**Open the playlist** when saved, **Rename**, **Save as playlist…**, **Delete** with confirmation). A draft saved as a playlist displays a quiet `saved` mark beside its name.
  - Saving a plan as a playlist defaults the folder to the last folder saved into, else the first folder containing "set" (case-insensitive), else top level directly under the Set plans group, then scrolls the Tree to the new playlist and selects it.
  - Ordinary Library playlists gain a **List | Set** switch in their heading (remembered per playlist for the session, also reachable by shortcut and command palette). Intelligent playlists and All Tracks do not get the switch. A playlist created from a Set plan carries a small mark in the Tree, opens in Set view by default, and retains its Recipe target line in the Sidecar. From a playlist's Set view, **Plan from playlist** starts a new draft Set plan.
- **Quiet chrome & room for the set**:
  - In Set view with no track loaded, the Wave area collapses to its header strip so the lanes and order list take the height; when a track is loaded, Set view opens with a split giving lanes and order list at least 60% of the window and remembers its Wave height separately from List view (`view.setViewWaveformHeight`).
  - One compact header line: the name (with Recipe file name in its tooltip), track count, Running time, and—only when true—problems (the service's full `problems: { count, items }` count and clickable popover/tooltip of sentences, falling back to `N transitions break the Recipe` for older services or local moves), `N moved`, `not saved`, or `N unchecked`.
  - Overlap starts from the plan's own `overlap_seconds` (when present) and uses a single compact stepper (`− 45s +`). Changing it is a what-if against the plan's value, highlighting the difference and offering a one-click return button. Playlists without a plan overlap remember `view.setPlanOverlapSeconds`. Transport (**Prev**, **Next**, **Play in order**, **Audition**) uses icon buttons with tooltips and aria-labels; zoom is `− Fit +` (clicking the readout returns to Fit).
  - One clock: the order list and lanes prefer the service's per-track `start_seconds` / `wall_clock` when unchanged and match its track-start calculation locally. When a plan has `start_clock`, wall-clock time is the primary clock in the order list and lanes ruler (`7:00 pm … 9:26 pm`) with running time in the tooltip.
  - The telemetry strip shows one short line of values only when hovered or selected, and stays blank otherwise.
  - Lane gutters show the lane name and current value only (legends, ranges, key move descriptions, unrated counts and scale range move to tooltips); axis ticks are capped at three per lane.
  - The order list drops inline instruction sentences (keys live in a `?` tooltip and the command palette) and omits the static footer unless local unsaved edits exist.
- Six stacked lanes share one horizontal clock axis:
  - **Clock**: running-time or wall-clock ticks and downward markers for broken (red, only with a Recipe) and rough (amber) transitions aligned down every lane.
  - **Tracks**: contiguous track blocks with position number, title (with trailing `(Extended Mix)` / `(Original Mix)` stripped before truncating; full title in tooltip and order list), overlap crossfade notches along the bottom seam, selection highlight, and playing indicator.
  - **Intensity**: each track's measured Intensity curve (downsampled to screen resolution; loaded progressively in batches for playlists so hundreds of tracks stay smooth), a bar per track for its summary (`hardest` under version 3, `mean` under version 2), deviation wash and dashed Recipe target line when a Recipe is present. An icon scale switch toggles between full `0.00–1.00` (default for version 3) and the set's actual Intensity band (default for version 2; `↓` lower-tick mark when clipped). Tracks without a measured curve draw a dashed placeholder and show `N not measured` with a **Measure** button (no CLI command); Energy is never turned into a fake curve.
  - **BPM**: stepped tempo curve with delta and percentage annotations at tempo changes, coloured by severity.
  - **Key**: Camelot wheel ribbon (hues derived via `color-mix` from the existing fixed Energy and Phrase tokens, with a bottom bar distinguishing major `B` keys) above a transition move strip (`=`, `+1`, `−1`, `rel`, `par`, `diag`, `+2↑`, `−2↓`, clash badges) computed via `keyMove`.
  - **Energy**: the DJ's own 1 to 5 rating from each track's Library row using `--c-energy-1` through `--c-energy-5`; unrated tracks render as hatched empty troughs with `—` and are never guessed.
- **Crosshair & selection**: one vertical crosshair follows the pointer across all lanes with a clock pill and live value-only telemetry strip. Selecting a track lights it in every lane and in the order list; selecting from the list pans zoomed lanes to reveal it.
- **Zoom & pan**: fit-all by default; zoom around the pointer (`Ctrl`/pinch + wheel) or with keys (`+`/`=`, `−`, `0` for fit) and `− Fit +`. Drag or scroll horizontally to pan. When zoomed in, a compact overview strip above the clock shows the zoomed window in the full set and drags to pan. A resize handle below the lanes adjusts the Intensity lane's height (`view.setPlanJourneyHeight`).
- **Play**: `Enter` on a track, or a double-click on its row in the list, loads it into the Strip's player and plays; `Space` plays and pauses as elsewhere. **Play in order** advances automatically to the next track when one ends; **Prev** / **Next** step through the order. **Audition** starts the outgoing track 30 s before its mix-out / overlap start and cuts into the incoming track at its mix-in point. Clicking anywhere in the lanes plays the track under the pointer from that place.
- **Reordering**:
  - In a **Set plan**, drag rows, `Alt` + Up/Down, move buttons, and Swap track save through `setplans.edit` with one-level **Undo** (falling back to local what-if edits marked `not saved` with **Reset order** when the backend does not yet offer `setplans.edit`). Draft edits live in the Sidecar and work even with Library Protection on.
  - In a **playlist's Set view**, reordering uses the Library's playlist reorder command and honours Library Protection (refusing with the reason when on). **Save as playlist…** also honours Library Protection.

**States**
- Intensity method versions are never mixed. A track's current Measurement is drawn only when its method version is the plan's (a plan that names none is version 2); otherwise the track keeps the value the plan was built with, has no curve, reads `as built`, and is not counted as unmeasured.
- A plan built under an older version than the Library is now measured by says so in a notice under the header and keeps showing the values it was built with. A second notice counts the plan's tracks waiting to be re-measured with a **Measure** button (no CLI commands).
- An open Set plan follows external edits immediately via `set-plan:built`, incrementally refreshing tracks while preserving selection, scroll position, and zoom.
- External agent Library edits (such as cue removals once Library Protection is off) post a brief trace line with **Undo** in the Status line.
- Empty state of Set plans avoids CLI commands: `"Ask your assistant to build a set, or open a playlist and switch to Set."`
- Unchecked Intensity measurements (not yet compared with the audio file) are shown quietly with `…` and a header count while the view polls in the background until settled.
- Opening-track violations, missing tracks, empty plans and service errors are reported directly in the view.
- A Recipe that cannot be satisfied names the criterion in the way.
- A plan compared with what was played (after Round-trip): not drawn.

- **Order list, one line a track** (the DJ, 2026-11-29): set clock, position, title and artist, BPM, key, Energy, then **Aud.** (Audition of the transition out of this track) and Play. The transition has no row of its own: its key move, tempo and Intensity step, mix points and reasons are the Aud. button's note, and the button is coloured when the transition is rough or breaks the Recipe. Intensity and track length are read in the lanes.
