# Set plan

![Set plan](plan-1280.png)

Source: `../mock.html#plan-1280`.

**Behaviour**
- Opened from "Set plans" in the tree; it is the Library view with a curve above the list.
- The solid line is each track's Intensity; the dashed line is what the Recipe asks for. The selected track's point is highlighted.
- Between rows: tempo change, key move, Intensity step, and where to mix out and in. A transition that breaks the Recipe is yellow, and the header counts them.
- Tracks can be reordered or swapped; the header counts how many the DJ moved.

**States**
- A Recipe that cannot be satisfied names the criterion in the way.
- A plan compared with what was played (after Round-trip): not drawn.

Implemented in the view shell (wbx-76):
- The JOURNEY strip uses full track durations, without inventing overlap times. Each block contains the current per-second Intensity curve. The dashed Recipe target follows the stored position targets; moving tracks leaves those targets in place. Missing durations make the time axis explicitly estimated.
- At narrow widths the whole journey stays visible; block numbers, the selected row and tooltips identify tracks. The list keeps title, artist, tempo, key and playback; transition details wrap.
- Drag a row, use Alt+Up/Down, or the move buttons. Swap exchanges positions with another planned track or replaces the selected track from the Recipe's pool. These actions are also in the command palette.
- Stored-plan editing has not landed. Changes are local what-ifs, labelled **not saved**, retained across view switches for this window's lifetime. Reset restores the as-built order. “Tracks moved” counts positions whose track differs from the original plan, including replacements.
- Broken transitions are counted once even when several rules fail. The local check covers directed key costs, key lock and detune, folded tempo and its range, Intensity steps, missing required data and required Situations. An opening-track violation is called out separately. Original reasons are shown for the as-built plan; edits show their current rule checks, without claiming a new service score.
- Mix points are shown only when the plan supplies them for that pair; the current service does not generate them. No cues are written. A missing Intensity curve stays a dashed placeholder with the `wreckordbox intensity measure` hint; an Energy fallback or stored mean is never turned into a fake curve.
