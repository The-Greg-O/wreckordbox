# Wreckordbox

A personal, Linux-first fork of rbxport for preparing DJ music on an Omarchy laptop and carrying it to Pioneer/AlphaTheta players. This glossary fixes the words the fork uses for the things a DJ works with.

## Language

**Library**:
The one collection of tracks, playlists, cues and beat grids that is edited on this laptop, stored in rekordbox's own format. There is exactly one writer: wreckordbox.
_Avoid_: Collection, database, master db

**Library Protection**:
The DJ's switch, on until turned off, that refuses every change to the Library, whether it comes from the window, a script or the command line. Reading is never refused, and writing Facts to the Sidecar is not a change to the Library.
_Avoid_: Read-only mode, write lock

**Fallback library**:
The rekordbox library left on macOS after the one-way migration, frozen and opened only in an emergency.
_Avoid_: Backup, old library

**Stick**:
A USB drive holding an export of part of the Library that a player can read.
_Avoid_: Device, drive, USB, export

**Gig stick**:
A Stick the user performs from, which must never be used for testing.

**Spare stick**:
A Stick the user has declared safe to overwrite.
_Avoid_: Test stick, disposable stick

**Offline copy**:
A copy of a track's audio file that wreckordbox keeps on this machine, in one folder, when the original is on a cloud or network mount, and reads in the original's place: on a deck, in the preview and waveforms, for analysis and for a Stick load. The Library keeps the original's path, and writing to the file or showing it in the file manager uses the original. A copy whose original changed after it was made is stale, and is marked so until the DJ refreshes it.
_Avoid_: Cache, download, local file

**Safe to remove**:
The state of a Stick after wreckordbox has ejected it successfully and seen it unmounted. A finished load alone is not safe to remove.
_Avoid_: Done, finished

**Rekordbox-readable**:
The property of a Stick that rekordbox on any machine can open it and show its tracks, playlists and cues, without wreckordbox present.

**Energy**:
The DJ's own 1 to 5 judgement of how intense a track is, stored as the track's star rating. It is not a quality score.
_Avoid_: Rating, stars (when the meaning is intended)

**Track Filter**:
The filter on the player itself, which narrows a list by MyTag, Energy, Prep colour, tempo and key while the DJ is playing. It reads only native rekordbox fields on the Stick.
_Avoid_: Smart filter, deck filter

**Tag schema**:
The DJ's written vocabulary for describing tracks: a genre tree in which a child implies its parent, any number of other dimensions, and which of them appear as the four MyTag categories. A plain-text file the DJ versions and refines.
_Avoid_: Taxonomy, tag config, MyTag layout

**Intensity**:
A measured, continuous Fact about how hard a track hits, from 0 to 1, including how it rises and falls over the track's length. A track's Intensity as one number is the track at its hardest (the 90th percentile of its curve), so an intro or a breakdown does not pull it down. It is measured on one fixed scale by a method that has a version; numbers of different method versions are never compared or mixed. Energy remains the DJ's own judgement: Intensity is checked against it, not fitted to it.
_Avoid_: Energy level, energy curve, loudness

**Sound profile**:
A Measurement of how a track sounds: an audio model's vector for each ten seconds of the track and their mean, kept in the Sidecar and tied to the model and the method version that made it. Two tracks' Sound profiles are compared by cosine, which says how alike they sound and nothing about whether they mix; only profiles by the same model and method version are compared. The model's file is fetched by the CLI and never loaded by the Library service.
_Avoid_: embedding, vibe, fingerprint (the fingerprint identifies a file's audio; a Sound profile describes it), Sound (the kind of that name is a Judgement)

**MyTag category**:
One of the four groups rekordbox allows MyTags to be organised into. A category holds any number of tags; the number of categories is fixed by rekordbox.
_Avoid_: Tag group, tag folder

**Prep colour**:
The colour label on a track, used to record where it is in preparation (for example Clean, Problem, Delete, Sample, Buy), not to describe the music.
_Avoid_: Colour tag, track colour

**Sidecar**:
Wreckordbox's own store beside the Library, keyed by track, holding results from tools rekordbox does not have. It is never part of the rekordbox-format Library.
_Avoid_: Extra tables, metadata db, cache

**Fact**:
One thing known about a track, held in the Sidecar with its source (the DJ, an agent, a tool or a web lookup) and a confidence. A value the DJ sets by hand is a Fact whose source is the DJ, and it outranks any other source.
_Avoid_: Finding, attribute, metadata

**Judgement**:
A Fact about the music itself, such as genre, mood, Situation or Energy. It follows the track when its audio file is replaced, moved or re-added.
_Avoid_: Subjective fact, tag fact

**Measurement**:
A Fact computed from a specific audio file's samples, such as Intensity or Stems. It is stale once that file's audio changes.
_Avoid_: Analysis result, objective fact

**Decision**:
A recorded judgement between fixed candidates: the question, the context given, the candidates, the choice, how sure, and which Decider answered. A Decision can be asked again of a different Decider and compared.
_Avoid_: Classification, prediction, inference

**Decider**:
Whatever answers a Decision: a rule, an agent, a decision model or the DJ.
_Avoid_: Model, classifier, judge

**Projection**:
A deliberate step that writes chosen Facts into fields rekordbox and players understand, such as a MyTag, Energy, comment, Prep colour or cue. Each kind of change can be set to wait for the DJ or to apply above a confidence.
_Avoid_: Sync, write-back

**Barrier**:
A write whose outcome is uncertain (interrupted, unconfirmed or unreadable), which makes Projection treat every value it could have touched as the DJ's until the DJ clears it.
_Avoid_: Lock, block

**Run**:
One piece of work by an agent, a tool or the DJ that changes the Library or the Sidecar, recorded as a unit so it can be reviewed and unwound together.
_Avoid_: Batch, job, session

**Ledger**:
The durable record of every change to the Library and the Sidecar: what changed, from what to what, by which source, in which Run.
_Avoid_: History, audit log, undo stack

**Assertion**:
The DJ's explicit confirmation of a value, recorded in the Ledger even when the value does not change, so that Projection treats it as the DJ's.
_Avoid_: Touch, re-save, same-value edit

**Unwind**:
Reversing a Run, or part of one, from the Ledger at any later time and out of order. A value changed since is flagged, not overwritten. Distinct from undo, which reverses the most recent edits in the window.
_Avoid_: Rollback, revert, restore

**Large-run backup**:
A backup of the Library and the Sidecar together, taken before a Run that will change more than a set number of tracks, and named in that Run's Ledger record.
_Avoid_: Snapshot, checkpoint

**Stem**:
A separated component of a parent track (vocals, melody, bass or drums), held in the Sidecar, attached to its parent and inheriting the parent's beat grid, key and cues.
_Avoid_: Split, part, layer

**Native stems**:
A track's Stems written to a Stick in the form a modded XDJ-AZ plays on its pads. Other players ignore them, so the Stick stays Rekordbox-readable.
_Avoid_: AZ stems, stem files

**Stem track**:
A Stem exported to a Stick as an ordinary track, for players that cannot play Native stems.
_Avoid_: Acapella track, detached stem

**Mutant**:
A playlist's own edited version of a track: its parent track plus the edits made for that playlist, such as Stems muted, key shifted, tempo changed or cues moved. It is held in the Sidecar, inherits the parent's grid, Energy and tags, and reaches a Stick as an ordinary track rendered at load time.
_Avoid_: Variant, edit, version, copy

**Intake**:
Preparing a newly added track for playing: correcting its title and artist, tagging it, checking its beat grid and cues, and marking it done with the chosen Prep colour. A track is waiting for Intake while it has no Prep colour. The tracks a Library already held when wreckordbox first copied it are set aside from Intake until the DJ brings them in.
_Avoid_: Import (import means adding audio files to the Library), prep queue, inbox

**Name style**:
The one way names are written in the Library, so that no artist or label is listed twice on a player under two spellings. Artist: every credited artist as that artist writes the name, separated by `, ` (a comma and a space), with no other joiner between separate artists (an act's own name may hold one). Title: single spaces, a mix name in round brackets with its words capitalised and the remixer as the remixer writes the name. Label: the label's name. One spelling for each artist's name and each label across the whole Library, where two spellings are the same name when they differ only in letter case, accents, spaces or punctuation, or by a country suffix such as ` (UK)` at the end. No stray spaces in title, artist, label or album. A departure from it is found by `names check` and its certain fix proposed as a Fact for Review.
_Avoid_: Naming convention, tag format, normalisation

**Recipe**:
The DJ's written criteria for a journey through a set: how Intensity should move, how far tempo and key may shift, which Situations belong where, how much to favour recent additions. A plain-text file the DJ versions and refines.
_Avoid_: Rules, template, preset

**Set view**:
A way of looking at any ordered list of tracks—either a playlist or a Set plan—as stacked lanes on one Running time clock (Intensity, BPM, key and Energy) over a one-line-a-track order list. An ordinary playlist switches freely between List and Set view; intelligent playlists and All Tracks do not.
_Avoid_: Timeline view, planner mode

**Set plan**:
A draft ordered choice of tracks built from a Recipe (or started from a playlist), held in the Sidecar with transition notes and suggested mix points while it is being edited and iterated by the DJ or an agent. When ready, it becomes an ordinary playlist in the Library (which remembers its Recipe in the Sidecar); drafts no longer wanted can be deleted.
_Avoid_: Setlist, set, generated playlist

**Running time**:
A Set plan's elapsed set duration once transitions overlap, using supplied mix points where present and the DJ's assumed overlap per transition elsewhere, rather than the raw sum of full track lengths.
_Avoid_: Total duration (when overlap is accounted for)

**Audition**:
Playing a Set plan transition from shortly before the outgoing track's mix-out point and cutting straight into the incoming track's mix-in point, so the DJ can hear the hand-over without sitting through the whole track.
_Avoid_: Crossfade preview, automix

**Round-trip**:
Bringing cues, ratings and play history changed on a Stick at a gig back into the Library.
_Avoid_: Sync back, import (import means adding audio files to the Library)

### The window's parts

**Top bar**:
The row at the top of the window with the view tabs and the Commands button.
_Avoid_: Header, tab bar, toolbar

**Strip**:
The always-visible player row under the Top bar: CUE, PLAY, the loaded track's title and readouts, the Overview and the beat jump.
_Avoid_: Compact player, player bar, deck

**Overview**:
The small waveform of the whole track in the Strip. A click or a drag on it moves the playhead.
_Avoid_: Full-track waveform, timeline, scrubber, mini waveform

**Wave**:
The expanded, zoomed waveform under the Strip, shown by default in the Library view and put away with its button in the Strip.
_Avoid_: Drawer, detail waveform, expanded wave view, zoomed waveform

**Player band**:
The Top bar, the Strip and the Wave together: everything above the working area. A track dropped anywhere on it loads into the player.
_Avoid_: Drop zone, player area

**Tree**:
The left side of the window: the Library's places, playlists, Set plans and Sticks. Each view can put it away.
_Avoid_: Sidebar, side view, navigator

**List**:
The track rows of the open playlist or of All Tracks in the Library view.
_Avoid_: Table, grid, browser

**Row wave**:
The small waveform in a row of the List.
_Avoid_: Preview waveform (the column's heading in the window still says so), thumbnail
