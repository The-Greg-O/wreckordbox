# Keyboard commands

> From upstream [rbxport](https://github.com/chrisle/rbxport).

[Documentation](../README.md) · [Conventions](../development/conventions.md)

This reference covers how a keyboard shortcut reaches the code that runs it,
and lists every bound action with its other entry points and what rekordbox
exposes for it. It started as the audit in #431, which found commands whose
behavior could only be reached by pressing their key.

| Area | Code |
| --- | --- |
| The key map, as rows | `src/lib/shortcuts.ts` (`BINDINGS`), `src/lib/keyPresets.ts` |
| The command registry | `src/lib/commands.ts`, `src/store/useCommands.ts` |
| Shell commands (search, master volume, Analyze Track, Sort Items) | `src/app/App.tsx` |
| Track list commands (selection, cursor, Renumber Track Order) | `src/views/browser/TrackTable.tsx` |
| Locate track loaded on deck | `src/lib/locateLoaded.ts`, `src/views/browser/TrackTable.tsx` |
| Deck commands | `src/views/player/Player.tsx` |
| EQ kill commands | `src/views/player/MixerStrip.tsx` |
| Native menu items | `src-tauri/src/menu.rs`, `src/lib/menu.ts`, `src/lib/nativeMenu.ts` |

## How a key runs a command

```mermaid
flowchart LR
    Key[keydown] --> Handler[component key handler]
    Handler -->|dispatch: key map, focus| Action[Action]
    Action --> Run[runCommand]
    Menu[native menu item] --> Run
    Other[button, script, test] --> Run
    Run --> Registry[(commands.ts registry)]
    Registry --> Owner[handler registered by the owning component]
```

An `Action` in `shortcuts.ts` is a command. The component that owns the
state the command acts on registers its handler with `useCommands` while it
is mounted. It registers in a scope when there are several of that thing:
`a` and `b` for the decks, `main` and `sub` for the main browser's and the
sub-browser's track lists. A key handler only decides whether a press is
the command: the key map, where the focus is, and which deck or list it is
for. It then calls `runCommand(action, { scope, repeat })` and swallows the
key only when the command applied. A menu item or anything else calls the
same `runCommand`, so it gets exactly what the key gets.

A handler returns false when the command does not apply right now: the deck
is empty, the list has no rows, nothing is selected to load. The key then
falls through to the webview and the OS, as an unbound key does. `repeat`
is true for a held key's auto-repeat. A command that runs once per press
(Set Hot Cue, Memory Cue, SYNC, Mute) ignores repeats; a menu item never
sends one.

rekordbox is built the same way. Its keys are `juce::ApplicationCommandManager`
command ids, and its menu bar's items are `PopupMenu::addCommandItem` calls
on the same ids, so a key and a menu item reach the same
`MainComponent::perform` [OBS static, rekordbox 7.2.19 macOS arm64,
`MainComponent::getMenuForIndex` @0x100964638].

## What rekordbox puts in its menu bar

[OBS static] rekordbox 7.2.19's menu bar outside the project/lighting
branch is File, View, Track, Playlist and Help
(`MainComponent::getMenuBarNames` @0x1009643d8). It has no Edit menu. The
command id of every `addCommandItem` call in `getMenuForIndex`, with its
Keyboard-pane name, is in
`rbxport-worktrees/parity/issue-431/values-rekordbox-menubar-command-items.tsv`
next to the main checkout. None of the deck commands, Search (7003), Volume,
Volume Down or Mute (3003-3005), or Locate track loaded on deck (b139) is a
menu item. Command b139 is referenced only by `MainComponent::perform` and
`rb::KeyMappingEditorComponent::needModifier`.

## The audit

"Entry points" lists every way into the command after #431. "Menu bar"
says whether rekordbox 7.2.19's menu bar lists the command [OBS static, see
above]. Player B's rows are Player A's with shift and run the same commands
in the `b` scope. Keys are the Export preset's.

### Browser and shell

The Track and Playlist menu items are greyed by `src/lib/menuBar.ts`, which
follows rekordbox's `ListViewer::isActiveCommand` @0x1003dc540 and
`TreeViewer::isActiveCommand` @0x10155c434: nothing is live until a track list
or the tree has been clicked (`src/lib/browserFocus.ts`), the Track menu
answers the clicked list only, and the Playlist menu the tree on that side.
The shell keeps the states (`set_menu_enabled`).

| Command | Key | rekordbox id | rekordbox menu bar | Entry points | Owner, scope |
| --- | --- | --- | --- | --- | --- |
| Search (`focusSearch`) | command + F | 7003 | no | key; clicking the search box | App, none |
| Clear Search (`clearSearch`) | esc | none (RBXport's own) | no | key | App, none |
| Analyze Track (`analyseSelection`) | shift + command + A (RBXport's own key; rekordbox's Export preset binds none) | 4000 | Track › Analyze Track | key; Track › Analyze Track (added in #431); list context menu | App, none |
| Select All (`selectAll`) | command + A | none (list built-in) | no | key | TrackTable, `main`/`sub` |
| Cursor Up, Down, Page Up, Page Down, to Top, to Bottom | cursor keys, page up/down, home, end, command + cursor up/down | none (list built-in) | no | key | TrackTable, `main`/`sub` |
| Extend Selection Up/Down (`extendUp`, `extendDown`) | shift + cursor up/down | none (list built-in: `CustomListBox::keyPressed`, #514) | no | key | TrackTable, `main`/`sub` |
| Load on Player 1 (`loadPlayer1`) | enter | none | no | key; double-click a row; drag to the deck | Player, `a` |
| Load on Player 2 (`loadPlayer2`) | shift + enter (RBXport's own) | none | no | key; list context menu; drag to the deck | Player, `b` (2 PLAYER layout only) |
| Locate track loaded on deck (`locateLoaded`) | command + L | b139 | no | key; Track › Locate track loaded on deck (#430) | TrackTable (main browser), none |
| Renumber Track Order (`renumberTrackOrder`) | unbound | 500e | Playlist › Renumber Track Order | key once bound; column header menu; Playlist › Renumber Track Order (#513) | TrackTable, `main`/`sub` |
| Import To Collection, Analysis Lock On/Off, Reload Tag, Remove from Collection, Show in Finder, Auto Relocate, Relocate (`importToCollection`, `analysisLockOn`, `analysisLockOff`, `reloadTag`, `removeFromCollection`, `showInFinder`, `autoRelocate`, `relocate`) | unbound, not in the Keyboard pane | 400f, 4012, 4013, 4003, 400b, 400d, 4014, 400e | Track › the same names | list context menu; Track menu (#513) | TrackTable, `main`/`sub` |
| Create New Playlist / Intelligent Playlist / Folder, Delete Playlist, Export a playlist to a file (*.txt / *.m3u8) (`createPlaylist`, `createIntelligentPlaylist`, `createFolder`, `deletePlaylist`, `exportPlaylistTxt`, `exportPlaylistM3u8`) | unbound, not in the Keyboard pane | 500a-500c, 5004, 5005, 5006 | Playlist › the same names | Playlist menu (#513), on the selected node; the tree menu calls the same handlers on the node it opened on | TreeView, `main`/`sub` |
| Sort Items (`sortItems`) | unbound | 500d | Playlist › Sort Items | key once bound; tree context menu on a folder or the Playlists heading (#443); native Playlist menu (#513) | App (the folder selected in the tree), none |
| Volume, Volume Down (`volumeUp`, `volumeDown`) | command + F12, command + F11 | 3003, 3004 | no | key; the master knob sets the level directly | App, none |
| Mute (`mute`) | command + F10 | 3005 | no | key | App, none |
| Smaller Interface, Larger Interface, Reset Interface Size (`uiScaleSmaller`, `uiScaleLarger`, `uiScaleReset`) | command + -, command + =, option + command + 0 (wreckordbox's own) | none | no | key | App, none |

The interface scale commands move `view.uiScale` one stop along
`UI_SCALES` in `src/lib/preferences.ts` (0.6 to 1.5, 1 by default) and store
it. Every window applies the stored stop as the webview's zoom when it opens
and whenever it changes (`src/lib/uiScale.ts`), so the keys are pressed in
the main window and the Preferences, Sync Manager and Log windows
follow. They work while a field has the focus. Command + 0 is Full
Browser and shift + command + 0 is a pad's clear in the Performance 2
preset, which is why the reset carries option. The webview's built-in zoom
hotkeys stay off (`src-tauri/tests/window_config.rs`).

### View shell

Only while the view shell is on (`view.viewShell` in the stored preferences,
on by default; store false to use the old layout). With it off these commands are not registered
and their keys are the deck's, as in the tables here.

| Command | Key | rekordbox id | Menu bar | Entry points | Registered by |
| --- | --- | --- | --- | --- | --- |
| Library View, Intake View, Review View, Stick View (`viewLibrary`, `viewIntake`, `viewReview`, `viewStick`) | 1, 2, 3, 4 (wreckordbox's own) | none | no | key; the view tabs in the shell's top bar | ViewShell, none |

The Export key map gives the same four keys to Player A: 1 to 3 are Set Hot
Cue A to C and 4 is 1 Beat Loop. With the shell on the views take them: the
shell hears the press first (a capture listener on the window, reading
`shellViewForKey` in `src/lib/shellViews.ts`) and stops it, so the deck
never sees it. Set Hot Cue A to C and 1 Beat Loop are then reached from the
pads and the loop control, not from a key. Shift + 1 to 4 (Player B) and
command + 1 to 3 (Clear Hot Cue A to C) are not view keys and are unchanged.
The view keys do nothing while a field has the focus or a dialog is open.

The four views are deliberately not rows of `BINDINGS`: that table is one
key map in which no two rows share a key, and it stays the old layout's
until that layout is removed (ticket #77). The Keyboard pane therefore does
not list them yet. A chord stored against `viewLibrary`, `viewIntake`,
`viewReview` or `viewStick` in the Keyboard preferences' overrides is
honoured, and an empty one takes the key away.

In Library, **Alt+W** (Option+W on macOS) toggles the detail waveform drawer;
**Esc** closes it. The Wave button on the player strip does the same thing.
These keys leave text fields, dialogs and menus alone. The drawer remembers
whether it is open and its height. Its bottom separator accepts Up/Down to
resize, Home or double-click to reset, and End for the maximum height.

The tree's right separator accepts Left/Right to resize, Home or double-click
to reset, and End for the maximum width. Its width is remembered across views
and sessions; at half width the existing tree overlay takes over.

### Command palette

Shift + command + P (shift + ctrl + P on Linux and Windows), or the
Commands button in the top bar of either layout, opens the command palette
(ticket #54). It lists every entry of `src/lib/palette.ts`: every item the
native menus hold, the four views, the interface scale, Search, and the
Preferences panes the views do not show (PRO DJ LINK, Device Settings,
Backups, Keyboard). Each shows its key; one that cannot run now is greyed
with the reason. On Linux there is no native menu row, and the palette's
key handler also answers the menu's keys no other handler does: shift +
ctrl + O (Import Folder), shift + ctrl + F (Full screen), ctrl + W (Close
Window) and ctrl + Q (Quit).

Besides the menus' items, every row of the key map that runs a command is
an entry, asked of the same registration its key reaches: the decks'
commands (Play/Pause, Cue, the jumps, the pads, Player A's and Player B's
apart), the lists' movement (on the list or tree last used) and the
master's Volume and Mute. Typing matches letters in order ("prefs" finds
Preferences), best match first. An entry is greyed while the Library is
locked if it writes (the Track and Playlist edits, Analyze Track), while
there is nothing to undo or redo, and while its deck is empty; it is
checked again as it runs. In the view shell, Information Window,
Sub-Browser Window, Display Tempo slider, 1 Player, 2 Players, Simple
Player and Full Browser switch to the old layout and show that part; "Use
the view shell" comes back. Cut, Copy and Paste run the webview's own
editing actions on the field that had the keyboard, over its selection.
The palette does not open while a modal dialog has the keyboard.

### Deck

| Command | Key (Player A) | rekordbox id | rekordbox menu bar | On-screen control that calls the same function |
| --- | --- | --- | --- | --- |
| Play/Pause | spacebar | 3006 | no | PLAY |
| Cue | C (held) | 3007 | no | CUE (held) |
| Quantize | Q | 301c | no | Q button |
| Jump Forward, Jump Reverse | cursor right, cursor left | 3008, 3009 | no | jump buttons |
| Memory Cue | M | 3024 | no | the memory store button; in the shell's player there is no button, and M stores the playhead (on the nearest beat with Q on) |
| Call Previous/Next Memory Cue | B, N | 303a, 3039 | no | memory call buttons |
| Delete Memory Cue | X | 303b | no | the memory delete button |
| Memory Cue 1-10 | A to ; | 3025-302e | no | none |
| Loop In, Loop Out, Exit/Reloop | I, O, R | 300a-300c | no | loop buttons |
| 1 to 32 Beat Loop | 4 to 9 | 3012-3017 | no | the beat loop length and its start |
| Loop /2, Loop x2 | /, option + \ | 3018, 3019 | no | loop steps |
| Set Hot Cue A-H, Clear Hot Cue A-H | 1-3, command + 1-3; D-H unbound | 301e-3023, 3054/3055, 307f-308e | no | hot cue pads and their clear buttons |
| Show Memory Cues, Show Hot Cues, Show Information | F10, F11, F12 | 303f-3041 | no | panel tabs |
| Change Metronome sound | F9 | 3042 | no | none; the metronome menu picks a sound directly |
| SYNC, Master Tempo, Tempo Reset | F1, F2, F3 | 304b, 304d, 304e | no | SYNC, MASTER TEMPO, RST |
| BPM +, BPM - | F7, F6 | 3051, 3052 | no | none (the tempo slider) |
| Adjust BPM/BeatGrid | command + G | 303e | no | GRID pad mode |
| Shift Beatgrid left/right | command + cursor left/right | 3044, 3043 | no | grid shift buttons |
| Shift Beatgrid to the center | option + command + \ | 3045 | no | none |
| Low, Mid, High Kill (`eqKill*`) | unbound (RBXport's own) | none | no | mixer kill buttons (MixerStrip, `a`/`b`) |

Every deck command is registered by `Player` for its deck, and its key
handler only checks the deck and calls `runCommand`. A command on the
deck's track does not apply while the deck is empty (`playback.idle`), as
before. Quantize is a deck setting, so Q and its button both apply before a
track loads. Jump, Load on Player 1 and 2, the panel tabs and the metronome
sound apply to an empty deck too.

### Keys that are not in the key map

- Delete and backspace in a track list run the same removal the list's
  context menu runs (`deleteKeyAction` in `src/lib/contextMenus.ts`).
- Releasing Cue's key, or the window losing focus, lets go of a held CUE
  (`dropCue`), as releasing the CUE button does.
- The menu accelerator rows (`menu.*` in `BINDINGS`) are the native menu's
  own items. On Windows, `menuAccelerator` turns the keystroke into the
  item's id and runs it as a click.

## Decisions and differences

- No command is left shortcut-only by a product decision. Commands with no
  rekordbox menu item and no on-screen control (the cursor keys, Mute, BPM
  + and -, Change Metronome sound, Shift Beatgrid to the center, Memory Cue
  1-10) are registered commands that any entry point can run. They get no
  new visible control, because rekordbox's menu bar has none for them and
  RBXport does not add features rekordbox lacks.
- Locate track loaded on deck is in RBXport's Track menu by the decision
  in #430, although rekordbox's menu bar does not list it [OBS static].
- Track › Analyze Track has no accelerator, as in rekordbox. On macOS a
  menu accelerator would take the key before the webview sees it, which
  would ignore a key changed in the Keyboard pane.
- Holding Shift Beatgrid left/right on the keyboard shifts the grid one
  normal step per repeat. Holding the on-screen button uses the larger held
  step. This predates #431 and was kept as it was. [UNKNOWN] What a held key
  does in rekordbox.
- The remaining Track and Playlist submenu and import/export items are tracked
  in #513; Playlist › Sort Items uses the shared command from #443.
- [UNKNOWN] When rekordbox greys Track › Analyze Track
  (`BrowseBasicView::isActiveCommand` @0x1003153cc passes the question on
  to the list and tree viewers). RBXport's item is always enabled, and with
  nothing selected it does nothing, which is what the key does.

### Everyday Library edits in the view shell

- **Shift+0–5** sets Energy (the rekordbox star rating) on selected Library
  rows when the list has focus. 0 clears it. Plain 1–4 keep switching views;
  Shift+digits follows Intake's Energy convention. The row menu offers
  **Energy (star rating)**, and palette searches for **energy**, **rating** or
  **stars** find the same edits. Clicking an Energy pip edits that row.
- **Delete / Backspace** in a playlist or the second list removes the selected
  tracks from that playlist after confirmation. They remain in All Tracks.
  The target supports Shift-click, Command/Ctrl-click and Select All.
  Removal and Energy edits use the existing edit path, honour Library
  Protection and can be undone.
- **Command/Ctrl+\** toggles the second list even while the search field has
  focus. It leaves modal dialogs alone.
- Creating a playlist or folder opens its inline name field with the default
  name selected. Enter saves the typed name; Escape keeps the default.
- **Show information** opens a panel beside the Library list without loading
  the track. **Adjust BPM/BeatGrid** opens the loaded track's waveform drawer
  and grid controls. Escape dismisses a context menu before clearing search.
