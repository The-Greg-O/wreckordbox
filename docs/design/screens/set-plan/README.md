# Set plan

![Set plan](plan-1280.png)

Source: `../mock.html#plan-1280`.

**Behaviour**
- Opened from "Set plans" in the Tree; it replaces the List in the Library view with stacked lanes on one Running time clock above a full-width order list (no separate side transitions panel).
- Six stacked lanes share one horizontal Running time axis:
  - **Clock**: running-time ticks, total Running time and track count, and downward markers for broken (red) and rough (amber) transitions aligned down every lane.
  - **Tracks**: contiguous track blocks with position number, title where it fits, overlap crossfade notches along the bottom seam, selection highlight, and playing indicator.
  - **Intensity**: each track's measured Intensity curve (downsampled to screen resolution so 150-track, four-hour sets stay smooth), per-track mean bars, deviation wash, and the dashed Recipe target line anchored to positions. A scale switch toggles between the plan's actual Intensity band (default, with a `↓` lower-tick mark when clipped) and full `0.00–1.00`. Tracks without a measured curve draw a dashed placeholder with the `wreckordbox intensity measure` hint; Energy is never turned into a fake curve.
  - **BPM**: stepped tempo curve with delta and percentage annotations at tempo changes, coloured by severity.
  - **Key**: Camelot wheel ribbon (hues derived via `color-mix` from the existing fixed Energy and Phrase tokens, with a bottom bar distinguishing major `B` keys) above a transition move strip (`=`, `+1`, `−1`, `rel`, `par`, `diag`, `+2↑`, `−2↓`, clash badges) computed via `keyMove`.
  - **Energy**: the DJ's own 1 to 5 rating from each track's Library row using `--c-energy-1` through `--c-energy-5`; unrated tracks render as hatched empty troughs with `—` and are never guessed.
- **Running time & overlap**: Running time accounts for mixing overlap. An Overlap control in the header (default 30 s, remembered in `view.setPlanOverlapSeconds`) sets the assumed overlap per transition; where a stored transition carries `mix_out_seconds` or `mix_in_seconds`, those anchor the hand-over instead.
- **Crosshair & selection**: one vertical crosshair follows the pointer across all lanes with a clock pill and live telemetry strip (clock, local time, track, Intensity at cursor vs mean and target, BPM, Key and move, Energy). Selecting a track lights it in every lane and in the order list; selecting from the list pans zoomed lanes to reveal it.
- **Zoom & pan**: fit-all by default; zoom around the pointer (`Ctrl`/pinch + wheel) or with keys (`+`/`=`, `−`, `0` for fit) and the zoom button row (`−`, `+`, `Fit`, `2x`, `4x`). Drag or scroll horizontally to pan. When zoomed in, a compact overview strip above the clock shows the zoomed window in the full set and drags to pan. A resize handle below the lanes adjusts the Intensity lane's height (`view.setPlanJourneyHeight`).
- **Play the plan**: `Enter` or double-click on a track (in the lanes or list) loads it into the Strip's player and plays; `Space` plays and pauses as elsewhere. **Play in order** advances automatically to the next track in the plan's current order when one ends; **Prev** / **Next** step through the plan. **Audition** (on any transition row or the selected track's outgoing transition, and in the command palette) starts the outgoing track 30 s before its mix-out / overlap start and cuts into the incoming track at its mix-in point. While a plan track plays, a live playhead moves across all lanes on the set's Running time clock, the playing row is marked in the list, and clicking inside the loaded track's block seeks to that place in the track.
- **What-if edits**: drag rows, `Alt` + Up/Down, move buttons, Swap track (exchange positions or replace from the Recipe's pool), and Reset order stay local to this window (**not saved**), survive view switches, and are available in the command palette even with Library Protection on.

**States**
- Unchecked Intensity measurements (not yet compared with the audio file) are shown quietly with `…` and a header count while the view polls in the background until settled.
- Opening-track violations, missing tracks, empty plans and service errors are reported directly in the view.
- A Recipe that cannot be satisfied names the criterion in the way.
- A plan compared with what was played (after Round-trip): not drawn.
