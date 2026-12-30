# Driving wreckordbox from an agent

This guide is for an agent outside the app (Claude Code, Codex, a script) that
works on a DJ's Library for them through the `wreckordbox` command, or through
the `wreckordbox-mcp` server that wraps the same service (see
[The MCP server](#the-mcp-server)). There is no agent inside wreckordbox, and
the Library service never uses the network (ADR 0005, amended by ADR 0009):
only the `wreckordbox` CLI and `wreckordbox-mcp` processes may reach the four
named lookup sources, and only when an explicit fetch command (`lookup fetch`
or `lyrics fetch`) is run; and `sound measure` fetches its model file once,
from an address the DJ configures (ADR 0010). Everything an agent does, it does through these
commands.

Every command below was taken from the built binary's own `--help` and run
against a fixture Library. A test (`crates/wreckordbox/tests/it/agent_guide.rs`)
fails when the CLI has a command this guide has no section for, so if you add a
command, add its section here.

## What changed

The guide has a version: `wreckordbox status` and the MCP tool `read_status`
say which one this build carries, and `wreckordbox guide --since N` (MCP:
`read_guide` with `since`) answers only the sections changed after version
N by name, with change notes. Add `--full` (MCP `full: true`) for their text. Remember the version you read; when `status` says a later one, ask for
what changed since yours. Newest first:

- **15** (2026-12-29): Many changes at once, and a backup on demand. New
  command `tracks apply FILE [--dry-run] [--backup]` changes many tracks'
  MyTags and ratings from one JSON file, in one Run, and can make the MyTags
  it needs. It checks everything first and changes nothing when one change
  cannot be made. New command `backup create` backs up the Library and its
  Sidecar now. New MCP tools `read_apply`, `change_apply`, `read_backups` and
  `change_backup_create`. Restoring stays the DJ's, from the command line.
  Sections: `change-many-tracks-from-one-file`, `tracks-apply`,
  `backup-create`, `backup`, `undo`, `tools`.
- **14** (2026-12-29): Analysis from the command line. New command
  `tracks analyze [TRACK_ID...] [--unanalyzed] [--dry-run]` gives tracks
  their BPM, beat grid, key, length, waveforms and cover, as Track > Analyze
  Track in the window does and with the window's own settings, and answers
  per track. A track analysed already is left alone without `--force`, and
  `runs unwind` does not reverse an analysis. New MCP tools `read_analyze`
  (the dry run) and `change_analyze`. The recipe for a downloaded file now
  analyses it.
  Sections: `add-a-downloaded-file-and-prepare-it`, `tracks-import`,
  `tracks-analyze`, `undo`, `tools`.
- **13** (2026-12-29): Dates added are kept and can be set.
  `library rebuild-from-stick` carries each track's date added from the
  Stick (value `date_added`; an earlier date in the Library stays). New
  command `tracks date-added ID=YYYY-MM-DD...` sets the date of tracks
  already in the Library, in one Run that `runs unwind` reverses.
  Sections: `tracks-date-added`, `tracks-import`,
  `library-rebuild-from-stick`, `cli-only-in-this-first-version`.
- **12** (2026-12-29): When wreckordbox first copies a Library it never worked
  on, the tracks already in it are set aside from Intake. `intake count` says
  how many (`set_aside`), and `intake configure --include-existing true` has
  them wait in Intake too. Sections: `work-through-intake`, `intake`, `intake-list`, `intake-count`, `intake-configure`.
- **11** (2026-12-05): A lookup can propose the Library's Label field. A
  `label` Fact waits in Review until the DJ decides its row. Existing text
  Judgements declared as `label` keep their provenance. Review ranks competing
  spellings by confidence and marks held lookups. All three decisions can join an open DJ Run.
  Sections: `fill-in-a-track-s-label-release-and-lyrics`, `facts-record`,
  `facts-kinds`, `facts-stale`, `lookup-check`, `review`, `review-waiting`, `review-accept`, `review-reject`, `review-reopen`.
- **10** (2026-12-05): The Name style, and a check for it. New command
  `names check [TRACK_ID...]` finds every departure from the one way names
  are written in the Library (a name written two ways, artists joined
  otherwise than by a comma and a space, stray spaces, a mix name not
  capitalised, a country suffix, the same artists in another order, labels
  that may be one), for the whole Library or for some tracks against it,
  and writes nothing; `names check --propose` records each certain fix as a
  `title` or `artist` Fact that waits in Review. New MCP tools
  `read_names_check` and `change_names_propose`. The recipe for a newly
  imported track runs it after the import. Review now shows, and accepts, a
  proposed title or artist whose only difference from the Library's text
  is a space at the end of the Library's text.
  Sections: `name-style`, `add-a-downloaded-file-and-prepare-it`,
  `check-the-library-against-the-name-style`, `names`, `names-check`,
  `review-waiting`, `tools`.
- **9** (2026-12-05): Import from the command line. New command
  `tracks import <PATH>... [--dry-run]` adds audio files to the Library where
  they stand and answers per file (`imported` with the new track's id,
  `already_in_library`, or `skipped` with a code), naming a likely other copy
  already in the Library. New MCP tools `read_import` (the dry run) and
  `change_import`. A new track is not analysed, and `runs unwind` does not
  reverse an import; its Ledger entry names each added track and its path.
  New recipe from a downloaded file to a prepared track.
  Sections: `add-a-downloaded-file-and-prepare-it`, `tracks-import`, `undo`,
  `tools`.
- **8** (2026-12-05): `lookup check` takes `--fields` (MCP: `fields`): only
  the fields named become Facts, so a match can give its label and release
  date without also proposing the source's spelling of the title and artist
  as a rename. Sections: `lookup-check`.
- **7** (2026-12-04): Sound profiles. New commands `sound measure`, `sound show`,
  `sound list` and `sound similar` measure how each track sounds with an audio
  model and rank the tracks that sound most like one, with BPM, key, Energy and
  Intensity beside each. The model file is fetched by the CLI on first use from
  an address the DJ configures; the Library service stays offline. New MCP
  tools `read_sound_similar`, `read_sound`, `change_sound_measure`. New recipe.
  Sections: `find-tracks-that-sound-like-this-one`, `sound`, `sound-measure`,
  `sound-show`, `sound-list`, `sound-similar`, `tools`.
- **6** (2026-12-02): A Set plan reports missed Intensity targets and peaks. Timed refills choose the track count and report the end time. Draft edits can pin and unpin tracks. Clock pins report misses beyond 30 seconds. Status includes backup and Welcome state. MCP previews builds, reports actual Unwind results, and offers tool calls. Playlist previews count moved occurrences. Set plan changes accept descriptions and default to the CLI tool source. Compare the mean score per transition across lengths. Request Recipe text on the first playlist page. Draft deletion is permanent. Set view marks pins and sections. Change notes list section names. Sections: `guide`, `set-plan-build-2`, `tools`, `mcp-unwind-tools`, `set-plan-delete`, `set-plan-build`, `set-plan-to-playlist`, `playlists-tracks`, `status`, `set-plan-show`, `set-plan-edit`.
- **5** (2026-12-02): Replacing a playlist from the CLI names that playlist
  and the Set plan in the Run description shown in the window. Sections: `set-plan-to-playlist`.
- **4** (2026-12-02): Iterating on a draft. `set-plan edit` gains `--refill`
  (other tracks from the pool for a span, where `--resequence` only
  reorders and now says when nothing changed), spans in clock times
  (`9:00pm..end`), `--hold-pins`, `--restore REVISION`, and an `--undo` that
  says what it undid. New: `set-plan suggest` (ranked replacements for a
  position), `set-plan history`, `set-plan unlink`. Every plan carries
  `problems` (count and plain sentences) and `pins` (asked and landed);
  deleting a draft says which playlists keep its Recipe. `runs unwind` takes
  back a playlist saved from a Set plan, a playlist made and filled, and
  removed cues, and over MCP a change's `unwind` is a command only when it
  works. Every command that takes a playlist or folder accepts its
  identifier or exact name; an ambiguous name is refused with the
  candidates. `tracks query` filters on and answers `memory_cues`,
  `hot_cues` and `intensity`, and an unknown field is refused with the valid
  ones. New MCP tools `change_intensity_measure`, `read_set_plan_suggest`,
  `read_set_plan_history`, `change_set_plan_unlink`; `read_intensity` is
  short unless `curve: true`. Under Library Protection an agent is told to
  ask the DJ. Sections: `rules-that-bind-you`, `undo`,
  `find-tracks-by-tag-key-or-bpm`, `tracks-show`, `tracks-query`,
  `cues-remove`, `playlists`, `playlists-tracks`, `protection-off`,
  `stick-dry-run`, `runs-unwind`, `mutants-create`, `intensity-measure`,
  `intensity-show`, `set-plan-show`, `set-plan-edit`, `set-plan-suggest`,
  `set-plan-history`, `set-plan-from-playlist`, `set-plan-to-playlist`,
  `set-plan-delete`, `set-plan-unlink`, `set-plan-list`, `tools`.
- **3** (2026-12-01): A Recipe can specify length, start clock, pins and
  sections. Build, show and edit offer compact answers. Agents can edit,
  undo, rename and delete drafts, start one from a playlist and save one as
  a playlist. Saving changes the Library and keeps the Recipe in the Sidecar.
  Sections: `facts`, `status`, `set-plan`, `set-plan-2`, `set-plan-guide`,
  `set-plan-build`, `set-plan-show`, `set-plan-list`, `set-plan-edit`, `set-plan-rename`,
  `set-plan-delete`, `set-plan-from-playlist`, `set-plan-to-playlist`, `tools`.
- **2** (2026-12-01): `status` says first which Library (by the window's
  name for it), build, window, Library Protection and guide version. The new
  `guide` command and the MCP tools `read_guide` and
  `read_set_planning_guide` read the guides in pieces; every MCP read is cut
  to about 20,000 characters unless asked (`full`, `skip`). A proposal that
  went stale is marked in `review waiting` and listed by the new `facts
  stale`; `facts record` warns when the DJ already rejected the value, and
  `--dry-run` says so first. The new `cues list` and `cues remove` read
  and remove a track's cues. `lookup check` ignores a catalogue's number
  after an artist's name, and `--propose-held` records a held candidate
  for Review at low confidence. A read that loses the service is asked
  once more; `lyrics import-embedded` takes track ids as plain arguments;
  `lyrics fetch` lists the tracks it did not reach in `not_reached`; a tag
  term given without its parent is answered with the terms it may mean.
  Sections: `status`, `guide`, `what-changed`,
  `where-you-are-the-guides-and-long-answers`, `facts-record`,
  `facts-record-many`, `facts-stale`, `review-waiting`, `cues`, `cues-list`,
  `cues-remove`, `lookup-check`, `how-the-command-works`,
  `lyrics-import-embedded`, `lyrics-fetch`.
- **1** (2026-11-30): The guide as it stood before it had versions.
  Sections: `rules-that-bind-you`.

<!-- guide-content: 0f4ad61e16d24fc2 -->

## Rules that bind you

These come from the repository's `AGENTS.md` and from how the Library is
protected. They are not suggestions.

- **Never unlock a Stick unless the DJ asked for that Stick, by name, to be
  unlocked.** Stick Protection is the only guarantee that nothing writes to a
  Stick; the window's hold-to-confirm is just an interface.
- **Never clear a Projection barrier** (`projection acknowledge`) **unless the
  DJ asked for that barrier to be cleared.**
- **Never accept, reject or reopen a waiting Fact** (`review accept|reject|reopen`)
  **unless the DJ asked for that decision.** These record the act as the DJ's.
- **Never discard a Ledger spill** (`runs spills discard`), and never replay
  one with a manifest you made up: a replay manifest must repeat the source,
  Run and kind the Ledger already recorded; never substitute the DJ or guess.
- **Never turn Library Protection off** (`protection off`) unless the DJ asked
  you to. While it is on, every change you try is refused; that is the DJ
  saying "not now". The refusal an agent gets says so: "Library Protection is
  on. Turning it off is the DJ's decision: ask him to turn it off in
  Preferences, then try again." Tell the DJ that and wait; do not turn it off
  yourself. Turning it back on (`protection on`) is always safe.
- **Never turn "Assistants may only propose" off** (`assistants propose-only off`)
  unless the DJ asked you to. While it is on, every Library edit from an
  `agent:*` source is refused with `propose_only`; record Facts for Review
  instead. Turning it on (`assistants propose-only on`) is always safe.
- **Never claim to be the DJ.** `--source dj` records a change as the DJ's own
  hand. Use `--source agent:<your-name>` for your work. The DJ-only commands
  above take `--source dj` only because the DJ told you, in this conversation,
  to make that decision for them.
- **Never run a real stem separation** (`stems separate`) without the DJ asking:
  it takes over twenty minutes a track and keeps the machine busy.
- **Never restore a backup** (`backup restore --yes`) or **remove tracks**
  (`tracks remove --confirm`) without the DJ asking: both are destructive.
- **Preview before you write to a Stick.** `stick load` writes only exactly
  what a `stick dry-run` of the same load reported in the last ten minutes,
  and only to an unlocked Stick. Show the DJ the dry run first.
- **Group your work in a Run** (`runs start` ... `runs finish`) so the DJ can
  see in one place what you changed, with every value before and after.
- **Never paste lyric text into chat, Facts, Run descriptions or commit
  messages.** Fetch lyrics with `wreckordbox lyrics fetch` (or MCP
  `change_lyrics_fetch`), which never outputs lyric text, and work from the
  stored Sidecar record (`lyrics search`, `lyrics list`).
- **Read the JSON, not the text.** Pass `--json` and parse standard output.
  The text form is for people and may change.
- When something fails, tell the DJ the error's `message`; do not retry the
  same change in another way to get round a refusal.

### Commands that are the DJ's own decision

An agent may run these only when the DJ has asked, in so many words, for that
exact decision. Only Library Protection off is also available as an MCP tool;
the other decisions remain CLI only:

| Command | What it decides |
|---|---|
| `wreckordbox stick unlock <STICK> [--name NAME]` | that a Stick may be written to |
| `wreckordbox projection acknowledge <BARRIER> --source dj` | that Projection may fill fields a barrier blocked |
| `wreckordbox review accept ... --token T --source dj` | that held-back Facts are written to the Library as the DJ's |
| `wreckordbox review reject ... --source dj` | that suggestions are never offered again |
| `wreckordbox review reopen ... --source dj` | that rejected suggestions wait again |
| `wreckordbox runs spills discard <ID> --source dj --reason TEXT` | that set-aside Ledger records are given up |
| `wreckordbox backup restore <BACKUP> --yes` | that the Library and Sidecar are replaced (also not a tool: no service) |
| `wreckordbox protection off` | that the Library may be changed at all |
| `wreckordbox assistants propose-only off` | that assistants may edit the Library directly again |

Backup restore remains CLI only. `read_protection`, `change_protection_on` and
`change_protection_off` expose the switch; the last still requires the DJ's
explicit request to turn Library Protection off, and takes a required
`dj_asked: true` that says so.

## How the command works

- **One service owns the Library.** The first command starts a background
  Library service (or talks to the window, which hosts it while open); it
  stops by itself after five idle minutes. The window and every other client
  see each change at once.
- **`--json`** (anywhere on the line) prints the result as one JSON object on
  standard output. Without it, a table or sentence for people.
- **Failure**: exit status 1, and with `--json` one line on standard error:
  `{"error":{"code":"<stable code>","message":"<for the DJ>"}}`. Without
  `--json`: `wreckordbox: <message>`, sometimes followed by a hint line.
  A few commands (`stick load`, `schema check`) also exit 1 after printing a
  result that says what went wrong.
- **Common error codes**, any command: `library_missing`, `library_locked`,
  `library_damaged`, `library_loading` (a window that has just opened is still
  reading; the command already waited 15 s, `WRECKORDBOX_LOADING_WAIT_SECS`
  changes that), `service_failed`, `bad_request` (wrong or missing
  arguments; the message says which), `track_not_found`. Any command that
  changes the Library can also fail with `library_protected` (Library
  Protection is on), `propose_only` ("Assistants may only propose" is on for
  `agent:*` sources: record a Fact for Review instead), and `write_refused`
  (another guard said no, such as rekordbox running; the message is the reason).
  For a Library kept on a Stick, any command, a read too, can fail with
  `stick_protected` when the Stick is locked and the Library was left in the
  middle of a write (a journal is beside `master.db`): it is not read until
  the DJ unlocks the Stick, which is the DJ's decision; and with
  `service_busy` when the service could not start because the Stick was being
  written, loaded, locked or ejected: try again when that is over.
- **A read that loses the service is asked once more.** The window hosts the
  service, so a window that restarts takes it away for a moment. A reading
  command (`status`, `tracks list`/`show`/`query`/`file-tags`, `mytags
  list`/`show`/`tracks`, `playlists tree`/`tracks`, `history`, `cues list`,
  `facts show`/`stale`/`kinds`/`standing`, `review waiting`/`rejected`,
  `lyrics show`/`list`/`search`) and every MCP read tool waits 1.5 s
  (`WRECKORDBOX_RETRY_WAIT_MS`) and asks again, once, before it fails with
  `service_failed` ("lost the Library service ... asked again"). A command
  that changes anything is never sent twice: when one fails this way, read
  the state back before you repeat it.
- **Reads never write.** No reading command changes the Library, the Sidecar
  or a Stick.
- **What "changes the Library" means.** Ratings, colour labels, MyTags,
  playlists and removals change the rekordbox Library (`master.db`). Facts,
  Runs, Decisions, Mutants, Stems and Intensity live in the **Sidecar** beside
  it and never change the Library. Every Library change goes through one edit
  path, is recorded in the Ledger, and is refused while Library Protection is
  on. Most are a step the window's Undo takes back; some are not (see
  [Undo](#undo)).

### Runs and sources

Every command that changes the Library (`tracks`, `mytags`, `playlists`,
`intake`, `project`) takes three options anywhere after its group name:

- `--run <RUN_ID>`: put the change in an open Run from `runs start`.
- `--source <SOURCE>`: who the change is by: `dj`, `agent:NAME`, `tool:NAME`
  or `web:ADDRESS`. Without it and without `--run`, the change is recorded as
  `tool:wreckordbox`, never as the DJ's.
- `--description <TEXT>`: what the work is (only without `--run`).

Without `--run`, the command is a Run of its own, opened and finished for it.
The result's `run` key names the Run either way:

```json
"run": {"id": 1, "description": "Rate the warm-up selection", "source": {"kind": "agent", "name": "claude"},
        "started_at": 1794766051209, "finished_at": null, "outcome": null}
```

Times are milliseconds since 1970 (UTC). Facts, Decisions and Mutants take
their own `--run`, `--source` and `--description` options with the same
meaning (see each command).

### Undo

Most Library changes are one step of the window's Undo history, so the DJ can
take back your most recent changes from the window. **Not all of them:**

- **Permanent, and they empty the window's Undo and Redo history:**
  `mytags merge`, `mytags delete` and `tracks remove --confirm`. Nothing in the
  window brings them back; a restore from a backup is the only way. Ask the DJ
  first, every time.
- **Outside the Undo history** (they are not Undo steps, and they end the
  window's Redo): `mytags create` (and a MyTag `tracks apply` creates), `mytags rename`, `tracks import` and
  `tracks analyze`. An analysis cannot be taken back: a track's earlier beat
  grid is only in a backup. To take one of the others back, delete the new tag or rename it again. An imported track is taken
  back out with `tracks remove ID --confirm`, which is permanent and the DJ's
  to ask for; `runs unwind` does not reverse an import.

Every other Library change (ratings, Prep colours, MyTag assign and unassign,
`mytags move`, `intake tag`, playlist edits, Projection) is an Undo step.
A finished Run can be reversed later and out of order with `runs unwind`.
Start with `--dry-run`: values changed since are kept and reported with the
expected and current values. Kinds without a durable inverse are named plainly.
An Unwind is a new Run and one window Undo step; you can unwind that Run too.
You cannot press Undo in the window, so `runs unwind` is your way back. It
takes back a playlist saved from a Set plan (`set-plan to-playlist`, new or
`--replace`), a playlist made and the tracks added to it, and removed cues,
as well as track fields, MyTags and playlist order. Over MCP, a change's
answer carries `unwind` (the command) only when it works for that Run. When
it does not, `unwind` is null and `unwind_note` begins "This cannot be undone
by an agent" and says what a hand needs to put it back; the tool's description
and its dry run say the same before anything is changed. Tell the DJ, who can
press Undo.
Partial Unwind is not available yet (wbx-24).

### Where things are

Which Library: the one the window chose. That is either the rekordbox
Library rekordbox's own settings name, or wreckordbox's copy of it in the app's
data folder (the DJ's first-start choice, wbx-689); upstream's
`RBXPORT_OPTIONS` overrides both. While the copy is open, nothing outside it is
written (no key goes into audio files, no stick tracks are copied into the
Music folder). When the window chose the copy and it is gone, every command
fails with that reason, and the rekordbox Library is never opened instead:
tell the DJ to open the window and choose. The Sidecar is a folder beside the
Library (`WRECKORDBOX_SIDECAR_DIR` overrides). `wreckordbox status` names the
Library.

## Name style

The one way names are written in the Library. On a player each spelling of
an artist or a label is an entry of its own, so the same name is never
written two ways. Write every title, artist and label you record or propose
in this style, and check with [`names check`](#wreckordbox-names-check).

1. **Artist**: every credited artist as that artist writes the name,
   separated by `, ` (a comma and a space). No other joiner between separate
   artists: not `&`, `x`, `feat.`, `ft.` or `vs`. An act's own name may hold
   one (`Hill & Dale` is one act), so a joiner alone proves nothing.
2. **Title**: single spaces, none at either end; a mix name in round
   brackets with its words capitalised: `(Extended Mix)`, `(Original Mix)`,
   `(Cy Moth Remix)` with the remixer as the remixer writes the name.
3. **Label**: the label's name, in one spelling.
4. **One spelling for each name** across the whole Library: for each artist
   (each name of a credit, split at `, `) and each label. Two spellings are
   the same name when they differ only in letter case, accents, spaces or
   punctuation, or by a country suffix such as ` (UK)` at the end.
5. **No stray spaces** in title, artist, label or album: none at either end,
   none doubled, no non-breaking spaces.

Which spelling of a name is right is the artist's or the label's to say, and
the Library cannot know it: `names check` proposes the spelling on the most
tracks, and proposes nothing on a tie. When you know better (the release
page, the file's own tags), propose that spelling yourself with
`facts record` and say where it is from in `--reason`.

## Recipes

Each recipe assumes `--json` and that you parse the result. Track identifiers
are the `id` of `tracks list` / `tracks query`. Replace `agent:claude` with your
own name.

### Find tracks by tag, key or BPM

```sh
wreckordbox --json tracks query --key 8A --key 9A --bpm 124..128 --limit 100
wreckordbox --json tracks query --mytag "Peak" --energy 4..5
wreckordbox --json tracks query --mytag-in Situation "Peak time" --prep-colour none
wreckordbox --json tracks query --playlist "Friday" --analysed yes
wreckordbox --json tracks query --playlist "Friday" --memory-cues 0 --intensity 0.6..
wreckordbox --json tracks query --intensity none --compact --fields intensity,hot_cues
```

Every option must hold. `--memory-cues`, `--hot-cues` and `--intensity` find
tracks by their cue counts and stored Intensity (`none`: not measured yet). Page with `--offset`: each page's `next_offset` is
the offset of the next page, `null` on the last. `tracks list --filter TEXT` is
the window's search box, six columns only. `mytags list` gives the tag
identifiers and names to filter by.

### Rate and colour a selection, as one Run

```sh
wreckordbox --json runs start --source agent:claude --description "Energy and Prep colour for the new arrivals"
# -> {"id": 7, ...}
wreckordbox --json tracks rate 10001 4 --run 7
wreckordbox --json tracks rate 10002 3 --run 7
wreckordbox --json intake colour 10001 Green --run 7
wreckordbox --json runs finish 7 --outcome "2 tracks rated, 1 coloured"
```

The star rating is Energy. A Prep colour is a colour label; `intake colours`
lists them with the DJ's names for them.

### Change many tracks from one file

For more than a handful of tracks, write the changes to one file instead of
running a command a track:

```sh
wreckordbox --json tracks apply changes.json --dry-run      # what each track would get
wreckordbox --json tracks apply changes.json --backup --source agent:claude --description "New tags for the warm-up crate"
wreckordbox --json runs unwind 12 --dry-run                 # the way back
```

See [`tracks apply`](#wreckordbox-tracks-apply) for the file. To move tracks
from one set of MyTags to another, create the new ones and swap them on the
tracks in one file, check the result, and only then ask the DJ about deleting
the old ones: `mytags delete` cannot be undone.

### Set MyTags

```sh
wreckordbox --json mytags list                          # tag and category identifiers
wreckordbox --json mytags assign 700003 10001 10002 --run 7
wreckordbox --json mytags unassign 700003 10002 --run 7
wreckordbox --json intake tag 10003 700001 700002 --run 7   # set one dimension exactly
```

If the DJ has rekordbox's *Add "My Tag" to the "Comments"* preference on, pass
`--comments` so each track's comment is rewritten with its tags.

### Build a playlist

Make it with its tracks in one command; the answer's `playlist` is its id for
the next one:

```sh
wreckordbox --json runs start --source agent:claude --description "Warm-up set"   # -> "id": 7
wreckordbox --json playlists create-folder "Gigs" --run 7                   # -> "playlist": "<folder>"
wreckordbox --json playlists create "Warm-up" 10003 10001 10007 --parent <folder> --run 7
                                                                             # -> "playlist": "<new id>"
wreckordbox --json playlists add <new id> 10012 10015 --at 2 --run 7         # from position 2
wreckordbox --json playlists tracks <new id> --limit 500                     # entry_id of each entry
wreckordbox --json playlists reorder <new id> <entry_id> <entry_id> ... --run 7
wreckordbox --json playlists rename <new id> "Warm-up (Friday)" --run 7
```

Each is one of the window's own steps, so the DJ can Undo it there. A playlist
made with tracks is two steps (Create Playlist, then Add Tracks to Playlist),
and so is an add at a position (Add Tracks, then Reorder Playlist). To start
from an existing playlist instead, `playlists copy` it.

### Add a downloaded file and prepare it

The DJ buys the track and downloads the file; you take it from there. Import
adds the file to the Library where it stands (nothing is copied or moved, so
it should already be where the DJ keeps music), and the new track's `id`
carries every step after it.

```sh
# 1. A Run for the whole job
wreckordbox --json runs start --source agent:claude --description "Add and prepare a downloaded track"
# -> {"id": 21, ...}

# 2. Look first: what would be imported, what the Library already holds,
#    and whether it looks like another copy of a track already there
wreckordbox --json tracks import /music/new/night-signal.flac --dry-run
# 3. Import. Take files[].id of each "imported" file
wreckordbox --json tracks import /music/new/night-signal.flac --run 21
# -> {"files": [{"outcome": "imported", "id": "24215896", "title": "Night Signal", ...}], ...}

#    Then its BPM, beat grid, key, waveforms and cover
wreckordbox --json tracks analyze 24215896 --run 21

# 4. Its names against the Name style and the whole Library, then the
#    certain fixes proposed for Review (see below for each finding)
wreckordbox --json names check 24215896
wreckordbox --json names check 24215896 --propose --run 21
#    What it still needs (it is in Intake: no Prep colour yet)
wreckordbox --json intake list
# 5. Label, release date and the right spelling, from the named sources
wreckordbox --json lookup fetch 24215896 --check
wreckordbox --json lookup check 24215896 --candidate '<candidate JSON>' --address '<address>' --date '<date>' --run 21
# 6. Its Sound profile (a Run of its own)
wreckordbox --json sound measure 24215896 --source agent:claude
# 7. Lyrics: embedded first, then LRCLIB
wreckordbox --json lyrics import-embedded --tracks 24215896 --run 21
wreckordbox --json lyrics fetch 24215896 --run 21

wreckordbox --json runs finish 21 --outcome "Imported, analysed and looked up; waiting for Review"
```

The DJ's steps, not yours: buying and downloading; checking the beat grid by
ear and correcting it in the window; accepting what the lookup proposed, in
Review; hot cues; and removing a track imported by mistake
(`tracks remove`). If `likely_copies` names a track, tell the DJ before going
on: the file was still imported, and which copy to keep is theirs to say.
Then go on with [Work through Intake](#work-through-intake).

What to do with each finding of step 4's `names check`:

- `stray_spaces`, `mix_name_case`: certain. `--propose` records the fix.
- `two_spellings` with `proposed`: the new track writes a name another way
  than the tracks already in the Library (`written` says how many write it
  which way). `--propose` records the Library's spelling for the new track.
  If the new file's spelling is the right one (the release page says so),
  say that to the DJ instead: the fix is then to the older tracks.
- `two_spellings` without `proposed` (a tie): look the name up
  (`lookup fetch`, the file's tags) and propose the right spelling for the
  tracks that depart with `facts record`, or ask the DJ.
- `joiner`: `--propose` records the credit split at `, `. It is found only
  when each part is credited by itself on another track; a joiner the check
  did not flag may still join two artists new to the Library, so read the
  credit yourself and propose the split when the release names two artists.
- `country_suffix` with `proposed`: `--propose` records the bare name.
  Without: reported only; leave it unless the DJ says.
- `same_artists_other_order`, `maybe_same_label`: reported only. Tell the DJ
  in your summary; propose nothing.

`intake list` does not count Name style findings; each proposed fix is one of
the track's `suggestions` there, as it is a row of `review waiting`.

### Check the Library against the Name style

```sh
wreckordbox --json names check                        # every finding, most certain first, with counts
wreckordbox --json names check --propose --dry-run    # what would be proposed
wreckordbox --json names check --propose --source agent:claude --description "Name style: the certain fixes"
wreckordbox --json review waiting --field artist      # what now waits for the DJ
```

Nothing here changes the Library: each fix is a Fact that waits in Review,
and accepting is the DJ's. Run it again after the DJ has decided: an accepted
fix is gone from the findings, a rejected one is reported still and never
proposed again. Report the findings that have no `proposed` to the DJ in
words; they need a person's knowledge of the name.

### Work through Intake

```sh
wreckordbox --json intake count
wreckordbox --json intake list --limit 20       # each track's "needs": energy, tags, hot_cues, grid, title, artist
wreckordbox --json intake tags 10001            # the tag panel: dimensions and what the track has
wreckordbox --json intake tag 10001 700001 700002 --run 7
wreckordbox --json tracks rate 10001 3 --run 7
wreckordbox --json intake colours             # read clean.id for the chosen done colour
wreckordbox --json intake colour 10001 --colour-id 4 --run 7  # use that ID (4 is an example)
```

A track with no Prep colour is in Intake; the chosen Problem colour
puts it in Problems (`intake problems`). `set_aside` in `intake count` is how
many tracks the Library already held when wreckordbox first copied it: they do
not wait in Intake. Bring them in only when the DJ asks. Hot cues and the beat grid are set in
the window.

### Propose a track as done

The DJ's rule (2026-11-28): **when a track's information checks out and its
grid and entry cue look right, propose the done Prep colour for it.** Do this
as the last step of every Intake pass on a track, without being asked; it is a
proposal like any other and waits in Review for the DJ's decision. The done
colour is the one `intake colours` reports as `clean` (many DJs use Green):
never assume its name.

A track is ready when all of these hold:

- **Information**: title, artist, mix name, album, label and genre agree with
  the file's own tags (`tracks file-tags`) and with a lookup where you made
  one, with nothing left that you would correct.
- **Energy and tags**: `intake list` shows no `energy` or `tags` among the
  track's `needs`.
- **Grid and entry cue**: `grid first-beat` answers `aligned` (the entry point
  is beat 1, a memory cue is on it and none sits before it) with no flags.

```sh
wreckordbox --json intake colours                      # read clean: the done colour
wreckordbox --json facts record 10001 prep_colour Green --run 7 --confidence 0.85 \
  --reason "Tags and file agree; Energy and tags set; grid aligned with the entry cue in place"
```

When the only things outstanding are proposals you are recording in the same
Run (a title fix, tags, an entry cue), propose the done colour too, at a lower
confidence, and say in `--reason` which proposals it depends on, so the DJ can
accept the track in one pass. When something is uncertain or needs the DJ's
ear (`grid first-beat` answers `uncertain`, the information conflicts between
sources, you could not read the file), do not propose it: say what is in the
way. Never propose the Problem colour unless the DJ asked for that.

### Sweep Intake for first-beat fixes

Measure tracks in Intake to locate the first beat of the first full phrase
(stepping back in 32- or 16-beat phrases from later drops and breakdowns, and
comparing with the first full-level kick). Record `first_beat` Facts only when
`status == "propose"`, and report uncertain tracks to the DJ to check by hand:

```sh
# 1. Start a Run for the sweep
wreckordbox --json runs start --source agent:first-beat --description "Intake first-beat sweep"
# -> {"id": 12, ...}

# 2. Measure the Intake tracks (read-only; prefers any offline copy)
wreckordbox --json intake list --limit 50
wreckordbox --json grid first-beat 10001 10002 10003

# 3. For each track where status is "propose" (no blocking flags; proposal carries
#    candidate, agreement, agreeing_landmarks and phrase_beats when available),
#    record its proposal as a first_beat Fact in the Run. Never record uncertain
#    tracks as proposals: report their flags to the DJ instead.
wreckordbox --json facts record 10001 first_beat \
  '{"time_ms":1790,"shift_beats":3,"grid_bar":1,"grid_beat":4,"flags":[],"grid_hash":"bg1:...","candidate":"both","agreement":"agree","agreeing_landmarks":3,"phrase_beats":32}' \
  --source agent:first-beat --confidence 0.93 --run 12

wreckordbox --json runs finish 12
```

Recorded `first_beat` Facts never project automatically; they wait in Review
(`review waiting --field first_beat`) so the DJ can inspect each beat in the
Wave and accept or reject it by hand. Accepting aligns bar 1 to that beat and
adds a memory cue there, removing any memory cue before it (hot cues are never
touched, and the Review row names the cues that would go); on Pioneer/AlphaTheta players with
Auto Cue set to **Memory**, that first memory cue is what makes the player load
directly onto the entry point.

### Record a Fact

When you know something rekordbox cannot hold, or you are not sure enough to
change the Library, record a Fact. It never changes the Library.

```sh
wreckordbox --json facts kinds                         # what kinds exist and their value types
wreckordbox --json facts record 10001 mood Dark Hypnotic --source agent:claude --confidence 0.7
wreckordbox --json facts record 10002 energy 3 --source agent:claude --confidence 0.9 --run 7
printf '%s\n' '{"track":"10003","kind":"genre","value":["Tech House"],"confidence":0.8}' \
  | wreckordbox --json facts record-many --source agent:claude --description "Genres from the tagger"
```

`project --dry-run` then shows what Projection would write into the Library
from standing Facts, and what it holds back for the DJ (`review waiting`).

### What does the file itself say

Before searching the web, read everything the audio file's own tags say. Shops
often write their track identifier, ISRC, label, genre, dates, key and BPM into
the file, and rekordbox imports only some of them.

```sh
wreckordbox --json tracks file-tags 10001 10002          # summary with frame provenance + raw frames (up to 50 tracks)
wreckordbox --json tracks file-tags 10001 --summary-only # interpreted summary only
wreckordbox --json facts record 10001 genre "Tech House" --source tool:file-tag --confidence 0.7
```

Record what you take from the file as a Fact with `--source tool:file-tag`. Any
non-empty `tool:<NAME>` is accepted — `tool:` source names do not need to be
registered — though the Fact's kind must be one `wreckordbox facts kinds` lists
(or declared in `fact-kinds.toml`).

Note on provenance: for a shop purchase (such as a Beatport download), the
file's tag is the shop's own value, **not** an independent confirmation of that
shop's web page. In particular, Beatport's `TKEY` and `TBPM` are computed by
Beatport's own algorithm, and `TDRL` is often the shop publish date rather than
the original release (`TDOR`). Count the file tag and the shop's page as one
source, not two.

### Calibrate Energy from Intensity

Use the bulk Intensity commands rather than calling `intensity show` in a loop
or listing the whole Library. Intensity numbers from different method versions
(for example v2 and v3) are on different scales and must never be mixed;
`intensity calibration` uses one method version at a time and reports any rated
tracks measured with other versions. If it reports any (`skipped_other_versions`),
or `intensity list` reports `waiting_remeasure` above 0, run `intensity measure`
on those tracks first: it measures them again by the current version.

Under method version 3 the medians of a house and techno Library at Energy 2,
3, 4 and 5 are about 0.36, 0.59, 0.75 and 0.90, with neighbouring levels
overlapping; read this Library's own with `intensity calibration` before
proposing an Energy from an Intensity.

```sh
# 1. Per-Energy count, Q1, median and Q3 over the DJ's rated tracks (current method version):
wreckordbox --json intensity calibration
# 2. Or inspect individual rated tracks' stored Intensity without reading any audio:
wreckordbox --json intensity list --rated --limit 50
# 3. Find tracks still missing Energy, selecting only the fields you need:
wreckordbox --json tracks list --unrated --fields id,title,artist,bpm,key,energy,prep_colour
# 4. Read stored Intensity for those tracks in one call (no audio read):
wreckordbox --json intensity list --track 10010 10011 10012
# 5. Propose Energy as Facts for Review (works even with "Assistants may only propose" on):
wreckordbox --json facts record 10010 energy 4 --source agent:claude --confidence 0.8
wreckordbox --json review waiting --compact
```

### Find tracks that sound like this one

A Sound profile says how a track sounds to an audio model; `sound similar`
ranks the other tracks by how close theirs is. It answers "what else in the
Library sounds like this", which tags, genre and BPM cannot. It does not say
that two tracks mix: read the BPM difference and the key beside each result,
or filter on them.

```sh
# 1. Which tracks have a Sound profile (no audio is read):
wreckordbox --json sound list --missing
# 2. Measure the ones that have none (about a second or a few a track; one Run):
wreckordbox --json sound measure --source agent:claude
# 3. Rank the Library against one track. Nothing is left out by default:
wreckordbox --json sound similar 10001 --limit 20
# 4. Only what could be mixed with it, by another artist:
wreckordbox --json sound similar 10001 --bpm-within 6 --key-compatible --exclude-artist
# 5. What sounds like the part of the track at 3:10 (its breakdown, say):
wreckordbox --json sound similar --window 10001@3:10
```

If step 2 fails with `sound_model_unavailable`, the model file is not on this
machine and the DJ has not said where to fetch it from: tell the DJ, with the
message. Do not look for the model yourself. Over MCP: `change_sound_measure`
(with `all: true`, a batch at a time until `done`), then `read_sound_similar`.

A `similarity` is a cosine: 1 is the same sound, and in a house and techno
Library most pairs are above 0.5, so read the order and the gaps, not the
number alone. The nearest few of a track are usually close together: the 8th
and the 9th are often a few thousandths apart, so treat the order below the
top as a tie.

### Look a track up on the web

The Library service never uses the network, while the `wreckordbox` CLI and
`wreckordbox-mcp` processes can fetch candidates from MusicBrainz, Discogs and
AcoustID via `lookup fetch` (ADR 0009). Prefer `lookup fetch` for those three
sources — it uses the DJ's stored keys without exposing them, honours each
source's rate limit and `User-Agent` rules, and returns candidates in the exact
shape `lookup check` expects. Use your own web search only for sources outside
those three (such as Beatport or Bandcamp), then hand what you found to
`lookup check`.

```sh
wreckordbox --json lookup describe 10001          # artist, title, mix name, duration, label, release date, the file's own tags, "search"
wreckordbox --json lookup fetch 10001 --check     # fetch from MusicBrainz, Discogs, AcoustID with dry-run verdicts; records nothing
wreckordbox --json lookup check 10001 --address https://shop.example.test/release/4471 --date 2026-11-10 \
  --candidate '{"artist":"Kessler, Vane","title":"Night Signal (Extended Mix)","duration":"6:12","genre":["Tech House"]}' --dry-run
wreckordbox --json lookup check 10001 --address https://shop.example.test/release/4471 --date 2026-11-10 \
  --candidate '{"artist":"Kessler, Vane","title":"Night Signal (Extended Mix)","duration":"6:12","genre":["Tech House"]}'
```

The verdict is `accepted`, `held` (perhaps another mix, edit, master or
release: the DJ looks) or `rejected` (another recording), with a `reason`.
Only an accepted candidate's fields become Facts, from `web:<address>`;
they wait for the DJ like any Fact that is not the DJ's. Never accept a held
candidate yourself.

#### Lookup sources and keys

The DJ can configure accounts and keys for three outside metadata sources in
**Preferences › Sources** (read directly by `wreckordbox lookup fetch` in the
CLI/MCP process; the Library service never reads them or calls the network):

- **MusicBrainz** (and the Cover Art Archive, `musicbrainz.org/ws/2/`): no API
  key; needs a descriptive `User-Agent` header naming the tool and the DJ's
  contact string (`WRECKORDBOX_MUSICBRAINZ_CONTACT`). Keep to about **1 request
  per second**, and always use the API rather than fetching web pages.
- **AcoustID** (`acoustid.org/webservice`, with local Chromaprint `fpcalc`
  1.6.1 or later fingerprinting the first 120 seconds when a file has no ISRC):
  free for non-commercial use, up to **3 requests per second**. Uses an
  application key (`WRECKORDBOX_ACOUSTID_KEY`); from **1 January 2027** a user
  key (`WRECKORDBOX_ACOUSTID_USER_KEY`) is also required for lookups.
- **Discogs** (`discogs.com/developers`): for label, catalogue number, earliest
  release year and dance sub-genre styles. Rate limit is **60 requests per
  minute** with a personal access token (`WRECKORDBOX_DISCOGS_TOKEN`), or 25 per
  minute without. Some fields (including images, and reportedly genres and
  styles) are Restricted Data: keep them as personal working data, credit "Data
  provided by Discogs" with a link, do not transfer them to third parties or
  keep them longer than necessary, and prefer the Cover Art Archive for cover
  art.

How you receive the keys:
- When launched from **Preferences › Assistant** with *"Give the assistant my
  Sources keys"* turned on, those environment variables are already set on your
  process.
- When started some other way, run `wreckordbox --json sources list` to see
  which fields are configured, and `eval "$(wreckordbox sources env)"` to load
  them (refused unless the DJ turned on *"Let command-line tools read these
  keys"* in **Preferences › Sources**).

Record looked-up values as Facts with a `web:<address>` source and an explicit
confidence (or through `lookup check`). **Never echo any key, token or contact
string into a Fact, a Run description, a Decision, the Ledger or your chat with
the DJ.**

### Match tracks on the themes of their lyrics

Wreckordbox keeps lyrics in the Sidecar (a Judgement that follows the music;
never written to the Library or a Stick). They arrive from embedded audio tags
(`lyrics import-embedded`), from LRCLIB via `lyrics fetch` (in the CLI/MCP
process, ADR 0009), or supplied with their source (`lyrics set`). **Never paste
lyric text into chat, Facts, Run descriptions or commit messages**: fetch with
`lyrics fetch` (whose output never contains lyric text) and work from the
stored record (`lyrics search`, `lyrics list`).

```sh
wreckordbox --json lyrics import-embedded --dry-run                 # which files carry lyrics; writes nothing
wreckordbox --json lyrics import-embedded --source agent:claude     # record embedded lyrics first
wreckordbox --json lyrics list --status unknown                     # the tracks still to fetch
wreckordbox --json lyrics fetch 10002 10003 --dry-run               # check LRCLIB matches; prints no lyric text
wreckordbox --json lyrics fetch 10002 10003 --source agent:claude   # record verified LRCLIB matches in one Run
wreckordbox --json lyrics set 10004 --instrumental --source agent:claude   # none: stop looking
wreckordbox --json lyrics search harbour night                      # every word must appear
# Record the themes you read as ordinary Facts (never quote lyrics in Facts or chat):
wreckordbox --json facts record 10002 themes longing travel --source agent:claude --confidence 0.7
```

### Fill in a track's label, release and lyrics

Check the audio file's own tags first, then prefer `lookup fetch` over your own
web search whenever MusicBrainz, Discogs or AcoustID can answer: `lookup fetch`
uses the DJ's configured keys in the CLI/MCP process without exposing them,
honours each source's rate limits and `User-Agent` rules, and returns
candidates already shaped for `lookup check`. Use your own web search only for
sources outside those three (such as Beatport or Bandcamp). For lyrics, never
scrape web pages or paste lyric text into chat, Facts, Run descriptions or
commit messages — fetch with `lyrics fetch` and work from the stored Sidecar
record.

```sh
# 1. Start a Run for the track's metadata and lyrics pass
wreckordbox --json runs start --source agent:claude --description "Fill in label, release and lyrics for track 10001"
# -> {"id": 14, ...}

# 2. Check the file's own tags first (offline)
wreckordbox --json tracks file-tags 10001 --summary-only

# 3. Fetch metadata candidates from MusicBrainz, Discogs and AcoustID with dry-run verdicts
wreckordbox --json lookup fetch 10001 --check
# Pick an accepted candidate from the output and record it through lookup check:
wreckordbox --json lookup check 10001 \
  --candidate '<candidate JSON from lookup fetch>' \
  --address '<address from lookup fetch>' \
  --date '<date from lookup fetch>' \
  --fields label,release_date --run 14

# A differing label from an accepted match waits here for the DJ, even for an empty Label field.
wreckordbox --json review waiting --track 10001 --field label

# 4. Import any embedded lyrics first, then fetch from LRCLIB (never prints lyric text;
#    skips tracks that already have DJ-supplied or embedded lyrics unless --replace is given)
wreckordbox --json lyrics import-embedded --tracks 10001 --run 14
wreckordbox --json lyrics fetch 10001 --run 14

# 5. Finish the Run
wreckordbox --json runs finish 14 --outcome "Checked release metadata and fetched lyrics"
```

### Start and finish a Run so changes are grouped and undoable

```sh
wreckordbox --json runs start --source agent:claude --description "What you are doing, for the DJ"
# pass --run <id> to every changing command and to facts record
wreckordbox --json runs finish <id> --outcome "how it went"
```

A Run left open can still be recorded in; finish it when the work is done.
Each Library change inside it is still its own step of the window's Undo,
apart from the permanent and outside-history ones named under [Undo](#undo).

### List a Run, and take it back

```sh
wreckordbox --json runs list --limit 10
wreckordbox --json runs show 7     # every change: "values": [{"subject","field","before","after"}]
```

To reverse it now: the DJ can Undo in the window (newest first), except for
`mytags merge`, `mytags delete` and `tracks remove`, which are permanent, and
`mytags create` and `rename`, which are outside the Undo history (see
[Undo](#undo)). Or you can set each `before` value again in a new Run, after
asking, or preview and reverse supported changes from a whole Run with
[`runs unwind`](#unwind-a-run).

### Preview a Stick load

```sh
wreckordbox --json stick list                              # mounted Sticks, kind, protected, free space
wreckordbox --json stick dry-run /run/media/dj/SPARE 900000 900001
```

The dry run writes nothing and answers `plan`, the counts of tracks added,
changed and removed, playlists created and removed, and the room before and
after. Show it to the DJ. Loading it (`stick load --plan <plan>`) needs the
Stick unlocked, which is the DJ's decision.

## Command reference

Each section says what the command reads or changes, its arguments, the JSON
it prints (abridged; keys shown are the ones you need), an example, and how it
fails. Options common to a group (`--run`, `--source`, `--description`,
`--json`) are described above and not repeated. `--help` on any command is
authoritative.

### `wreckordbox status`

`backup_found` reports whether the window’s backup folder has a snapshot for this Library (null if unknown). Status warns when none was found. While the window shows Welcome for this Library, `window_showing_welcome` is true and `library_protection` is null until the DJ opens it.

Reads: the service. Changes nothing (starts the service if none is running).
Arguments: none. **Run it first in every session, and say in your first
answer, in one line, which Library and build you are working on.** Its
first lines say where you are:

```text
Library: Your Library at /.../master.db (40 tracks)
Build: 0.1.0, built 2026-12-01 (abc1234)
Window: a window is open on this Library and hosts the service; the DJ sees every change at once.
Library Protection: off.
Guide: version 3 (`wreckordbox guide`; `wreckordbox guide --since N` for what changed).
Library service is running (pid 1763103)
Socket:  /run/user/1000/wreckordbox/03f4....sock
```

- **Library** is named as the window's status line names it: `Your Library`
  (the rekordbox Library), `Copy of your Library` (a practice copy: a line
  says nothing outside the copy is written), or `wreckordbox Library` (a copy
  the DJ made their Library).
- **Build** is this command's own: its version, its program file's date, and
  the commit when the build was shipped with one.
- **Window** says whether a window hosts the service. `no window is open on
  this Library` while the DJ has a window open means you are on another
  Library than the one the DJ is looking at: stop and say so.
- **Guide** is the version of this guide built into the command (see
  [What changed](#what-changed)).
- A line starting `Warning:` follows when the service is another build than
  this command, when a newer build is installed beside this one (the
  folder's set-up points at an old build), or when the service is too old to
  say where it is. Tell the DJ; do not work round it.

```sh
wreckordbox --json status
```
```json
{"running": true, "pid": 1763103, "version": "0.1.0", "protocol": 1,
 "library": {"path": "/.../master.db", "tracks": 40, "name": "Your Library", "practice_copy": false},
 "socket": "/run/user/1000/wreckordbox/03f4....sock",
 "build": {"version": "0.1.0", "built": "2026-12-01", "commit": "abc1234", "program": "/.../wreckordbox"},
 "service_build": {"version": "0.1.0", "built": "2026-12-01", "program": "/.../wreckordbox"},
 "hosted_by_window": true, "library_protection": false, "guide_version": 2, "warnings": []}
```

`build.newer` (`{program, built}`) is there when a newer build is installed
beside this one. Fails: `library_missing`, `library_locked`,
`library_damaged`, `service_failed`.

### `wreckordbox guide`

Reads: this guide and the set planning guide, built into the command.
Changes nothing; needs no service and no Library. Use it instead of opening
the file: no answer is longer than about 20,000 characters unless you ask
for more.

```sh
wreckordbox guide                         # the table of contents: `id: heading`, one line each
wreckordbox guide tracks rate             # one section, by its id or its command's name
wreckordbox guide --search "protection refused"   # the paragraphs with every word, with their sections
wreckordbox guide --since 1               # change notes after version 1 and the section names
wreckordbox guide --set-planning keys     # the same, over the set planning guide
```

- `SECTION`: an id from the table of contents (`tracks-rate`), or the
  command's name (`tracks rate`). A name that matches no one section is
  answered with the nearest ids (`bad_request`).
- A section that is too long with its subsections (`command-reference`)
  prints its own text and its subsections' ids; ask for those. `--full`
  prints everything; `--offset N` goes on from where a cut answer stopped.
- `--search TEXT`: every word must appear in the paragraph, in any case;
  `--limit` (10) and `--offset` page through the matches.
- `--since VERSION`: the entries of [What changed](#what-changed) after that
  version and the names of the sections they cover. Add `--full` for their
  text, or ask for one section by name.
- `--json`: `{guide, title, version, contents: [...], what_changed: [...]}`
  for the contents; `{id, heading, markdown, subsections?, next_offset?}` for
  a section; `{total, offset, next_offset, matches: [{section, heading, text}]}`
  for a search; `{version, since, changes: [...], sections: [{id, heading, markdown?}]}`
  for `--since`.

### `wreckordbox tracks`

The group for finding, rating and removing tracks. Takes the Run options.

### `wreckordbox tracks list`

Reads the Library. `--filter TEXT` (the window's search box: every word must
appear), `--limit ROWS` (default 50), `--missing energy,prep-colour,tags,hot-cues,grid`
(matches tracks missing any of the named Intake needs, reusing Intake's own
checks; unknown names fail with `bad_request` listing the valid ones),
`--unrated` (tracks with no Energy / rating 0), and `--fields a,b,c` (selects
only those fields from the full `tracks show` record in both text and `--json`;
validated against the 23 track field names). Without `--fields`, `--json` keeps
its default six-field shape.

```sh
wreckordbox --json tracks list --filter "deep house" --limit 2
wreckordbox --json tracks list --missing energy,prep-colour --fields id,title,energy,prep_colour
```
```json
{"total": 40, "tracks": [{"id": "10000", "title": "Fixture Track 0", "artist": "", "bpm": 128.0, "key": "", "rating": 0}]}
```

`total` counts every match before the limit. `bpm` is `null` for a track with
none. Fails: `bad_request` for an unknown `--fields` or `--missing` name, and
the common errors.

### `wreckordbox tracks show`

Reads one or more tracks in full. Arguments: `<ID>...`, `--fields a,b,c`
(selects only those fields in both text and `--json`; validated against the 23
track field names). For a single ID, `--json` returns one track object (as
before); for several IDs, `--json` returns `{"tracks": [...]}` and text prints
a table when `--fields` is given or one block per track otherwise.

```sh
wreckordbox --json tracks show 10001
wreckordbox --json tracks show 10001 10002 --fields id,title,energy,prep_colour
```
```json
{"id": "10001", "title": "Fixture Track 1", "artist": "", "album": "", "genre": "", "label": "",
 "bpm": 128.01, "key": "", "rating": 0, "energy": null, "colour_id": 0, "colour": null, "prep_colour": null,
 "comment": "", "year": null, "date_added": null, "duration_seconds": 2, "play_count": 0, "analysed": true,
 "file_name": "Fixture Track 1.wav", "location": "/.../Fixture Track 1.wav",
 "memory_cues": 0, "hot_cues": 2,
 "my_tags": [], "playlists": [{"id": "900000", "name": "Playlist 0"}]}
```

Fails: `track_not_found`.

### `wreckordbox tracks file-tags`

Reads one or more tracks' audio files directly (never changes the Library, the
Sidecar or the files). Arguments: `<ID>...` (1 to 50 tracks per call). Options:
`--summary-only` (omit the raw frame list and return only the interpreted
summary).

Covers ID3v2 in MP3, AIFF, WAV and FLAC; RIFF INFO in WAV; Vorbis comments in
FLAC, Ogg Vorbis and Ogg Opus; and MP4/M4A `ilst` atoms. Reads the track's
offline copy when present; otherwise probes the original with a timeout so an
unresponsive mount fails per track rather than hanging. Missing or unreadable
tracks report a per-track `error` without failing the rest of the batch.

```sh
wreckordbox --json tracks file-tags 10001 10002
```
```json
{"tracks": [{"id": "10001", "path": "/.../12345678_Track.mp3", "read_from": "original",
  "format": "mp3", "tag_formats": ["ID3v2.3"],
  "summary": {"title": {"value": "Night Signal", "from": "ID3v2 TIT2"}, "isrc": {"value": "USRC12345678", "from": "ID3v2 TSRC"},
    "release_date": {"value": "2024-03-15", "from": "ID3v2 TDRL"}, "original_release_date": {"value": "2023-11-01", "from": "ID3v2 TDOR"},
    "artwork": {"present": true, "count": 1, "from": "ID3v2 APIC", "items": ["image/jpeg (4096 bytes)"]},
    "shop_ids": [{"shop": "beatport", "kind": "track_id", "value": "12345678", "from": "ID3v2 UFID (http://www.beatport.com)"}]},
  "raw": [{"container": "ID3v2", "id": "TIT2", "value": "Night Signal"}]}]}
```

Fails: `bad_request` (0 or more than 50 track ids); per-track errors:
`track_not_found`, `audio_missing`, `mount_unresponsive`, `file_unreadable`.

### `wreckordbox tracks query`

Reads the Library: tracks by any field, a page at a time; every option must
hold. Options: `--search`, `--title`, `--artist`, `--album`, `--genre`,
`--label`, `--comment`, `--location` (text, contains, any case); `--year`,
`--bpm`, `--duration`, `--date-added`, `--play-count` (one value or a range
`a..b`, `a..`, `..b`); `--key` (repeatable: any of), `--energy`/`--rating`
(1 to 5, 0 for none, repeatable), `--bpm-range` (repeatable), `--prep-colour`
(repeatable, or `none`), `--analysed yes|no`, `--mytag NAME` (repeatable: all
of), `--mytag-in CATEGORY TAG` with `--mytag-any CATEGORY`, `--playlist NAME|ID`,
`--memory-cues`/`--hot-cues` (a count or a range: `0` none, `2..` two or
more; memory loops count as memory cues), `--intensity` (`0.6..`, `..0.4`,
`0.5..0.7`, or `none` for tracks with no current Intensity),
`--limit` (50), `--offset` (0), `--compact` (requires `--json`),
`--fields genre,album` (additional fields; requires `--compact`).

Every record carries `memory_cues` and `hot_cues`. `intensity` is in a record
when `--intensity` or `--fields intensity` asks for it: the track at its
hardest (0 to 1) as last recorded by the method version in use, `null` when
there is none (never measured, or waiting to be measured again). It comes
from the Sidecar; no audio is read. `--fields` also takes `memory_cues`,
`hot_cues` and `intensity`; a field it does not know is refused
(`bad_request`) with the list of valid ones. MCP `read_tracks_query` takes the
same three as arguments and as `fields`.

```sh
wreckordbox --json tracks query --bpm 128..128.05 --limit 2
```
```json
{"total": 6, "offset": 0, "limit": 2, "next_offset": 2, "tracks": [ /* full records, as tracks show */ ]}
```

Fails: `bad_request` for a range, value or field it cannot read, and for a
playlist name more than one playlist carries (the message lists each one's
identifier and folder); a MyTag or category the Library no longer has is left
out and said so.

### `wreckordbox tracks rate`

**Changes the Library**: a track's star rating (its Energy). Arguments:
`<ID> <STARS>` (0 to 5; 0 clears). A rating typed here is a deliberate hand
set by the source given.

```sh
wreckordbox --json tracks rate 10001 4 --run 1
```
```json
{"id": "10001", "title": "Fixture Track 1", "rating": 4, "previous_rating": 0, "generation": 3, "run": {"id": 1, ...}}
```

Fails: `track_not_found`, `invalid_rating` (over 5), `library_protected`,
`write_refused`.

### `wreckordbox tracks date-added`

**Changes the Library** (not with `--dry-run`): the day tracks were added to
the collection, the window's Date Added. For tracks an import stamped with
the day it ran, when their real dates are known. Arguments:
`<ID=YYYY-MM-DD>...`, `--dry-run`. All the dates are set or none; a track
already on its date is left as it is. One step of the window's Undo and one
Run, which `runs unwind` reverses. Set only dates read from the DJ's own
library or given by the DJ, never a guess.

```sh
wreckordbox --json tracks date-added 10001=2021-03-04 10002=2019-12-31 --run 1
```
```json
{"dry_run": false, "changed": 2, "generation": 4, "run": {"id": 1, ...},
 "tracks": [{"id": "10001", "title": "Fixture Track 1", "previous": "2026-12-29", "date": "2021-03-04", "changed": true}, ...]}
```

To restore dates a Stick still holds, run `library rebuild-from-stick` with
`--dry-run`, which changes nothing: each `matched` track names the Library's
track (`existing`) and, in `values`, its `date_added`. Pass the ones whose
outcome is `replaced` to this command; the rebuild itself is not needed.

Fails: `invalid_date`, `track_not_found`, `bad_request` (a track named
twice), `library_protected`, `write_refused`.

### `wreckordbox tracks remove`

**Changes the Library** only with `--confirm`: removes tracks from the
collection and every playlist (the audio files stay). Without `--confirm` it
says which tracks and Mutants would go and removes nothing. Arguments:
`<TRACK_ID>...`. **Permanent:** no Undo takes it back, and it empties the
window's Undo history. Ask the DJ before `--confirm`.

```sh
wreckordbox --json tracks remove 10039
```
```json
{"removed": false, "tracks": ["10039"], "mutants": [], "generation": null}
```

Fails: `track_not_found`, `library_protected`, `write_refused`.

### `wreckordbox tracks import`

**Changes the Library** (not with `--dry-run`): adds audio files to the
Library where they stand. This is Import; Intake is what comes after it.
Arguments: `<PATH>...` (files, or folders walked for the audio files under
them, hidden entries and links inside a folder left out; at most 200 files),
`--dry-run`, and the Run options (`--run`, `--source`, `--description`).
Nothing is copied, moved or renamed: the Library keeps each file's own path.
No network. One bad file does not fail the others. A file or folder named
twice, or found again under another folder named, is answered once.

A path means the file the file system opens for it, exactly as you gave it.
A path it opens nothing for is that one file `skipped`, never another file
in its place: nothing there or a link that leads nowhere (`missing`); a name
in it used as a folder that is a file (`a.wav/../b.wav`), a file named with
a trailing `/`, or a loop of links (`unreadable`, with the system's reason).
A path with `..` in it is resolved on disk (links in the folders before its
last name followed), so the answer's `path`, and the Library's, may read
differently from what you gave; any other path is kept as given, links and
all.

```sh
wreckordbox --json tracks import /music/new/night-signal.flac /music/new/notes.txt --source agent:claude
```
```json
{"dry_run": false, "imported": 1, "would_import": 0, "already_in_library": 0, "skipped": 1, "generation": 3,
 "files": [
  {"path": "/music/new/night-signal.flac", "outcome": "imported", "id": "24215896", "title": "Night Signal",
   "artist": "Vela & Orrin", "duration_seconds": 372,
   "likely_copies": [{"id": "10007", "title": "Night Signal", "artist": "Orrin, Vela", "mix_name": "Radio Edit",
                      "duration_seconds": 201, "same_mix": false}]},
  {"path": "/music/new/notes.txt", "outcome": "skipped", "code": "not_audio", "reason": "not an audio file rekordbox plays (...)"}],
 "analysed": false, "not_analysed": "...", "take_back": "...", "run": {"id": 21, ...}}
```

Each file's `outcome`:

- `imported`: the new track's `id`, `title` and `artist` (the title is the
  file's name when its tags give none). Use the `id` for everything after.
- `would_import`: the same in a dry run, without an `id`.
- `already_in_library`: a track already holds this path; its `id`, `title`
  and `artist`. Nothing is changed or replaced. This is decided at the
  write, against the Library as it is then: a track removed while the import
  was reading is not answered here, its file is imported as a new track (a
  dry run answers from the Library as it reads at that moment).
  When nothing is at the path now, `note` says the file is missing: the
  track is still that track. "Already" means the same path, compared as
  text once resolved as above: the same audio under another path, or the
  same file through a link, is a new track.
- `skipped`, with `reason` and a `code`: `not_audio` (not mp3, m4a, aac,
  flac, wav, aiff, aif, ogg or opus), `missing`, `unreadable` (the file
  system would not open the path as written, its tags could not be read, or
  a folder could not be listed: the reason says which), `not_a_file`,
  `no_audio_files` (a folder with none under it), `not_representable` (the
  path is not Unicode, so the Library cannot hold it as the path it is:
  that one file is skipped, named or found in a folder, and no other file
  is imported in its place; rename it), `not_absolute` (only from MCP or
  the service: the CLI resolves a relative path itself).

`likely_copies`, on an `imported` or `would_import` file, lists tracks the
Library already held under other paths with the same title (a mix name at
its end set aside) and the same artists in any order, by the comparison
`lookup check` makes: each with `id`, `title`, `artist`, `mix_name`,
`duration_seconds`, and `same_mix` (the same mix name and length to two
seconds). It is information only: the file is imported all the same and
nothing is replaced. A file with no artist in its tags matches nothing, and
neither does a title with nothing left to compare (only punctuation, such
as "!!!").

**What a new track has and lacks.** It has what the file's tags say (title,
artist, album, genre, label, year, comment, a key the tag names), its length,
bitrate and sample rate, and today as its date added (`tracks date-added`
sets another). It is **not analysed**:
no tempo, beat grid, waveform or analysed key, and no artwork.
[`tracks analyze`](#wreckordbox-tracks-analyze) gives it all of these; a track
imported in the window with Auto Analysis on is analysed at once, one imported
here is not. `tracks artwork fill ID --apply` takes only the cover from the
file. With no Prep colour, the track is in Intake.

**Taking it back.** An import is outside the window's Undo history, and
`runs unwind` does not reverse it. The Ledger records the import by name, in
your Run: `runs show` lists one entry, not reversible, whose
`payload.added` names each added track and its path
(`[{"track": "24215896", "path": "/music/new/night-signal.flac"}]`). To take
a track back out: `tracks remove ID --confirm`, which is permanent and the
DJ's to ask for. The audio file stays where it is, so it can be imported
again.

**In a Run you named (`--run`)** each added track counts toward that Run's
backup like any track the Run changes: the import that takes the Run over
the threshold is backed up first, and the answer's `large_run` says what was
decided.

**`recording_pending: true`, with a `warning`,** means the tracks were added
and the Ledger entry that names them could not be written yet: `runs show`
lists it under `pending_recording`. Tell the DJ, and do not change the
Library again until it is resolved (`runs spills`).

With `--dry-run` the answer is the same with `would_import` in place of
`imported`, and nothing is written anywhere: no Run, no Ledger entry, no
event. A dry run is not refused under Library Protection. An import that
adds nothing (every file already held or skipped) changes nothing: no Run,
no new generation, no event. MCP: `read_import` (the dry run),
`change_import`.

Fails, each for the whole call and before anything is added:
`library_protected`, `stick_protected` (the Library is on a locked Stick),
`write_refused`, `too_many_files` (more than 200 audio files, counted as
the folders are listed, so a folder of thousands of audio files is refused
as this), `walk_limit` (the folders named could not be walked to the end:
more than 20000 entries in all, audio or not, or a folder more than 16
levels below the nearest folder you named, in whatever order you named
them; the message says which; a dry run fails the same way, so no answer
ever leaves files out unsaid), `bad_request` (no path). Name a smaller folder, or the
files themselves.

### `wreckordbox tracks analyze`

**Changes the Library** (not with `--dry-run`): analyses tracks as Track >
Analyze Track in the window does: BPM, beat grid, key, length and waveforms,
and the file's cover for a track with no artwork. `tracks analyse` is the same
command. Arguments: `<TRACK_ID>...`, or `--unanalyzed` for every track in the
Library that has no analysis yet; `--dry-run`; `--force`; and the Run options
(`--run`, `--source`, `--description`). No network. The audio files are only
read: a key is written to the Library, never into a file's tags, whatever the
window's setting for that is.

```sh
wreckordbox --json tracks analyze 24215896 24215897 --source agent:claude
```
```json
{"dry_run": false, "analysed": 1, "would_analyse": 0, "already_analysed": 0, "locked": 0, "failed": 1, "generation": 5,
 "tracks": [
  {"id": "24215896", "title": "Night Signal", "artist": "Vela & Orrin", "outcome": "analysed", "bpm": 124.0,
   "key": "Am", "beats": 768, "duration_seconds": 372, "artwork_filled": true},
  {"id": "24215897", "title": "Low Tide", "artist": "Marlow Finch", "outcome": "failed", "code": "audio_missing",
   "reason": "the audio file is missing: ..."}],
 "settings": {"mode": "rbxport", "min_bpm": 70.0, "max_bpm": 180.0, "detect_key": true, "key_notation": "classic",
              "first_beat_cue": false},
 "settings_from": "window", "take_back": "...", "run": {"id": 21, ...}}
```

Each track's `outcome`:

- `analysed`: its `bpm`, `key`, `beats` and `duration_seconds` as the Library
  now has them. `first_beat_cue_ms` says where a memory cue was added, and
  `artwork_filled` that the cover was. `warnings` say what is missing: when no
  steady tempo was found in the BPM range there is no `bpm` and no beat grid.
- `would_analyse`: the same in a dry run, which decodes nothing.
- `already_analysed`: left alone. `--force` analyses it again, which **replaces
  its beat grid with any correction the DJ made to it**, for good. Ask first.
- `locked`: its analysis is locked in the window. Never analysed, `--force` or
  not.
- `failed`, with a `code` and `reason`: `audio_missing`, `audio_unanswered`
  (the disk holding it did not answer), `audio_decode_failed`, `not_saved`.
  One that fails does not stop the others, and the command still succeeds:
  read `failed`.

**Settings.** It uses the window's Preferences > Analysis (`settings_from:
"window"`), which the window leaves for it each time it starts and whenever
one is changed; until a window of this version has run, the window's defaults
(`"defaults"`). `--bpm-range 90-150`, `--key true|false` and
`--first-beat-cue true|false` choose otherwise for this command only.

**How long.** Several seconds a track, a few at once. The CLI asks for eight
tracks at a time and says each on stderr as it is done (not with `--json`);
every batch is saved as it finishes, so stopping the command keeps what is
done, and running it again with `--unanalyzed` goes on from there. More than
eight tracks without `--run` are in one Run made for the command. A command
stopped by hand leaves that Run open: `runs finish` it.

**Taking it back.** `runs unwind` does not reverse an analysis, and it is
outside the window's Undo history. The Run has one entry per track, whose
`payload.analysed` keeps its BPM, key and analysis path `before` and `after`;
the earlier beat grid and waveforms are only in a backup. With `--run` each
track counts toward that Run's backup.

A dry run writes nothing and is not refused under Library Protection. MCP:
`read_analyze` (the dry run), `change_analyze`.

Fails, each for the whole call: `track_not_found`, `invalid_settings` (the BPM
range: 40 to 300, slowest first), `library_protected`, `stick_protected`,
`write_refused`. Turned on part-way, Library Protection stops the command: the
tracks already done stay, and the rest are `failed` with that code.

### `wreckordbox tracks apply`

**Changes the Library** (not with `--dry-run`): many tracks' MyTags and ratings
in one call and one Run. Arguments: `<FILE>`, a JSON file, or `-` for standard
input; `--dry-run`; `--backup`; `--comments`; and the Run options (`--run`,
`--source`, `--description`).

```json
{"create_tags": [{"category": "Mood", "name": "Hazy"}],
 "tracks": [
   {"id": "10001", "rating": 4, "add_tags": ["Mood/Hazy"], "remove_tags": ["700003"]},
   {"id": "10002", "add_tags": ["Mood/Hazy", "Situation/Peak"]}]}
```

- `tracks`: each track once, by its `id`, with only what is to change.
  `rating` is 0 to 5 (0 clears it). `add_tags` and `remove_tags` name a MyTag
  by its identifier or as `Category/Name`; the track's other tags stay.
- `create_tags`: MyTags to make first, at the end of a `category` (its
  identifier or its name). One that is there already is used as it is.

```sh
wreckordbox --json tracks apply changes.json --source agent:claude
```
```json
{"dry_run": false, "created_tags": ["Mood/Hazy"], "changed": 2, "tags_added": 3, "tags_removed": 1,
 "ratings_changed": 1, "generation": 6,
 "tracks": [
  {"id": "10001", "title": "Fixture Track 1", "changed": true, "added": ["Mood/Hazy"],
   "removed": ["Situation/Warm-up"], "rating": {"from": 0, "to": 4}},
  {"id": "10002", "title": "Fixture Track 2", "changed": true, "added": ["Mood/Hazy", "Situation/Peak"]}],
 "take_back": "...", "run": {"id": 12, ...}}
```

The answer says what differs, not what was asked: a track that is as asked
already is `changed: false`, and the same file applied twice changes nothing
the second time and makes no Run.

**All or nothing.** Everything is checked before anything is written. One change
that cannot be made refuses the file with `invalid_changes`, whose message
lists every problem (the first 20) by its place in the file. `--dry-run` makes
the same checks, and is not refused under Library Protection.

**A backup first.** `--backup` backs up the Library and its Sidecar before the
write, and `large_run.backup.path` says where. Without it, that is done only
for a Run over the DJ's backup threshold (200 tracks unless set otherwise).

**Taking it back.** `runs unwind` puts back every tag and rating. In the window
the tags are one Undo step and the ratings another. A MyTag created here stays,
empty: deleting it is the DJ's (`mytags delete`). Unlike `tracks rate`, a rating
or tag a track already has is not recorded as the DJ's confirmation of it.

MCP: `read_apply` (the dry run), `change_apply`.

Fails: `invalid_changes`, `bad_request` (the file is not JSON, has a field not
named above, or holds no changes), `library_protected`, `stick_protected`,
`write_refused`, `run_backup_failed`. When a write fails part-way, the message
says what of the file was written before it; applying the file again makes only
what is missing.

### `wreckordbox cues`

A track's memory cues, hot cues and loops: `list` reads them, `remove`
takes some away. Adding and moving cues is done in the window.

### `wreckordbox cues list`

Reads only. Argument: `<TRACK_ID>`. The track's cues in the player's order
(by position), each with the `id` that `cues remove` takes, `kind`
(`memory` or `hot`), the hot cue's `slot` letter, `position_ms`, `time`,
and for a loop `loop_out_ms` and `active_loop`.

```sh
wreckordbox --json cues list 10001
```
```json
{"track": "10001", "title": "Glass Harbour", "cues": [
  {"id": "c41", "kind": "memory", "position_ms": 1000, "time": "0:01.00"},
  {"id": "c42", "kind": "hot", "slot": "A", "position_ms": 17000, "time": "0:17.00"}]}
```

Fails: `track_not_found`.

### `wreckordbox cues remove`

**Changes the Library.** Removes the cues named from one track, only when
the DJ asked for those cues to go. Arguments: `<TRACK_ID> <CUE_ID>...`
(ids as `cues list` prints them), with `--run`, `--source` and
`--description` as on every edit. All of the cues named are removed or,
when one is not a cue of that track, none (`cue_not_found`). Answers
the cues `removed` (as they were), those `remaining`, and `run`. It is one step of the window's Undo
history ("Remove cues"), and `runs unwind` of its Run puts the removed cues
back as they were: position, colour, name, hot-cue slot and loop. A pad that
another cue has taken since refuses the whole Unwind ("Hot Cue A has been set
since"); a cue changed since is kept as `changed_since`. The
window is told to read the track's cues again. There is no proposal kind
for cues: a cue removal is not held for Review, and it is refused while
"Assistants may only propose" is on.

```sh
wreckordbox --json cues remove 10001 c41 --source agent:cue-tidier
```
```json
{"track": "10001", "title": "Glass Harbour", "removed": [{"id": "c41", "kind": "memory", "position_ms": 1000, "time": "0:01.00"}],
 "remaining": [{"id": "c42", "kind": "hot", "slot": "A", "position_ms": 17000, "time": "0:17.00"}],
 "run": {"id": 21}}
```

Fails: `track_not_found`, `cue_not_found`, `library_protected`,
`write_refused`.

### `wreckordbox mytags`

The group for MyTag categories and tags. Takes the Run options. The changing
commands take `--comments` to also rewrite the tracks' comments with their
MyTags (pass it when the DJ's rekordbox puts MyTags into comments).

### `wreckordbox mytags list`

Reads the categories and tags in stored order, with how many tracks carry each.

```sh
wreckordbox --json mytags list
```
```json
{"categories": [{"id": "700001", "name": "Situation",
  "tags": [{"id": "700002", "name": "Peak", "tracks": 0}, {"id": "700003", "name": "Warm-up", "tracks": 0}]}]}
```

### `wreckordbox mytags show`

Reads the MyTags one track carries. Argument: `<TRACK_ID>`.

```json
{"id": "10001", "title": "Fixture Track 1", "my_tags": [{"id": "700003", "name": "Warm-up", "category": "Situation", "category_id": "700001"}]}
```

Fails: `track_not_found`.

### `wreckordbox mytags tracks`

Reads the tracks carrying a tag, in collection order. Arguments: `<TAG_ID>`,
`--limit` (50).

```json
{"my_tag": {"id": "700003", "name": "Warm up", "category": "Situation", "category_id": "700001"},
 "total": 2, "tracks": [{"id": "10001", "title": "Fixture Track 1", "artist": "", "bpm": 128.01, "key": "", "rating": 4}]}
```

Fails: an unknown tag identifier.

### `wreckordbox mytags create`

**Changes the Library**: adds a tag at the end of a category. Arguments:
`<CATEGORY_ID> <NAME>` (unique in the category). Answers the new tag and the
Run. Not an Undo step (delete the tag to take it back). Fails: a duplicate
name, an unknown category, `library_protected`.

### `wreckordbox mytags create-category`

Always refused (`my_tag_category_limit`): rekordbox fixes the categories at
four. Rename one with `mytags rename` instead. Exists so the refusal is
explained.

### `wreckordbox mytags rename`

**Changes the Library**: renames a tag or a category; tracks keep the tag.
Arguments: `<ID> <NAME>`, `--comments`. Not an Undo step: rename it back to
take it back.

```sh
wreckordbox --json mytags rename 700003 "Warm up" --run 1
```
```json
{"id": "700003", "kind": "tag", "name": "Warm up", "previous_name": "Warm-up", "generation": 8, "run": {...}}
```

### `wreckordbox mytags move`

**Changes the Library**: moves a tag within its category, or a category among
categories. Arguments: `<ID> <POSITION>` (from 1; past the end is the end).

### `wreckordbox mytags reorder`

**Changes the Library**: puts every tag of one category, or every category, in
the order given. Arguments: `<ID>...`, each exactly once. Fails with
`bad_request` when one is missing or repeated.

### `wreckordbox mytags merge`

**Changes the Library**: every track carrying `<FROM_TAG_ID>` is given
`<INTO_TAG_ID>`, then the first tag is deleted. `--comments`. This empties the
window's Undo history, as the window's own merge does; ask first.

### `wreckordbox mytags delete`

**Changes the Library**: deletes a tag and takes it off every track. Argument:
`<TAG_ID>`, `--comments`. Empties the window's Undo history; ask first.

### `wreckordbox mytags assign`

**Changes the Library**: puts a tag on tracks; a track that has it is left as
it is. Arguments: `<TAG_ID> <TRACK_ID>...`, `--comments`.

```sh
wreckordbox --json mytags assign 700003 10001 10002 --run 1
```
```json
{"changed": 2, "generation": 4, "my_tag": {"id": "700003", "name": "Warm-up", ...},
 "tracks": [{"id": "10001", "title": "Fixture Track 1", "changed": true}, ...], "run": {...}}
```

Fails: unknown tag, `track_not_found`, `library_protected`.

### `wreckordbox mytags unassign`

**Changes the Library**: takes a tag off tracks; the tag stays. Same arguments
and result as `mytags assign`.

### `wreckordbox playlists`

The group for the playlist tree. Takes the Run options.

**Naming a playlist.** Everywhere a command takes a playlist or a folder
(`playlists ...`, `--parent`, `tracks query --playlist`,
`intensity measure --playlist`, `mutants create|list --playlist`,
`stick dry-run|load`, and the MCP tools that mirror them) give its
identifier or its exact name. An identifier is tried first. A name more than
one list carries is refused (`bad_request`) with the candidates:
`2 playlists are named "Warm-up"; name one by its identifier: 900004
(playlist in Gigs / Friday), 900009 (playlist at the top level)`. Answers and
the Ledger always carry identifiers.

### `wreckordbox playlists tree`

Reads folders, playlists and intelligent playlists (with their rule).

```json
{"playlists": [{"id": "900000", "name": "Playlist 0", "kind": "playlist", "parent_id": null, "depth": 1, "tracks": 5}]}
```

### `wreckordbox playlists tracks`

Over MCP, ask for `include_recipe: true` on page one to include the linked Recipe text.

Reads a playlist's tracks in order (an intelligent playlist: what its rule
admits now; a folder: every playlist in it). Arguments: `<ID|NAME>`, `--limit` (50).

```json
{"playlist": {"id": "900000", "name": "Playlist 0", "kind": "playlist"}, "total": 5,
 "tracks": [{"position": 1, "entry_id": "fixture-song-...", "id": "10000", "title": "Fixture Track 0", ...}]}
```

`entry_id` names one entry of the playlist: what `playlists reorder` and
`mutants create` take.

### `wreckordbox playlists remove`

**Changes the Library**: takes every entry of each track out of a playlist; a
Mutant of an entry goes with it. Arguments: `<PLAYLIST_ID> <TRACK_ID>...`.

### `wreckordbox playlists delete`

**Changes the Library**: deletes a playlist, or a folder and everything in it,
with its Mutants. Argument: `<PLAYLIST_ID>`. Ask first.

### `wreckordbox playlists reorder`

**Changes the Library**: puts the entries in a new order; Mutants stay on
their entries. Arguments: `<PLAYLIST_ID> <ENTRY_ID>...`, every entry once.

### `wreckordbox playlists copy`

**Changes the Library**: copies a playlist beside it, with its tracks in order
and a copy of each Mutant. Arguments: `<PLAYLIST_ID>`, `--name NAME`
(default: the name and "copy").

```sh
wreckordbox --json playlists copy 900000 --name "Warm-up set" --source agent:claude
```
```json
{"from": "900000", "playlist": "2578147643", "name": "Warm-up set", "tracks": 5, "mutants": [], "generation": 7, "run": {...}}
```

### `wreckordbox playlists create`

**Changes the Library**: makes a playlist, optionally in a folder and with its
first tracks in the order given. Arguments: `<NAME> [TRACK_ID]...`,
`--parent FOLDER_ID` (default: the top level), `--at POSITION` (its place
among the folder's items, from 1; default: last). A parent that is a playlist
is refused (`not_a_folder`); an unknown track (`track_not_found`) makes
nothing.

```json
{"playlist": "3286034227", "name": "Warm-up", "kind": "playlist", "parent": "root",
 "added": ["<entry_id>", "<entry_id>"], "generation": 9, "run": {...}}
```

### `wreckordbox playlists create-folder`

**Changes the Library**: makes a folder. Arguments: `<NAME>`, `--parent
FOLDER_ID`, `--at POSITION`. Same result as `playlists create`, with
`"kind": "folder"` and no `added`.

### `wreckordbox playlists add`

**Changes the Library**: adds tracks to a playlist, at the end or from a
position. Arguments: `<PLAYLIST_ID> <TRACK_ID>...`, `--at POSITION` (from 1),
`--allow-duplicates` (otherwise a track already in it is skipped and listed in
`skipped`). An intelligent playlist's tracks are its rule's: refused
(`not_a_playlist`), as `remove` and `reorder` are.

```json
{"playlist": "900000", "added": ["<entry_id>"], "skipped": ["10001"], "generation": 10, "run": {...}}
```

### `wreckordbox playlists rename`

**Changes the Library**: renames a playlist, folder or intelligent playlist.
Arguments: `<PLAYLIST_ID> <NAME>`.

```json
{"playlist": "900000", "name": "Closing", "parent": "root", "at": 1, "generation": 11, "run": {...}}
```

### `wreckordbox playlists move`

**Changes the Library**: moves a playlist or folder, with everything in it,
into a folder or back to the top level. Arguments: `<PLAYLIST_ID>`, `--parent
FOLDER_ID` (default: the top level), `--at POSITION`. A folder never goes
inside itself (`write_refused`). Same result as `playlists rename`.

### `wreckordbox history`

The group for play history. Reads only.

### `wreckordbox history list`

Reads the occasions history was recorded on, oldest first.

```json
{"occasions": [{"id": "800000", "name": "HISTORY 2026-09-01", "folder": "2026/September", "tracks": 5}]}
```

### `wreckordbox history tracks`

Reads what was played on one occasion, in order. Arguments: `<ID>`, `--limit`.

```json
{"occasion": {"id": "800000", ...}, "total": 5, "tracks": [{"position": 1, "id": "10000", "title": "Fixture Track 0", ...}]}
```

### `wreckordbox protection`

Without a subcommand: reads whether Library Protection is on. It counts as on
until someone turns it off, including on a machine where the window never ran.

```json
{"protect_library": true, "revision": 0}
```

### `wreckordbox protection on`

Changes the protection switch (not the Library): every Library change is
refused, here and in the window, until it is turned off. Always safe to run.

```json
{"protect_library": true, "previous": false, "revision": 2}
```

A turn that changes the switch (on or off) is recorded in the Ledger: one
entry of kind `library_protection`, not reversible, with `before`, `after` and
`dj_asked`, in a Run under `--source` (`tool:wreckordbox` without one). The
answer then carries `run`. A turn that changes nothing records nothing, and
the window's own switch, which only the DJ's hand turns, is not recorded.

### `wreckordbox protection off`

Changes the protection switch: lets the Library be changed. **Only when the
DJ asks for exactly that.** Unlike the window, it does not ask whether a backup
exists. Give your source, so the Ledger says who turned it:
`wreckordbox protection --source agent:NAME off`. MCP: `change_protection_off`,
with the same explicit DJ-request rule: its required argument `dj_asked` must
be `true` (the DJ asked, in so many words, for Library Protection to be turned
off), which is recorded with the turn; the tool is marked as one a person
should confirm (`destructiveHint`). Never call it to get past a
`library_protected` refusal.

What a `library_protected` refusal says depends on who is told. A change under
an `agent:*` source, or joined to an agent's Run, is told: "Library Protection
is on. Turning it off is the DJ's decision: ask him to turn it off in
Preferences, then try again." Pass that on and stop. The DJ's own hand (the
window, `--source dj`, or no source) is told how to turn it off.

### `wreckordbox assistants`

The group for how AI assistants may interact with the Library. Takes `--source`
and `--description` when changing a switch.

### `wreckordbox assistants propose-only`

Without a subcommand: reads whether "Assistants may only propose" is on (default
off). Kept in the shared state folder beside Library Protection and mirrored in
Preferences › Assistant.

```json
{"propose_only": false, "revision": 0}
```

### `wreckordbox assistants propose-only on`

Changes the switch (not the Library): every Library edit whose source is
`agent:*` (explicit `--source agent:*`, joining an agent's Run, or an MCP tool
call) is refused at the service's single edit path with error code
`propose_only` and a message directing the assistant to record a Fact for
Review instead. Sidecar writes (Facts, Runs, Decisions) remain allowed, and
edits by `dj`, `tool:*` and the window itself are unaffected. Always safe to
run. Recorded in the Ledger (`assistants_propose_only`) when the state changes.

```json
{"propose_only": true, "previous": false, "revision": 1}
```

### `wreckordbox assistants propose-only off`

Changes the switch: allows `agent:*` sources to edit the Library directly again
(subject to Library Protection). **Only when the DJ asks for exactly that.**
Recorded in the Ledger with `--source`. Never run it to get past a
`propose_only` refusal.

### `wreckordbox stick`

The group for Sticks (USB drives for the decks). Every Stick is protected
until unlocked; an unlock ends when it is ejected, removed or put back. A
Spare stick carries an empty `.rbxport-disposable` file at its root; any other
is a Gig stick.

### `wreckordbox stick status`

Reads whether one Stick is protected. Argument: `<STICK>` (its mount folder).

```json
{"name": "SPARE", "protected": true, "spare": true, "revision": 0}
```

### `wreckordbox stick unlock`

Changes Stick Protection: lets the Stick be written to. **The DJ's decision
only; never unlock a Stick the DJ did not name.** A Gig stick needs
`--name NAME`, its name typed. Not an MCP tool. Fails with `bad_request` for a
Gig stick without its name.

### `wreckordbox stick lock`

Changes Stick Protection: protects the Stick again. Always safe. It answers
only once any write to the Stick has finished. If the Stick does not answer
within a few seconds it fails and says so; the unlock recorded for that Stick
is ended all the same, so check with `stick status` when the disk answers.

### `wreckordbox stick list`

Reads the mounted Sticks: kind, whether protected, last load, room.

```json
{"sticks": [{"name": "SPARE", "path": "/run/media/dj/SPARE", "kind": "spare", "protected": true,
  "free_bytes": 4116152320, "total_bytes": null, "last_loaded": null, "playlists": null, "tracks": null, "unfinished_write": false}]}
```

A Stick that is mounted but did not answer in time is listed with
`"not_answering": true`, protected, and nothing else known of it. It is still
plugged in: do not treat it as removed, and do not act on another Stick in
its place. Ask again in a moment.

### `wreckordbox stick dry-run`

Reads the Library and the Stick and writes nothing: what loading these
playlists would do. Arguments: `<STICK> <PLAYLIST_ID>...` (identifiers or
exact names; a folder stands for everything in it).

```sh
wreckordbox --json stick dry-run /run/media/dj/SPARE 900000
```
```json
{"plan": "fc8addee8874454bb1f65299a917cd2c", "playlists": [{"id": "900000", "name": "Playlist 0"}],
 "changes": {"counts": {"tracks_added": 3, "tracks_changed": 0, "tracks_removed": 0, "tracks_missing": 2,
                        "playlists_created": 1, "playlists_removed": 0, "native_stems": 0, ...},
             "tracks": {"added": [...], "missing": [{"id": "10003", "title": "Track 003"}], ...},
             "playlists": {"created": ["Playlist 0"], ...}},
 "space": {"needed_bytes": 3729728, "free_before": 4097490944, "free_after": 4094634848, "shortfall_bytes": null},
 "not_loadable": null, "stick": {...}}
```

`missing` tracks have no audio file to copy. `tracks.kept` and
`playlists.kept` (counts `tracks_kept`, `playlists_kept`) are what another
writer put on the Stick (rekordbox on another computer): they stay as they
are, their audio neither copied nor counted in `space`. `changes.settings`
lists the deck's five settings files (`DEVSETTING.DAT`, `MYSETTING.DAT`,
`MYSETTING2.DAT`, `DJMMYSETTING.DAT`, `djprofile.nxs`), each `write` (from the
Library's My Settings, or rekordbox's defaults for `DEVSETTING.DAT`), `keep`
(the Stick's own), `replace` (only with `--replace-settings`, on the dry run
and the load alike) or `unavailable` (the Library has none: carry them with
`library rebuild-from-stick`). Fails: an unknown playlist, a path that is not a
mounted Stick.

### `wreckordbox stick load`

**Writes to a Stick**: exactly what the dry run reported. Arguments:
`<STICK> <PLAYLIST_ID>... --plan <PLAN_ID> [--replace-settings]`. Refused with `stick_protected`
unless the DJ unlocked the Stick; refused when the plan is not from a dry run
of this very load in the last ten minutes, or anything changed since; refused
before writing when it would not fit. Exits 1 unless everything planned was
written. Only on the DJ's word.

### `wreckordbox library`

The group for whole-Library work. Takes `--run`, `--source` and
`--description` like the other editing groups.

### `wreckordbox library rebuild-from-stick`

Reads a Stick (only reads it: no recovery, no lock made) and a music folder,
and **changes the Library** to match the Stick: each Stick track is linked to
its file in the music folder (never copied from the Stick), with its rating,
colour, comment, date added, My Tags, and, for a track with no analysis of its own here,
the Stick's BPM, key, cues, loops and beat grid; the playlist tree is rebuilt
in the Stick's order (a repeated entry kept); MyTags retain the Stick's order within each category, followed by Library-only tags in their existing order. The My Tag categories are mapped
by slot and renamed to the Stick's names. Arguments: `<STICK> --music <FOLDER>
[--dry-run] [--accept-retagged] [--accept-uncertain] [--names-only]`. MCP:
`read_rebuild_from_stick`, `change_rebuild_from_stick` (marked as a change a
person should confirm).

Always run `--dry-run` first and show the DJ the counts. A dry run writes
nothing to the Stick, the music folder or the Library; it may create
temporary files (a copy of the Stick's database when it has companion files)
and the service's own runtime files in the system's temp and state folders.

Matching: a track is linked to the one file of exactly its Stick copy's size
whose name starts with the whole of the Stick's file name (compared with case
folded and the characters FAT cannot hold as `_`; rekordbox may cut a name
short, keeping its first 41 characters and adding `-1`, `-2`, ...) and, where the Stick records a length, whose length agrees within a
second (`--names-only` skips reading lengths, for a slow network folder).
Several files of that size are `ambiguous`; one whose name agrees only over its
first 20 characters, or whose length differs, is `uncertain` and linked only
with `--accept-uncertain`; a file of the same name and another size
(`different_size`, retagged) only with `--accept-retagged`. Nothing else is
guessed.

Applying: a backup of the Library is taken first (no backup, no rebuild) and
named in the answer (`backup`) and the Run. A track already in the Library at
that file is not added again; the Stick's rating, colour and comment replace
its own, the earlier of the two dates added stands, My Tags are only added, and its own analysis is kept. Existing
folders and playlists of the same name in the same place are reused one to one
and put in the Stick's order. One import Run under your source and one change
event. The Run is the rebuild's own and is answered as `run` (MCP: `run_id`):
`--run` is refused, since an import never joins another Run. `runs unwind`
cannot reverse an import Run; what puts the Library back is the backup, which
the DJ restores (`backup restore`, never an agent). The MCP receipt says so:
its `unwind` is that restore command for the DJ, not a `runs unwind`. If an apply stops part way, its answer has `"complete": false` and
`incomplete` (what was done and the advice) and the command exits 1: what it
wrote is kept; run it again to finish (it does only what is still to do), or
the DJ restores the backup. Play history is not carried. The Stick's five
settings files are carried into the Library's My Settings (`settings`: each
`carry`, `absent` or `damaged`), so the next `stick load` gives them to the
Sticks it loads.

```sh
wreckordbox --json library rebuild-from-stick /run/media/dj/GIG --music ~/Music --dry-run
```
```json
{"dry_run": true, "format": "one_library", "complete": true, "backup": null,
 "matched": [{"title": "...", "file": "/.../x.aiff", "retagged": false, "uncertain": false, "existing": null,
              "values": [{"value": "rating", "outcome": "set", "to": 4}, ...]}],
 "unmatched": [{"title": "...", "reason": "uncertain", "candidates": ["/.../other mix.aiff"]}],
 "playlists": [{"path": "Sets/Friday", "folder": false, "action": "create", "tracks": 12, "left_out": []}],
 "my_tags": [{"name": "Vibe", "slot": 2, "library_name": "Mood", "rename": true, "tags": [...]}],
 "values": {"rating": 3, "colour": 2, "my_tags": 3, "analysis": 2}, "not_carried": [...]}
```

Fails with `stick_unreadable` (no rekordbox library, or an unfinished write:
the DJ settles it in the window), `music_folder_unreadable`,
`library_protected`, `run_backup_failed` (no backup could be taken), or
`my_tag_name_taken` (a slot's new name is taken by a category left as it is);
in each case nothing is written.

### `wreckordbox stems`

The group for Stems in the Sidecar and Native stems on a Spare stick.

### `wreckordbox stems separate`

Changes the Sidecar (never the Library): separates a track into four Stems.
**Takes over twenty minutes a track; only when the DJ asks.** A track with
current Stems is not separated again. Argument: `<TRACK_ID>`. Progress on
standard error; interrupting the command does not stop the service's work.

### `wreckordbox stems show`

Reads the Stems the Sidecar holds for a track.

```json
{"track": {"id": "10001", "title": "Fixture Track 1"}, "stems": null, "previous": []}
```

### `wreckordbox stems write`

**Writes to a Stick**: a track's Stems as Native stems under `STEMS/`.
Arguments: `<TRACK_ID> <STICK>`. Refused unless the Stick carries the Spare
stick marker and already holds an export of the track, and the track has
current Stems.

### `wreckordbox facts`

The group for Facts: what is known about a track, with its source and
confidence, in the Sidecar. Never changes the Library.

### `wreckordbox facts record`

Changes the Sidecar: one Fact. Arguments: `<TRACK_ID> <KIND> <VALUE>...`
(text as it is; several values for a list kind; anything else as JSON),
`--source` (required unless `--run`), `--confidence 0..1` (not for `dj`),
`--reason TEXT` (optional plain text, up to 500 characters, stored with the
Fact and shown in `facts show` and Review), `--run`, `--description`.
The same source recording the same kind again replaces its own earlier Fact;
another source's stays beside it.

For a Tag schema dimension, `--add <TERM>...` and `--remove <TERM>...` propose
removing or replacing named terms without disturbing unrelated tags the DJ set
in that dimension (only for non-DJ proposals; plain positional terms remain
add-only in multi-tag dimensions). For the Library's native Genre text column
(rekordbox's Genre column, separate from the Tag schema's `genre` tree), use
the built-in `genre_field` kind. Use `label` for the native Label field.

```sh
# With a reason shown in Review:
wreckordbox --json facts record 10002 energy 2 --source agent:claude --confidence 0.82 \
  --reason "Intensity 0.71 sits on the median of Energy 2 tracks" --run 1

# Tag removal and replacement on a Tag schema dimension:
wreckordbox --json facts record 10001 genre --remove progressive --add downtempo \
  --source agent:claude --confidence 0.85 \
  --reason "Downtempo feel rather than Progressive" --run 1

# Native Genre text field (distinct from the Tag schema's genre tree):
wreckordbox --json facts record 10001 genre_field "Indie Dance" \
  --source agent:claude --confidence 0.88 \
  --reason "Original release is Rock, but this remix plays as Indie Dance" --run 1
```
```json
{"created_run": false, "facts": [{"id": 1, "track_id": "10002", "kind": "energy", "value": 2,
  "nature": "judgement", "confidence": 0.82, "source": {"kind": "agent", "name": "claude"}, "run": 1,
  "stale": false, "reason": "Intensity 0.71 sits on the median of Energy 2 tracks", ...}],
 "marked_stale": [], "run": {...}}
```

Fails: `invalid_source` (no source and no Run), an undeclared kind or a value
of the wrong type (including overlapping `--add`/`--remove` terms or `--remove`
with `--source dj`), `bad_request` (reason over 500 characters or control
characters), `track_not_found`, an invalid kinds file, or a mistake in a Tag
schema that governs the kind being recorded. A term of a Tag schema dimension that
is not one of its terms but is near some (given without its parent, as
`melodic` for `house-melodic`; in another case; with a slip) is refused
with them first: `genre has no "melodic"; did you mean house-melodic,
techno-melodic? genre is one of: ...`. Record the one you meant; when two
are offered, the track's other tags or the DJ decide which.

**A value the DJ already rejected.** The DJ's rejection is of the suggestion
(this track, field, value and source): the same value from the same source
is recorded but never shown in Review again. The answer then carries
`warnings`, and the text output a `Warning:` line:

```json
{"facts": [{"id": 9, ...}], "warnings": [{"fact": 9, "track": "10002", "kind": "energy", "value": 4,
  "rejected_on": "2026-11-29", "rejection": 41,
  "message": "previously rejected on 2026-11-29: recorded but not shown; propose a different value or ask the DJ"}]}
```

`--dry-run` records nothing: it makes every check a recording makes and
answers `{"dry_run": true, "would_record": 1, "warnings": [...]}` (the
message then reads `it would be recorded but not shown`). Use it before
proposing again a value you proposed before. Do not get round a rejection
with another source name: tell the DJ.

### `wreckordbox facts record-many`

Changes the Sidecar: many Facts in one Run, all or none. Reads one JSON object
per line (or a JSON array) from standard input or `--file PATH`:
`{"track": "10003", "kind": "genre", "value": {"add": ["downtempo"], "remove": ["progressive"]}, "confidence": 0.8, "reason": "Downtempo rather than Progressive"}`.
`--source`, `--confidence`, `--reason`, `--run`, `--description` apply to every
line that does not say them. `--dry-run` and `warnings` as for
[`facts record`](#wreckordbox-facts-record). Fails: `bad_request` ("there are
no Facts to record") and the `facts record` errors, naming the line.

### `wreckordbox facts stale`

Reads the Facts that can no longer be accepted or projected as they stand.
Changes nothing. Options: `--source SOURCE` (only that source's: pass your
own, and measure those again without being asked), `--track ID` (repeat).

```sh
wreckordbox --json facts stale --source agent:claude
```
```json
{"count": 1, "stale": [{"fact": 12, "track": "10004", "title": "Fixture Track 4", "field": "first_beat",
  "source": {"kind": "agent", "name": "claude"}, "why": "grid changed since measured", "waiting": true,
  "remedy": "measure again against the grid as it is now (`wreckordbox grid first-beat 10004`) and record the new value; it replaces this Fact"}]}
```

- `grid changed since measured`: a `first_beat` proposal measured against a
  beat grid the DJ has since edited. It still waits in Review (`waiting`),
  where accepting it is refused; `review waiting` marks it too.
- `audio changed since measured`: a Measurement (a kind `facts kinds` lists
  as a measurement) of audio the track no longer has. It is never projected
  and is not offered in Review.
- Energy, Prep colour, titles, artists, the Genre and Label fields, and tags are
  compared with the Library as it is at each listing, so they do not go
  stale.

### `wreckordbox facts show`

Reads the Facts of a track, newest first. Arguments: `<TRACK_ID>`, `--kind`,
`--all` (also stale, unverified and replaced ones), `--check-audio` (verify
Measurements against the audio; still records nothing).

```json
{"track": {"id": "10001", "title": "Fixture Track 1"}, "facts": [{"id": 1, "kind": "mood", ...}],
 "stale": [], "unverified": [], "reattached": [], "review": []}
```

### `wreckordbox facts kinds`

Reads the declared kinds: Judgement or Measurement, and the value type.
`label` is a built-in text Judgement. An older `[kinds.label]` in
`kinds.toml` may stay if it declares a text Judgement without choices or
bounds. Its existing Facts keep their ids, sources, confidences and reasons.
The text listing notes each compatible declaration it ignored. JSON names them in
`ignored_declarations`. A conflict identifies the incompatible attributes.

A mistake in `kinds.toml` refuses `facts kinds`, `facts record`, `facts record-many`,
`lookup check`, Decision answers that record a Fact, and Review's accept, reject
and reopen. It also refuses reads that
require file declarations, including `schema check`, `schema convert` and
`facts standing` or filtered `facts show` for a custom kind. Review's waiting and
rejected lists, `facts stale`, unfiltered `facts show`, and reads of stored
built-in kinds still answer. Their `kinds_warning` explains the mistake.

If the Tag schema already has a dimension named `label`, its terms keep that
Fact name. Review shows them as tag proposals. Catalogue Labels appear in
`lookup check` under `not_recorded` while the dimension uses that name.

```json
{"file": "/.../kinds.toml", "kinds": [{"name": "energy", "nature": "judgement", "value": "integer", "min": 1.0, "max": 5.0,
  "built_in": true, "reserved": false, "description": "Energy: how intense the track is, 1 to 5. ..."}, ...]}
```

### `wreckordbox facts standing`

Reads which Fact stands for a track and kind, why, and what it superseded.
Arguments: `<TRACK_ID> <KIND>`. Option: `--wait-ms N`.

```json
{"kind": "mood", "standing": {"id": 1, ...}, "reason": {"code": "only_candidate", "message": "..."},
 "superseded": [], "stale": [], "track": {...}, "rules_file": "/.../source-precedence.toml",
 "audio": "checked"}
```

For a kind of Measurement (`intensity`, ...) `audio` says whether the
Measurements were compared with the track's audio file, as in
`intensity show`: `checked`, or `unchecked` with an `audio_note` when the
comparison takes a read of the file that was not done within `--wait-ms`
(default 30000) or the disk is not answering. With `unchecked`, `standing`
is the Measurement as last recorded: do not report it as current; ask again
later. A missing audio file is the error `track_file_missing`.

### `wreckordbox runs`

The group for Runs: pieces of work whose changes belong together.

### `wreckordbox runs start`

Changes the Sidecar: opens a Run. Requires `--source` and `--description`.

```sh
wreckordbox --json runs start --source agent:claude --description "Rate the warm-up selection"
```
```json
{"id": 1, "description": "Rate the warm-up selection", "source": {"kind": "agent", "name": "claude"},
 "started_at": 1794766051209, "finished_at": null, "outcome": null}
```

### `wreckordbox runs finish`

Changes the Sidecar: ends a Run; nothing more is recorded in it. Arguments:
`<RUN_ID>`, `--outcome TEXT`. Answers the Run with `finished_at` set. Fails:
`run_finished` for a Run already ended, or an unknown Run.

### `wreckordbox runs list`

Reads Runs, newest first, with change counts. `--limit`, `--offset`.

```json
{"total": 7, "offset": 0, "limit": 1, "next_offset": 1,
 "runs": [{"id": 7, "description": "...", "source": {...}, "started_at": ..., "finished_at": ..., "outcome": "...", "changes": 0, "counts": []}]}
```

### `wreckordbox runs unwind`

`wreckordbox runs unwind RUN_ID [--dry-run] [--force] [--source SOURCE] [--description TEXT]`

Unwinds a finished Run through the single edit path. The dry run writes nothing
and lists every entry, newest first: `will_reverse`, `changed_since` (kept),
`cannot_reverse` (kind and reason), or `already_reversed`. Each native value
includes the original before/after and current value. Apply recomputes the plan
under the edit gate; a dry run is not permission to overwrite intervening work.

Use your own agent source. An Unwind makes its own Run (`--run` is refused),
records which original entries it reverses, and honours Library Protection.
A Library or Sidecar hosted on a Stick refuses apply even when unlocked; the
dry run remains available. Repeating the same Unwind does not reverse an entry
twice. `--force` explicitly replaces conflicts and retains the actual overwritten
values in the new Run. Use force only when the DJ explicitly asked for those
conflicts to be replaced. Missing native rows cannot be forced.

Supported native kinds: track fields, track MyTags with their comments, MyTag
order, playlist entry order, a playlist saved from a Set plan
(`set_plan_playlist`), a playlist made (`create_playlist`), tracks added to a
playlist (`add_playlist_tracks`), cue edits (`cues`), and Sidecar-only DJ
judgements. The three playlist kinds are compared as one value, the
playlist's state (`playlist:ID`: whether it exists, and its entries in order):
a replaced playlist gets back the order and contents it had, with the entries
that stayed keeping their identifiers; a playlist made, or saved new from a
Set plan, is deleted, with the tracks added to it in the same Run; a playlist
whose entries changed since is kept as `changed_since` (`--force` puts back
the earlier state all the same). A playlist made and a later `playlists
reorder` of it are separate values: unwind the reorder's Run first. Cue rows
come back column for column. Entries recorded before this version keep the
`cannot_reverse` they were written with. Facts and native DJ Fact effects retain their
original rows, sources and Runs when restored. Named-only edits, analysis/audio
file writes, and other kinds lacking a supported durable inverse are reported
as `cannot_reverse`; inspect these instead of claiming the whole Run was undone.
Named-only history kinds include `delete_playlist`, `rename_playlist`,
`move_playlist`, `replace_playlist`, `replace_playlist_contents`, `sort_playlists`,
`remove_playlist_tracks`, `reorder_playlist`, `copy_playlist`,
`create_playlist` for a folder or an intelligent playlist, `playlist_edit`,
`relocate`, `list_removal`, and `window_grid`. To put one of these back by hand:
rename or move the playlist again, add the removed tracks again at their
positions, or ask the DJ to press Undo or delete the copy or folder. `unrecorded`, `permanent`, and `unconfirmed` cannot be reversed
either. Audio key-tag edits (`key_edit`) retain values but have no durable inverse.
Other Sidecar writes without a supported inverse (including Decisions and Mutants)
are also reported by kind; this command does not silently undo only their Facts.
The result's `reversed` counts entries selected for reversal (planned in a dry
run, accepted otherwise). `run` identifies the new Run when anything was reversed.
If accepted changes await Ledger recording, `recording_pending: true` and a
`warning` say so: Fact effects may still be pending. Inspect `runs show` and
resolve the recording failure before retrying; Unwind refuses to plan around
pending Ledger entries or recovery spills.

```sh
wreckordbox --json runs unwind 7 --dry-run
wreckordbox --json runs unwind 7 --source agent:claude --description "Unwind the earlier tagging pass"
```

### `wreckordbox runs show`

Reads one Run and every change it made, in order, with before and after.
Arguments: `<RUN_ID>`, `--limit`, `--offset`.

```json
{"run": {"id": 1, "source": {...}, "description": "...", "changes": 3, "counts": [...], ...},
 "entries": [{"id": 2, "action": "edit", "store": "library", "label": "Track Edit", "reversible": true,
              "command": {"name": "tracks.rate", "args": {...}},
              "values": [{"subject": "track 10001", "field": "Rating", "before": 0, "after": 4}]},
             {"id": 5, "action": "record", "store": "sidecar", "fact": {...}}]}
```

### `wreckordbox runs spills`

The group for Ledger spills: records of changes the Library accepted but the
Ledger could not take at the time, set aside on this machine to be recovered
explicitly. Reads never recover or delete them. See
`docs/development/ledger-failure-paths.md`.

### `wreckordbox runs spills list`

Reads the retained spills. `--limit`, `--offset`. Recovers and deletes
nothing.

### `wreckordbox runs spills show`

Reads one spill: its original Run and source, its files and a page of its
accepted records. Arguments: `<ID>`, `--limit`, `--offset`.

### `wreckordbox runs spills replay`

Changes the Sidecar's Ledger: replays a spill's accepted records with their
original source and Run. Arguments: `<ID>`, `--manifest JSON_FILE` (the
original metadata, only when the spill's own manifest was lost; it must repeat
what the Ledger recorded, never invented or the DJ substituted). Retrying is
safe. Run it when the DJ asks, or when `runs show` reports pending recording
and the DJ agrees; not an MCP tool.

### `wreckordbox runs spills discard`

Changes the Sidecar's Ledger: discards a spill's records, **as the DJ's
decision** (`--source dj --reason TEXT`, nothing else is accepted). The
Library's values stay; what is lost is their record. Only when the DJ asked
for that spill to be discarded. Not an MCP tool.

### `wreckordbox decisions`

The group for Decisions: a question between fixed candidates, answered by
Deciders (you, a rule, the DJ). In the Sidecar; never changes the Library.

### `wreckordbox decisions create`

Changes the Sidecar: asks a Decision. Options: `--type choice|yes-no`,
`--question`, `--candidate NAME[=DESCRIPTION]` (two or more for `choice`),
`--context JSON`, `--topic`, `--track`, `--run`, `--source` (who asks:
`agent:NAME` and so on). The asker is the source of the Run the Decision is
asked in: without `--run` or `--source`, `tool:wreckordbox-decisions`. An
agent or tool cannot ask in the DJ's Run.

```sh
wreckordbox --json decisions create --type choice --question "Genre?" --candidate House --candidate Techno --track 10001 --topic genre
```
```json
{"id": 1, "pending": true, "question": "Genre?", "question_type": "choice", "topic": "genre", "track_id": "10001",
 "candidates": [{"name": "House"}, {"name": "Techno"}], "context": {}, "answers": [], "run": null, "created_at": ...}
```

### `wreckordbox decisions pending`

Reads the Decisions nobody (or `--decider` SOURCE) has answered. `--track`,
`--topic`, `--limit`, `--offset`. Answers `{"decisions": [...], "total", "offset", "limit", "next_offset"}`.

### `wreckordbox decisions answered`

Reads the Decisions that have an answer (by `--decider`, if given). Same
options and result as `decisions pending`.

### `wreckordbox decisions list`

Reads every Decision. Same options and result as `decisions pending`.

### `wreckordbox decisions show`

Reads one Decision with every answer. Argument: `<DECISION_ID>`.

### `wreckordbox decisions answer`

Changes the Sidecar: answers as a Decider under your own name. Arguments:
`<DECISION_ID> <CHOICE>`, `--decider agent:NAME`, `--probability 0..1` or
`--probabilities JSON`, `--reason`, and `--fact KIND` (with `--fact-track`,
`--fact-value`) to also record the choice as a Fact; `--run`, `--description`.

```json
{"answer": {"id": 1, "decision_id": 1, "choice": "House", "choice_probability": 0.8, "decider": {"kind": "agent", "name": "claude"}, ...},
 "decision": {...}, "fact": null, "run": null}
```

Fails: a choice that is not a candidate, exactly as named.

### `wreckordbox decisions decide`

Changes the Sidecar: the rule-based Decider answers as `tool:rule-based`.
`--match FIELD` picks the candidate named by that context field;
`--threshold FIELD --at-least N --at-most N` answers yes/no. When the rule
cannot answer, nothing is recorded. Also `--fact`, `--fact-track`,
`--fact-value`, `--run`, `--description`.

### `wreckordbox lookup`

The group for lookups (ADR 0005, amended by ADR 0009): describing a track,
fetching candidates from named metadata sources in the CLI process, and
checking a candidate against the track. The Library service stays offline.

### `wreckordbox lookup describe`

Reads one track as a search wants it. Argument: `<TRACK_ID>`. Answers
`{"track", "artist", "artists": [names], "title", "mix_name",
"duration_seconds", "label", "release_date", "year", "album", "genre",
"search": "Artist - Title (Mix)", "file": {"path", "tags": {"title", "artist",
"album", "genre", "label", "comment", "year", "key", "duration_seconds"} | null,
"problem": text | null}}`. A missing or unreadable file is said in `problem`,
never guessed. Writes nothing, not even the Sidecar.

### `wreckordbox lookup fetch`

Reads the track via `lookup describe` and queries named outside metadata
sources from the CLI process (ADR 0009): `musicbrainz`, `discogs` and
`acoustid`. Records nothing anywhere. Argument: `<TRACK_ID>`. Options:
`--source NAME` (repeatable; left out, queries all three), `--check` (run
dry-run `lookup check` on each candidate and include the verdict and reason
beside it), `--tolerance SECONDS` (duration tolerance when `--check` is set;
default 3). Reads credentials from environment variables first, falling back to
the DJ's **Preferences › Sources** file (`sources.json`) without ever printing
secrets. A source with missing settings (or `acoustid` without `fpcalc` on
`PATH`) reports `not_configured` / `source_unavailable` in `sources` while the
other sources still answer. Each candidate carries `source`, `address` (the
page a person can open), `date` (`YYYY-MM-DD`) and `candidate` in the exact
shape `lookup check --candidate` takes.

```sh
wreckordbox --json lookup fetch 10001 --source musicbrainz --source discogs --check
```
```json
{"track": "10001", "query": {"artist": "Kessler & Vane", "title": "Night Signal", ...},
 "sources": [{"source": "musicbrainz", "status": "ok", "candidates": 1},
             {"source": "discogs", "status": "not_configured", "candidates": 0, "message": "..."}],
 "candidates": [{"source": "musicbrainz", "address": "https://musicbrainz.org/recording/...", "date": "2026-11-28",
                 "candidate": {"artist": "Kessler & Vane", "title": "Night Signal", "duration": 372, "label": "Lowfield", ...},
                 "check": {"verdict": "accepted", "dry_run": true, ...}}]}
```

Fails: `track_not_found`, `bad_request` (unknown source name or `lrclib`).

### `wreckordbox lookup check`

Changes the Sidecar (none of it with `--dry-run`): checks a candidate
against a track and records the check as a Decision, topic `lookup_match`,
answered by `tool:lookup-check`. Argument: `<TRACK_ID>`. Options:
`--candidate JSON` (`artist` and `title`, and as found `mix_name` or its
other name `version`, `duration` in seconds or `m:ss`, `label`,
`release_date`, any declared kind such as `genre`), `--address` (where it was
found), `--date YYYY-MM-DD` (when), `--tolerance SECONDS` (3), `--run`,
`--dry-run`, `--propose-held`, `--fields FIELD,...`. Different title, or no artist in common: `rejected`. Another
mix, a remaster on one side only, a duration outside the tolerance, another
release year or label: `held`. Titles are compared ignoring case,
apostrophes and punctuation; a mix or remaster after a dash counts as one in
brackets. A number a catalogue puts after an artist's name to tell two of
one name apart ("Vane (2)") is not part of the name: it is ignored in the
comparison and left out of the artist recorded. An accepted candidate's fields (not `duration`) become Facts of
the kind of the same name (`mix_name` and `version` are the kind `version`)
from `web:<address>`, in the check's Run, whose description carries the
address and the date; fields whose kind is not declared are listed in
`not_recorded`. A `mix_name` and a `version` that disagree are refused
(`invalid_candidate`); a bad address or date is `invalid_lookup`.

An accepted candidate's `label` becomes a built-in text Fact. If the
Library's Label field differs, the proposal waits in Review for the DJ.
A held label recorded with `--propose-held` waits with its source,
confidence 0.4 and the lookup's reason.

An accepted candidate's `title` and `artist` are Facts too, and Review
offers them to the DJ as a rename, also where the source only spells the
same names its own way ("A & B" for "A, B", no "(Original Mix)"). When you
are filling in what the Library lacks and not correcting names, pass
`--fields label,release_date` (MCP: `fields`), naming the fields to record:
only those become Facts, the others are neither recorded nor listed in
`not_recorded`, and every field is still compared.

A held candidate makes no Fact unless you pass `--propose-held` (MCP:
`propose_held`). Then its fields are recorded as an accepted candidate's
are, but at confidence 0.4 and with the reason "held by lookup check: ..."
that Review shows, and the answer has `"proposed_held": true`; the verdict
and the Decision stay `held`. Use it when you judge the hold is only a
missing detail (the source gives no duration) and the DJ should see the
candidate; say so to the DJ. Never use it to get round a hold for another
mix, master or release: the one exception is with `--fields`, for a field
the two share, as when the source lists only the original and the track is
the extended mix of the same release (its label, its release date). A
remix is often another label's release; do not take its label from the
original. Only the DJ's acceptance writes the Label field, at any
confidence. Try the lookup with `--dry-run` first.

```sh
wreckordbox --json lookup check 10001 --candidate '{"artist":"Kessler","title":"Day Signal"}' --address https://shop.example.test/1 --date 2026-11-10
```
```json
{"verdict": "rejected", "reason": "the title is \"Day Signal\", not \"Night Signal\"", "findings": [...],
 "decision": {"id": 4, "topic": "lookup_match", ...}, "run": {...}, "facts": [], "proposed": [], "not_recorded": [], ...}
```

### `wreckordbox mutants`

The group for Mutants: a playlist entry's own edited version of its track,
kept in the Sidecar; never written into the Library. Changing commands take
`--source`, `--run`, `--description`.

### `wreckordbox mutants edit`

Changes the Sidecar: sets edits on a Mutant. Arguments: `[ID]` or
`--entry ENTRY_ID`, `--edits JSON` (`key_shift`, `tempo`, `stems`
(vocals, melody, bass, drums), `cues` with `kind` and `position_ms`).

```sh
wreckordbox --json mutants edit 1 --edits '{"tempo":1.04}' --source agent:claude
```
```json
{"changed": true, "created_run": true, "mutant": {"id": 1, "edits": {"tempo": 1.04},
  "derived": {"bpm": 133.12, "description": "tempo +4.00%", ...}, ...}, "run": {...}}
```

### `wreckordbox mutants clear`

Changes the Sidecar: clears one edit (`stems`, `key_shift`, `tempo`, `cues`),
inheriting it from the track again. Arguments: `[ID]` or `--entry`, `<EDIT>`.

### `wreckordbox mutants create`

Changes the Sidecar: makes a Mutant of one playlist entry. Arguments:
`[ENTRY_ID]` or `--playlist ID|NAME --position N`. Nothing audible changes until it
is edited. Answers `{"created_run", "mutant": {...}, "run"}`.

### `wreckordbox mutants show`

Reads one Mutant, its edits and history. Arguments: `[MUTANT_ID]` or
`--entry`, `--check-audio`.

### `wreckordbox mutants list`

Reads the Mutants, of a `--playlist` or a `--track` if given. `--check-audio`.

```json
{"mutants": [], "total": 0}
```

### `wreckordbox mutants remove`

Changes the Sidecar: removes a Mutant; the entry is the track again.
Arguments: `[MUTANT_ID]` or `--entry`.

### `wreckordbox intake`

The group for Intake (tracks with no Prep colour) and Problems (tracks whose
Prep colour is the chosen Problem label). Takes the Run options.

### `wreckordbox intake list`

Reads the Intake queue, each track with what it still needs. `--limit` (50),
`--offset` (0).

```json
{"total": 40, "offset": 0, "limit": 1, "next_offset": 1, "prep_colour": null,
 "tracks": [{"id": "10000", "title": "...", "needs": ["energy", "tags", "hot_cues", "grid"],
             "empty_dimensions": [{"id": "700001", "kind": "mytag_category", "name": "Situation"}],
             "grid": "not_confirmed", "suggestions": [], ... }]}
```

### `wreckordbox intake problems`

Reads the Problems queue. `--limit`, `--offset`, `--label NAME` (the label
that means Problem, overriding the saved choice for this query). Fails with
`problem_colour_not_found` when no Problem colour is chosen and none is named Problem.

### `wreckordbox intake count`

Reads how many tracks wait in each queue. `--label NAME`.

```json
{"intake": 40, "problems": null, "problem_colour": null,
 "problems_unavailable": {"code": "problem_colour_not_found", "message": "..."}}
```

`set_aside` (left out when 0) is how many more tracks have no Prep colour but
were there when wreckordbox first copied the Library, so are not in `intake`.
`brought_in` (left out when 0) is how many of `intake` are such tracks, after
`intake configure --include-existing true`.

### `wreckordbox intake colours`

Reads the eight colour labels with the DJ's names, and which mean done (`clean`
in JSON, retained for compatibility) and Problem.

```json
{"colours": [{"id": 1, "colour": "Pink", "label": "Pink"}, ...], "clean": null, "problem": null, "problem_unavailable": {...}}
```

### `wreckordbox intake configure`

**Changes the intent file beside the Sidecar**, not the Library:
`--done N --problem N` selects existing colour IDs (1–8). Both are required
and must be different; 0 restores discovery by the labels named Clean and
Problem. Use `intake colours` to read IDs before choosing. For example:

```sh
wreckordbox intake configure --done 4 --problem 8
```

Stored atomically in `intake.toml` beside `tag-schema.toml`, shared by the
window, CLI and MCP (`change_intake_colours`). No label is renamed. The file
is plain text (`done = 4`, `problem = 8`); each request reads it again.
Intake and Preferences → Advanced → Browse offer the same choice. A service
change announces `sidecar_changed` with kind `intake_settings`; it does not
change the Library generation. Library Protection does not prevent this
setting; a Library hosted on a Stick refuses it. A change is recorded in the
Ledger: one entry of kind `intake_settings`, not reversible, with the colours
`before` and `after`, in a Run under `--source` (or the Run given with
`--run`); the answer carries `run`. To put it back, set the colours again.
Choosing what is already chosen records nothing.

`--include-existing true` has the tracks the Library already held when
wreckordbox first copied it wait in Intake; `false` sets them aside again. Left
out, it stays as it is. `--done` and `--problem` are still required: pass the
IDs `intake colours` reads, or 0. Which tracks those are is written once, by
the copy, to `intake-existing.txt` beside `intake.toml`.

Without a file, unique labels named Clean and Problem are used automatically.
The saved Problem choice takes precedence over the legacy service environment
variable `WRECKORDBOX_PROBLEM_LABEL`; an explicit query `--label` overrides it.
Any Prep colour removes a track from Intake; the chosen Problem colour puts
it into Problems. Setting the done colour removes it from either queue.

### `wreckordbox intake colour`

**Changes the Library**: a track's Prep colour (colour label). Arguments:
`<TRACK_ID> [PREP_COLOUR]` (the DJ's name for a label, the colour, or `none`),
or `--colour-id N` (0 to 8).

```sh
wreckordbox --json intake colour 10002 Green --run 1
```
```json
{"id": "10002", "title": "Fixture Track 2", "changed": true, "previous": null,
 "prep_colour": {"id": 5, "colour": "Green", "label": "Green"}, "generation": 5, "run": {...}}
```

### `wreckordbox intake tags`

Reads a track's tags as Intake's tag panel shows them. Argument: `<TRACK_ID>`.

```json
{"source": "my_tags", "dimensions": [{"id": "700001", "label": "Situation", "deck": true, "edit": "my_tag", "single": false,
   "tags": [{"id": "700002", "name": "Peak", "my_tag": "700002", "parent": null, "depth": 0}, ...]}],
 "track": {"id": "10001", "set": {"700001": []}, "unmapped": {}, "versions": {...}}, "schema_problem": null}
```

### `wreckordbox intake tag`

**Changes the Library** for a deck-facing dimension (as MyTags) or the
Sidecar for any other (as a Fact): sets one dimension of a track to exactly
the tags given; none clears it. Arguments: `<TRACK_ID> <DIMENSION> [TAG]...`,
`--drop-unmapped VALUE`, `--comments`.

```sh
wreckordbox --json intake tag 10003 700001 700002 --run 1
```
```json
{"changed": true, "facts_not_recorded": [], "panel": { /* as intake tags */ }, "run": {...}}
```

MyTags save without a Tag schema. If their separate Fact cannot be recorded,
`facts_not_recorded` explains why while the returned panel reflects the saved
Library tags. The window reports that partial outcome once in its status line;
`intake list` computes missing tag dimensions from the Library, not Facts.

### `wreckordbox names`

The group for the [Name style](#name-style). One command.

### `wreckordbox names check`

`wreckordbox names check [TRACK_ID...] [--limit N] [--offset N]` reads every
track's title, artist, label and album and answers each departure from the
Name style. It writes nothing, to the Library or the Sidecar, and works with
Library Protection on. With identifiers it answers only what those tracks
depart in, still checked against the whole Library (a track that already
writes a name the proposed way is not told of the tracks that do not).

```json
{"scope": "tracks", "library_tracks": 331, "total": 2,
 "counts": {"stray_spaces": 1, "mix_name_case": 0, "two_spellings": 1, "joiner": 0,
            "country_suffix": 0, "same_artists_other_order": 0, "maybe_same_label": 0},
 "findings": [
   {"code": "stray_spaces", "field": "title", "tracks": ["10007"], "tracks_total": 1,
    "value": "Quiet  Room ", "proposed": "Quiet Room", "why": "stray spaces: at the end, doubled"},
   {"code": "two_spellings", "field": "artist", "tracks": ["10007"], "tracks_total": 1,
    "written": [{"value": "ARIA VEX", "count": 5, "tracks": ["10001", "10002", "..."]},
                {"value": "Aria Vex", "count": 1, "tracks": ["10007"]}],
    "proposed": "ARIA VEX", "why": "one name, written ARIA VEX on 5 tracks, Aria Vex on 1 track"}],
 "offset": 0, "limit": 100,
 "proposals": [
   {"track": "10007", "field": "title", "value": "Quiet  Room ", "proposed": "Quiet Room",
    "codes": ["stray_spaces"], "why": "stray spaces: at the end, doubled", "confidence": 1.0},
   {"track": "10007", "field": "artist", "value": "Aria Vex", "proposed": "ARIA VEX",
    "codes": ["two_spellings"], "why": "written ARIA VEX on 5 other tracks, Aria Vex here", "confidence": 0.8}],
 "proposals_total": 2, "label_kind": true}
```

A finding is about one track's field (`value` is the field as the Library
holds it, `proposed` its new text) or about a name (`written` is each way it
is written with its count and tracks, `proposed` the one spelling, `tracks`
the tracks that depart). `proposed` is left out when the finding is reported
only. `tracks` (and a spelling's `tracks`) names at most 25; `tracks_total`
and `count` say how many there are. Findings come most certain first, those
with a fix before those without; `total` and `counts` cover all of them
whatever `--limit` (100, at most 500) is, and `next_offset` is given while
there are more.

| Code | What it finds | Proposed |
|---|---|---|
| `stray_spaces` | Spaces at either end, doubled, or non-breaking, in title, artist, label or album | The text tidied |
| `mix_name_case` | A bracketed mix name whose generic words (mix, remix, edit, extended, original, radio, club, dub, version, instrumental, VIP) are not capitalised | Those words capitalised, the others untouched |
| `two_spellings` | An artist's name (each name of a credit) or a label written more than one way | The spelling on the most tracks; none on a tie, and `why` says so |
| `joiner` | An artist field joined by `&`, `x`, `feat.`, `ft.`, `featuring`, `vs`, `+`, or a comma without its space, whose parts are each credited by themselves on another track | The parts joined by `, `, in the order written |
| `country_suffix` | An artist's name or a label ending in a bracketed two- or three-letter code in capitals, as ` (UK)` | The bare name, only when it is also written without the suffix |
| `same_artists_other_order` | The same artists credited in different orders on different tracks | Never: the order of a credit is the release's |
| `maybe_same_label` | Labels that differ only by a trailing `Records`, `Recordings` or `Music` | Never: they may be two labels |

`proposals` is what `--propose` would record: one value for each track's
field with every certain fix to it made together (a stray space, a joiner
and a spelling in one artist field are one proposal, since two proposals for
one field could not both be accepted). At most 200 are listed;
`proposals_total` counts all.

A label is the Library's Label field. `label` is a built-in text kind
(`facts kinds`; `label_kind` says whether it can be used here), so a track
whose Label field is empty is given its standing `label` Fact instead.

**`--propose`** (`[--dry-run] [--run N] [--source ...] [--description ...]`)
records each proposal as a Fact of the kind `title`, `artist` or `label`, with the
rule and the evidence as its reason (`Name style: written ARIA VEX on 5 other
tracks, Aria Vex here`) and a confidence of 1 for spaces, 0.95 for a mix
name and 0.8 for the rest (the least sure of a proposal's fixes). The Facts
wait in Review ([`review waiting`](#wreckordbox-review-waiting)); nothing is
written to the Library, so Library Protection and "Assistants may only
propose" do not refuse it. Without `--run` it is one Run of its own, by
`tool:names` unless `--source` names you.

```json
{"run": {"id": 4, "source": {"kind": "tool", "name": "names"}, "description": "Name style: propose 2 fixes", "...": "..."},
 "created_run": true, "dry_run": false,
 "proposed": [{"track": "10007", "field": "title", "value": "Quiet  Room ", "proposed": "Quiet Room",
               "codes": ["stray_spaces"], "confidence": 1.0,
               "reason": "Name style: stray spaces: at the end, doubled", "fact": 31}],
 "skipped": [{"track": "10003", "field": "label", "proposed": "Tin Owl", "because": "already_proposed"}],
 "remaining": 0, "label_kind": true}
```

`skipped` names each proposal not recorded and why: `already_proposed` (the
same value already waits for that track, from any source), `rejected` (the
DJ rejected that value for that track, from any source: it is never proposed
again, though `names check` still reports the finding), `no_kind` (an album
fix always; a label fix where `label_kind` is false: reported only). So proposing twice proposes nothing new, and with nothing new to
record no Run is made (`run` is null). At most 500 Facts are recorded a
call; `remaining` counts what the next call will propose. An unknown track
is refused (`track_not_found`), and so is a Library hosted on a Stick
(`sidecar_on_stick`), with nothing recorded.

### `wreckordbox grid`

The group for beat-grid inspection commands.

### `wreckordbox grid first-beat`

Read-only. Measures a track's entry point — the first beat of the first bar of
the first full phrase — by computing **both** candidates and comparing them:

1. **First full-level kick**: the earliest grid beat with a full-level
   low-frequency onset.
2. **Phrase-anchored**: locates strong structural landmarks later in the track
   (drops, breakdowns, builds, corroborated by `PSSI` phrases when audio
   confirms them) and steps back in whole phrases (32 beats / 8 bars by
   default, or 16 beats / 4 bars when 16-beat phrasing explains strictly more
   landmarks and strength) to the earliest phrase start at or after the first
   sound of the track.

Arguments: `<TRACK_ID>...` (with `--json` for machine-readable output). Uses
the offline copy when one exists, otherwise probes the original audio file
without writing to the Library or Sidecar. Text output prints both candidates,
their agreement (`agree`, `disagree`, `no phrase evidence`), and which one it
would propose and why.

When both candidates agree, confidence is high. When they disagree (for example
a one-bar count-in, pickup, or non-phrase-length intro), the phrase-anchored
entry point is preferred only when several agreeing landmarks (at least 2 and a
strict majority) support it, with the advisory flag
`phrase_overrides_first_kick`; otherwise `weak_phrase_evidence` holds the track
back for the DJ.

Per track, `status` is one of:

- `propose`: something confident to accept, with no blocking uncertainty
  flags: either a bar-line fix (`shift_beats` 1..=3), or a **cue-only**
  proposal (`shift_beats: 0`) when the grid is already right but no memory cue
  sits on the entry point. Record it the same way in both cases;
  `proposal` holds `{time_ms, shift_beats, grid_bar, grid_beat, flags, grid_hash, candidate, agreement, agreeing_landmarks?, phrase_beats?, slide_ms?}`
  ready for `facts record <ID> first_beat '<json>'`. Accepting in Review sets
  bar 1 there and makes that beat the first memory cue (on Pioneer/AlphaTheta
  players, setting Auto Cue to **Memory** is what makes the first memory cue
  the track's load point).
- `aligned`: the entry point already sits on beat 1, a memory cue is already
  on it and none sits before it. Nothing to propose.
- `uncertain`: a blocking flag was raised (`grid_off_beats`, `no_clear_kick`,
  `half_or_double_tempo`, `possible_count_in`, `tempo_drift`,
  `weak_phrase_evidence`); hold the track back for the DJ instead of guessing.
- `error`: missing beat grid or unreadable audio (`error` says why).

`entry_cue` reports the track's memory cues against the entry point:
`{present, earlier_memory_cue_ms?}`. `earlier_memory_cue_ms` means an earlier
memory cue is the player's load point today. Accepting a `first_beat`
proposal removes every memory cue before the entry point (hot cues are never
touched), in the same Undo step, so the entry point becomes the first memory
cue; a track whose only fault is an earlier memory cue is `propose` too. Tell
the DJ which cues would go: the Review row lists them in
`after.removes_memory_cues_ms`.

**A beat the grid has no line for.** When a track starts right on a kick,
the grid's beat for it can fall a few milliseconds before the start of the
audio, so the stored grid begins one beat late and the first kick has no grid
line. `grid first-beat` looks for this: the text output adds a `head beat:`
line, the entry point is `0:00.00`, and `proposal` carries `slide_ms` (how far
later the grid must sit). Accepting slides the whole grid so a beat lands on
`time_ms`, makes it bar 1, beat 1, and puts the memory cue there.

**Aligning the grid to a time the DJ names.** `time_ms` in a `first_beat`
proposal does not have to be one of the grid's beats. Accepting moves the whole
grid, without changing its tempo, so that its nearest beat sits exactly on
`time_ms`, and makes that beat bar 1, beat 1 with the memory cue on it. So when
the DJ says where the first beat is ("it starts at 0.0 s", "the kick at
0:14.33"), record a proposal for that time, with the `grid_hash` that
`grid first-beat` reports for the track:

```sh
wreckordbox --json facts record 10001 first_beat \
  '{"time_ms":0,"shift_beats":0,"flags":[],"grid_hash":"bg1:..."}' \
  --source agent:claude --confidence 0.8 --run 12 \
  --reason "DJ hears the first beat at 0.0 s"
```

The Review row then shows `after.slide_ms`, the distance the grid would move
(less whole beats; positive is later), and **Show proposed** draws the moved
grid on the Wave before the DJ decides. This is a slide only: it cannot change
the tempo, so a grid that drifts off the kicks later in the track
(`grid_off_beats`, `tempo_drift`) still needs the DJ's hand in the Wave editor.

A `first_beat` proposal is tied to the grid it was measured on (`grid_hash`).
If the grid changes afterwards the proposal can no longer be accepted: measure
again and record a fresh one.

### `wreckordbox intensity`

The group for Intensity: a Measurement from the audio, in the Sidecar.

**How it is measured (method version 3).** Intensity says how hard a track
hits, from 0 to 1, on one fixed scale (nothing is fitted to the Library). Five
things count, in this proportion:

| What | Counts | In plain words |
|---|---|---|
| Loudness | 30% | how loud the master is, as a listener hears it (K-weighted, over three seconds). A decibel of master level moves a mid-scale value about 0.04 |
| Attack | 30% | how sharply things strike between 150 and 2500 Hz: drums, stabs, voices |
| Kick | 15% | the same from 20 to 150 Hz |
| Bright | 15% | the same from 2500 to 11000 Hz: hats, cymbals |
| Tempo | 10% | the beat grid's BPM against 128 (a grid under 90 counts double; no grid counts nothing) |

The three "strike" terms are taken with the master's level removed, so level
counts once, through loudness. The value has a curve (a point a second, each
hearing the three seconds around it; and a point a bar for a track with a beat
grid) and a summary:

- `summary.intensity` is **the track at its hardest**: the curve's 90th
  percentile. A long intro or breakdown does not lower it. This is the number
  `intensity list`, `intensity calibration`, a Recipe and a Set plan use.
- `summary.mean` is the curve's mean; `summary.low` its 10th percentile (the
  track at its calmest). A track with `intensity` 0.8 and `mean` 0.5 spends
  much of its length well below its hardest.
- `summary.tempo_bpm` is the grid's tempo (`null` with no grid);
  `summary.features` and `curve.features` hold each term in its own unit.

A house and techno Library spreads from about 0.25 to 0.85 (5th to 95th
percentile; half of it between 0.46 and 0.73). Method version 2 packed the same
Library between 0.63 and 0.87 and summarised by the mean: **a version 2 number
and a version 3 number are never comparable**. Every answer says which version
a value is of (`method.version`, `method_version`), and nothing reads the two
as one scale: a Set plan leaves out a track whose value is of an older version,
and `intensity calibration` counts it apart.

### `wreckordbox intensity measure`

Changes the Sidecar: measures tracks (`[TRACK_ID]...`, or `--playlist`,
`--search`, `--genre`, `--location`, `--energy`, `--all`), skipping current
Measurements unless `--force`. One Run. Reads audio: about half a second a
track, a few tracks at once. `--source agent:NAME` says who asked: it is the
source of that Run (left out, the Run is the measuring tool's own); the
Measurements are the tool's either way.

MCP: `change_intensity_measure` measures a bounded batch and answers its
progress. Arguments: `ids` or `playlist` (identifier or exact name), `max`
(tracks to measure in this call: 20, at most 50), `skip`, `force`. It answers
`total`, `already_measured`, `measured`, `reused`, `failed`, `remaining`,
`done`, a row per track measured (`id`, `title`, `status`, `intensity`,
`error`) and, while `done` is false, `next` with the `skip` for the next call:
call again with it until `done`. Tracks that failed are passed over by that
`skip`, not tried again.

A track whose stored Measurement is of an older method version is **waiting to
be measured again**, and this command measures it again (no `--force` needed).
The answer counts them (`remeasured`) and marks each (`replaced_version`, the
version replaced); the older Measurement is kept, replaced, as any earlier one
is. After an upgrade of the method, run it once over the Library
(`intensity measure --all`) or over the playlist a Set plan is to be built
from.

```json
{"run": 7, "total": 3, "measured": 2, "reused": 1, "failed": 0, "remeasured": 2, "method_version": 3,
 "cancelled": false, "decoded": 2,
 "tracks": [{"track": {"id": "10001", "title": "..."}, "status": "measured", "replaced_version": 2,
   "summary": {"intensity": 0.74, "mean": 0.52, "low": 0.11, "loudness_integrated_lufs": -8.4,
               "loudness_short_term_max_lufs": -6.9, "tempo_bpm": 128.0,
               "features": {"loudness": -8.6, "kick": 19.8, "attack": 22.1, "bright": 18.7}}, "...": "..."}]}
```

### `wreckordbox intensity show`

Reads a track's Intensity. Argument: `<TRACK_ID>`. Option: `--wait-ms N`.

MCP `read_intensity` answers the short form by default: `intensity` (the
track at its hardest), `mean`, `low`, `version`, `needs_remeasure`, `audio`,
tempo and loudness, and how many `points` the curve has. Pass `curve: true`
for the whole Measurement with its curve, as the CLI prints it.

```json
{"track": {"id": "10001", "title": "..."}, "intensity": null, "previous": [], "audio": "checked",
 "method_version": 3, "needs_remeasure": false}
```

`method_version` is the version this build measures with. `needs_remeasure` is
true when `intensity` was made by an older version: its numbers are on that
version's scale (its own `value.method.version` says which), and
`intensity measure <TRACK_ID>` measures it again.

Does not read the audio file when it has the size and modification time it
had when the service last fingerprinted it (`intensity measure` leaves that
evidence). Otherwise the file is read in the background, one file at a time,
and this command waits for it up to `--wait-ms` (default 30000). `audio` says
how the answer stands to the file:

- `checked`: compared with the audio the file holds now; a stale Measurement
  is in `previous`.
- `unchecked`: not compared yet (the read is still going, or the disk is not
  answering; `audio_note` says which). `intensity` is then the Measurement as
  last recorded: not confirmed and not stale. Ask again later; the service
  sends an `audio_checked` event when a background read is done.
- `missing`: there is no audio file; `intensity` is `null`.

On a slow network mount, pass a small `--wait-ms` to get what is known at
once instead of waiting for a read.

For a Library hosted on a Stick nothing is read in the background and no
evidence is kept on this computer: the file is read within the command, for
as long as `--wait-ms` allows (to the end when it is not given).

### `wreckordbox intensity list`

Reads stored Intensity summary values across tracks in one call, without
reading any audio file or creating a Sidecar. Options: `--rated` (only tracks
with Energy 1–5), `--track ID...` (only those tracks, returning `intensity: null`
for unmeasured ones), `--limit N` (cap returned rows; `total` reports the full
match count). Without `--track`, returns only tracks that have a stored
Intensity and reports how many matching tracks were `unmeasured`.

```sh
wreckordbox --json intensity list --rated --limit 50
```
```json
{"total": 42, "unmeasured": 3, "method_version": 3, "waiting_remeasure": 1,
 "tracks": [{"id": "10001", "title": "...", "artist": "...", "energy": 4, "intensity": 0.72, "method_version": 3},
            {"id": "10002", "title": "...", "artist": "...", "energy": 3, "intensity": 0.79, "method_version": 2}]}
```

Each row's `intensity` is on the scale of the `method_version` beside it;
never compare rows of different versions. `waiting_remeasure` is how many
matching tracks hold a value of another version than this build's
(`method_version` at the top): they are waiting to be measured again
(`intensity measure`).

Fails: `track_not_found` for an unknown `--track` ID.

### `wreckordbox intensity calibration`

Reads per-Energy summary statistics (`count`, `q1`, `median`, `q3`) of stored
Intensity across the DJ's rated tracks (levels 1 to 5), without reading any
audio. Uses a single method version only (defaulting to the current build's
version; pass `--method-version N` for another) so values from different
versions (such as v2 and v3) are never mixed; any rated tracks stored under
other versions are counted in `skipped_other_versions` and listed in
`other_versions`.

```sh
wreckordbox --json intensity calibration
```
```json
{"method_version": 3, "total": 42, "skipped_other_versions": 0,
 "levels": [{"energy": 1, "count": 0, "q1": null, "median": null, "q3": null},
            {"energy": 2, "count": 5, "q1": 0.31, "median": 0.38, "q3": 0.44}]}
```

### `wreckordbox intensity cancel`

Stops the measuring in progress; finished tracks are kept.

```json
{"cancelled": false}
```

### `wreckordbox sound`

The group for the Sound profile: a Measurement of how a track sounds, kept in
the Sidecar, and the similarity read from it.

**What it is (method version 1).** The track's audio is cut into windows of
ten seconds, one after another (a last window is kept when it is at least five
seconds; a track shorter than that is one window). An audio model, the audio
encoder of LAION-CLAP's music-and-speech checkpoint
(`laion/larger_clap_music_and_speech`), turns each window into a vector of 512
numbers. The profile holds every window's vector with the time it starts at,
and their mean, scaled to length 1: the track as a whole. Two tracks are
compared by the cosine between their means (`similarity`: 1 is the same
sound); `--window` compares one window instead.

A profile is tied to the audio it was made from (stale once the file's audio
changes), to the model and to the method version. Only profiles of the same
model and method version are compared; others are counted apart
(`not_comparable`) and `sound measure` measures them again.

**The model is not part of wreckordbox.** Its file is about 280 MB. The
Library service never loads or fetches it (ADR 0010): `sound measure` (and the
MCP server's `change_sound_measure`) runs it in its own process, and the first
time fetches it into `models/` of wreckordbox's data folder, checks its
SHA-256 and says on standard error what it fetches, how big it is and where
from. Where from is the DJ's decision, and there is no default address:

| What | Environment | `sound-model.json` in wreckordbox's configuration folder |
|---|---|---|
| A model file to use as it is; nothing is fetched | `WRECKORDBOX_SOUND_MODEL` | `"path"` |
| Where to fetch it from: an `https://` address, or a file on this machine | `WRECKORDBOX_SOUND_MODEL_URL` | `"url"` |
| The SHA-256 the fetched file must have (left out: that of the export this build was tested with) | `WRECKORDBOX_SOUND_MODEL_SHA256` | `"sha256"` |

With none of them set and no model in the data folder, measuring fails with
`sound_model_unavailable`: that is for the DJ to settle, not for an agent to
work round. `scripts/sound/export_clap_onnx.py` in the repository makes the
file. `WRECKORDBOX_SOUND_THREADS` bounds the CPU threads the model uses.
Reading (`sound show`, `sound list`, `sound similar`) needs no model.

### `wreckordbox sound measure`

Changes the Sidecar: measures the Sound profile of tracks (`[TRACK_ID]...`;
with none, every track of the Library that has no current one) and keeps each
as a Measurement. The Library is not changed. Options: `--force` (measure
again even where a current profile exists), `--source agent:NAME` (who asked:
the source of the Run; left out, the Run is the measuring tool's own; the
Measurements are the tool's either way).

Reads audio and runs the model: about a second a track on a fast desktop, a
few on a laptop. A track measured from the audio it has now, by this model and
method version, is not measured again (`current`); one whose audio file has
changed has its old Measurement marked stale and is measured afresh. One Run
for everything one command measures, started when the first track is recorded.
Each track is recorded as soon as it is done: interrupting keeps the tracks
finished, and running the command again carries on with the rest. Progress
goes to standard error, a line a track.

```json
{"run": 7, "model": "laion/larger_clap_music_and_speech", "method_version": 1,
 "total": 3, "measured": 2, "current": 1, "failed": 0,
 "tracks": [{"track": {"id": "10001", "title": "..."}, "status": "measured", "fact_id": 41,
             "why": "unmeasured", "windows": 28, "seconds": 276.4, "replaced_version": null,
             "marked_stale": [], "error": null}]}
```

`status` is `measured`, `current` or `failed` (with `error`); `why` is
`unmeasured`, `audio_changed`, `method_version`, `model` or `forced`.

MCP: `change_sound_measure` measures a bounded batch and answers its progress.
Arguments: `ids`, `playlist` (identifier or exact name) or `all: true`; `max`
(tracks to measure in this call: 20, at most 50), `skip`, `force`. It answers
`total`, `already_measured`, `measured`, `failed`, `remaining`, `done`, a row
per track tried (`id`, `title`, `status`, `windows`, `error`), `notes` when
the model was fetched, and, while `done` is false, `next` with the `skip` for
the next call: call again with it until `done`. It decides what needs
measuring from what is stored, without reading audio, so a track whose file
changed since it was measured is measured again only with `force` (the CLI's
`sound measure` with no track named does notice).

Fails: `sound_model_unavailable` (no model and nowhere to fetch one from, a
failed fetch, or a fetched file with the wrong SHA-256; nothing is kept),
`track_not_found`. A track with no audio file, or audio that cannot be
decoded, is `failed` in the answer and the rest carry on.

### `wreckordbox sound show`

Reads a track's Sound profile. Argument: `<TRACK_ID>`. Options: `--vectors`
(with `--json`: the profile as stored, under `sound_profile.profile`),
`--wait-ms N` (as `intensity show`).

```json
{"track": {"id": "10001", "title": "..."},
 "sound_profile": {"fact_id": 41, "track_id": "10001", "fingerprint": "a2:...",
   "model": "laion/larger_clap_music_and_speech", "method_version": 1, "window_seconds": 10.0,
   "seconds": 276.4, "windows": 28, "dimensions": 512,
   "source": {"kind": "tool", "name": "wreckordbox-sound"}, "run": 7, "recorded_at": 1796342400,
   "stale": false, "superseded": false, "profile": null},
 "previous": [], "audio": "checked", "audio_note": null, "method_version": 1, "needs_remeasure": false}
```

`sound_profile` is `null` for a track with none. `audio` is `checked`,
`unchecked` or `missing`, as for `intensity show`. `needs_remeasure` is true
when the profile is of another method version than this build's.

With `--vectors`, `profile` is the stored value: `mean` and
`windows.vectors` are 32-bit little-endian floats in base64 (`encoding:
"f32le-base64"`), `dimensions` numbers a vector, the windows' vectors one
after another, and `windows.start_seconds` the time each starts at. About
80 KB for a track of four and a half minutes: ask for it only to compute with
it. MCP: `read_sound`, with `vectors: true` for the same.

### `wreckordbox sound list`

Reads which tracks have a Sound profile, without reading any audio file.
Options: `--track ID...` (only those tracks), `--missing` (only tracks that
are not measured).

```json
{"tracks": [{"id": "10001", "title": "...", "artist": "...", "state": "measured",
             "model": "laion/larger_clap_music_and_speech", "method_version": 1, "windows": 28}],
 "total": 330, "measured": 327, "waiting": 0, "stale": 1, "unmeasured": 2, "method_version": 1}
```

`state` is `measured`; `waiting` (a profile of another method version, to be
measured again); `stale` (its audio has changed since); or `unmeasured`. The
counts are of the whole selection, whatever `--missing` leaves out of
`tracks`. A file that changed is known to be stale only once something has
read it: `sound measure` with no track named looks at every file.

Fails: `track_not_found` for an unknown `--track` ID.

### `wreckordbox sound similar`

Reads the tracks that sound most like one track, most alike first, from the
stored profiles; no audio is read and no model is needed. Argument:
`<TRACK_ID>`, or `--window TRACK_ID@M:SS` to compare the ten seconds of the
track that hold that time instead of the whole of it (every other track is
then ranked by its own window most like it, and `window_start_seconds` says
where that is). Options: `--limit N` (default 10), `--bpm-within PERCENT`,
`--key-compatible`, `--exclude-artist`.

**By default it ranks and does not filter.** Every other measured track is
compared, and each result carries what a DJ would judge it by: `similarity`,
BPM and `bpm_difference_percent` (signed, from the track's BPM), key and
`key_compatible` (the same place on the Camelot wheel, one step either way, or
the relative major or minor; `null` when either key is not known), Energy and
Intensity. The three filters leave tracks out, and `filtered_out` counts them.

```json
{"track": {"id": "10001", "title": "...", "artist": "...", "bpm": 124.0, "key": "8A", "energy": 4, "intensity": 0.71},
 "window_start_seconds": null, "model": "laion/larger_clap_music_and_speech", "method_version": 1,
 "results": [{"track": {"id": "10044", "title": "...", "artist": "...", "bpm": 126.0, "key": "9A",
                        "energy": 4, "intensity": 0.69},
              "similarity": 0.9312, "bpm_difference_percent": 1.6, "key_compatible": true,
              "window_start_seconds": null}],
 "compared": 326, "filtered_out": 0, "not_comparable": 0, "unmeasured": 3}
```

`compared` is how many tracks had a profile to compare; `not_comparable` how
many have one by another model or method version; `unmeasured` how many have
none that stands. A low `compared` means the answer is of a small part of the
Library: measure first. MCP: `read_sound_similar` (`window_seconds` for the
window).

Fails: `sound_not_measured` when the track has no current Sound profile
(`sound measure <TRACK_ID>` first), `track_not_found`, `bad_request` for a
window past the track's end.

### `wreckordbox set-plan`

The group for Recipes and Set plans. A Recipe is a TOML file of the DJ's
criteria for a journey; a Set plan is the ordered result, kept in the
Sidecar. Saving a draft as a playlist edits the Library. Read `set-plan guide` before writing a
Recipe.

### `wreckordbox set-plan guide`

Prints the set planning guide (`docs/agents/set-planning.md`): harmonic
mixing and the Camelot wheel, tempo and pitch, Energy and Intensity, what
each Recipe field and score does, and four example Recipes. `--json` gives
`{title, source, markdown, introduction, sections: [{id, heading, markdown}]}`.
Needs no service and no Library; writes nothing.

### `wreckordbox set-plan check`

Reads a Recipe file (`<RECIPE>`) and names each mistake and its line. Exits 1
when the Recipe cannot be used. Writes nothing.

### `wreckordbox set-plan build`

Changes the Sidecar: builds a Set plan from `<RECIPE>` and a pool
(`[TRACK_ID]...`, or `--playlist`, `--search`, `--genre`, `--energy`,
`--all`) and keeps it, in one Run (`--source`, default `tool:wreckordbox`; pass
`--source agent:NAME`). The same Recipe, pool and Facts give the same plan.
When no plan keeps the Recipe's limits it names the criterion in the way,
keeps nothing and exits 1.

### `wreckordbox set-plan show`

Problems include the largest Intensity miss at a track start or shape point on the Running time clock. The tolerance is `intensity.max_step`, or 0.10 when omitted. A build counts usable pool tracks within tolerance. A distinct interior peak more than 10% of the requested length (otherwise Running time) from the nearest peak track also counts.

Reads a kept Set plan (`<SET_PLAN_ID>`): the tracks in order and each
transition's score and reasons; `--json` in full.

Every changing Set plan command accepts `--description`. Without an explicit source, the CLI records the change as `tool:wreckordbox`. MCP uses the client’s agent name. Build with MCP `dry_run: true` returns the proposed Set plan without creating a Run or a draft.

`score` sums the opening and all transitions. Compare `mean_transition_score` across different track counts. It averages only the transitions and is null for fewer than two tracks.

Build, edit and show print one row per track and the Running time. Use `--full` for every transition reason. CLI `--json` keeps the complete machine-readable plan. The MCP tools (`change_set_plan_build`, `change_set_plan_edit`, `change_set_plan_from_playlist`, `read_set_plan`, `read_playlist_set_view`) return a compact `summary` with `problems` and `pins` beside it unless passed `full: true`.

Every plan, built, edited or read (`setplans.show`, `setplans.playlist`), carries two things to read before anything else:

- `plan.problems`: `{"count": N, "sentences": [...]}`. Everything the DJ should look at, in plain sentences: each transition that breaks a hard limit (`4 → 5, "A" into "B": breaks the key limit (key.max_moves 2): 8A to 2A, tritone.`), a length the Recipe asked for and the set misses, a track outside its section's selection, a track that lacks what the Recipe needs, and each pin off its place. The window's header shows `count`; the text answer lists `sentences`; they are the same list. `plan.violations` is the same findings in the terse form older clients read.
- `plan.pins`: one entry per `[[pin]]` of the Recipe with where it was asked and where it landed: `{"track", "title", "asked": "8:45 pm", "position": 21, "starts": "8:42 pm", "off_seconds": -178.0, "off": true, "sentence": "Pin \"Title\": asked 8:45 pm, starts 8:42 pm (3 min early)"}`. `off` is true, and the sentence is among the problems, when a clock pin starts more than 30 seconds from its time, a position pin is not at its position, or the track is not in the plan. A build first tries the choices of other tracks that bring a clock pin within 30 seconds; when the pool has none, it says so here instead of failing.

The words a transition's `criteria[].reason` and `rough` use are defined in the set planning guide's [Words in answers](set-planning.md) (`wreckordbox guide --set-planning words`).

### `wreckordbox set-plan edit`

Changes the Sidecar, never the Library: edits a draft by position (first is 1), in one Run. Combine and repeat operations in the order they should happen; each position refers to the result of the preceding operation.

```sh
wreckordbox set-plan edit 2 --move 4 1 --swap 2 3 --remove 4 --insert 109 4 --replace 2 117 --reverse 2..4 --source agent:NAME
wreckordbox set-plan edit 2 --resequence 22..27 --dry-run      # a better order of the same tracks
wreckordbox set-plan edit 2 --refill 9:00pm..end --dry-run      # other tracks for the last half hour
wreckordbox set-plan edit 2 --swap 5 6 --hold-pins              # and put pinned tracks back
wreckordbox set-plan edit 2 --undo                              # take back the latest edit
wreckordbox set-plan edit 2 --restore 31                        # go back to any revision
```

- `--resequence FROM..TO` chooses a new order of the tracks inside the span, holding both end tracks. It cannot bring in other tracks. When nothing is better it says so in one line (`Resequence 22..27 changed nothing: this is already the best order of these tracks under the Recipe.`) and keeps the order.
- `--refill FROM..TO` fills every position of the span afresh from the draft's pool: the tracks in the span leave and other usable tracks of the pool come in, chosen and ordered as a build would (the Recipe's sections and hard limits applied, the transitions into and out of the span scored and checked, fewest problems first, then score). The tracks on either side of the span are held; a pinned track inside the span stays where it is; a track already elsewhere in the draft is never used. The answer names what left and what joined (`notes`, and `changes[] {op, from, to, left: [{id, title, position}], joined: [...]}`). The pool is the one the draft was built from (`pool` in the plan); a draft started from a playlist has only that playlist, so name a wider one: `--pool-all` (every track in the Library) or `--pool-playlist PLAYLIST`. When the pool has too few other usable tracks the edit is refused (`bad_request`) and says how many it has.
- A refill by clock or with a Recipe length varies the number of tracks to reach the requested length, otherwise the previous end. It refuses a miss larger than half the last replacement track. Use `--keep-count` (MCP `keep_count`) for the previous fixed number of slots. The reply includes counts and the new end time.
- A span is `FROM..TO` in positions (`22..27`), or in clock times, since the DJ speaks in time: `9:00pm..end`, `21:00..end` (the wall clock, measured from the Recipe's `start_clock`), `1:55:00..end` (time into the set, always `H:MM:SS`), with `start` and `end` for the two ends of the draft. A time as the start of a span is the first track that starts at or after it; as the end, the last track that starts at or before it (each with a minute's grace).
- `--pin TRACK@WHEN` adds the track if needed and pins it at a one-based position, wall clock or elapsed H:MM:SS. `--unpin TRACK` releases it and keeps the track. Pins belong to the draft revision and follow Undo and restore. MCP operations are `{"op":"pin","track":"117","at":"8:45pm"}` and `{"op":"unpin","track":"117"}`.
- `--hold-pins` puts pinned tracks back in their places after the operations, moving only the pinned tracks (a position pin to its position, a clock pin to the place where it starts nearest its time). It is off by default, because the DJ's edit wins: without it, an edit that moves a pinned track off its place keeps the edit and says so in `notes` and in the plan's problems (`Pin "Title": asked 8:45 pm, starts 8:41 pm (4 min early)`), with this flag as the fix. `--hold-pins` alone, with no operation, only puts the pins back.
- `--dry-run` scores the whole edit and keeps nothing.
- `--undo` takes back the latest edit and says which revision it undid (`undid: {revision, what}`). It is one step: a second `--undo` puts the edit back. To go back further, or to an earlier edit than the latest, use `set-plan history ID` and `--restore REVISION`.
- `--restore REVISION` puts the draft back as that revision left it (a revision is the `run` an edit answered with). It is itself a new revision, so nothing is lost.

An applied edit answers the scored plan with `run` (the new revision; send it back as `expected_run` to refuse a stale edit), `what` (one line, kept in the history), `notes` (plain lines for the DJ) and `changes`. A broken limit never refuses an edit: read `plan.problems`. Before a `--replace` or `--insert`, ask `set-plan suggest` which tracks fit.

Use `--expected-run REVISION` or MCP `expected_run` to reject an edit based on a stale revision. The MCP tool `change_set_plan_edit` takes ordered `operations` (`{"op": "refill", "span": "9:00pm..end"}`, `{"op": "resequence", "from": 22, "to": 27}`, `{"op": "replace", "position": 9, "track": "117"}`), or `undo`, or `restore`; and `hold_pins`, `pool` (a selection; `{}` is the whole Library), `dry_run`, `full`.

### `wreckordbox set-plan suggest`

Reads only: `set-plan suggest ID POSITION [--count 5]` answers the best other tracks for one position of a draft, best first, so a replacement is not made blind. The tracks come from the draft's pool (`--all` for every track in the Library, `--playlist PLAYLIST` for one playlist), leaving out those already in the draft and those that lack what the Recipe needs. Each is measured as the whole draft would be with it in the position:

```json
{"id": 5, "position": 9, "considered": 304,
 "current": {"id": "112", "title": "...", "score": 1.41, "problem_count": 2, "...": "..."},
 "suggestions": [
  {"id": "117", "title": "...", "artist": "...", "bpm": 122.0, "key": "8A", "intensity": 0.52,
   "score": 1.87, "plan_score": 93.6, "plan_score_change": 0.37,
   "from_previous": {"track": "108", "title": "...", "score": 0.94, "reasons": ["key: 8A to 8A, same key", "tempo: 122.00 to 122.00 BPM, +0.0%"], "rough": [], "breaks": []},
   "to_next": {"track": "121", "title": "...", "score": 0.93, "reasons": ["..."], "rough": [], "breaks": []},
   "problem_count": 1, "new_problems": [], "cleared_problems": ["8 → 9, ..."], "fits": true}]}
```

`score` is the sum of its two transitions; `plan_score_change` what the whole draft gains or loses; `from_previous` and `to_next` the two transitions with their reasons and, in `breaks`, any hard limit they would break (`the key limit (key.max_moves 2)`); `new_problems` the problems the draft would gain (a broken limit, the section's selection, the length, a clock pin moved by a longer or shorter track) and `cleared_problems` the ones it would lose; `fits` is true when it adds none. Tracks that fit are listed before tracks that do not. Then apply the one chosen with `set-plan edit ID --replace POSITION TRACK_ID`. Fails with `set_plan_not_found`, or `bad_request` for a position outside the draft. The MCP tool is `read_set_plan_suggest` (`id`, `position`, `count`, `pool`).

### `wreckordbox set-plan history`

Reads a draft's revisions, newest first: its build, every edit, undo, restore and rename.

```json
{"id": 5, "name": "Saturday sunset", "revision": 34,
 "revisions": [
  {"revision": 34, "at": 1796204235936, "source": "agent:NAME", "operation": "edit", "what": "refill 22..27 (5 out, 5 in)", "tracks": 27, "score": 93.2, "current": true},
  {"revision": 31, "at": 1796204200100, "source": "dj", "operation": "edit", "what": "swap 5 and 6", "tracks": 27, "score": 92.8, "current": false},
  {"revision": 22, "at": 1796204100000, "source": "agent:NAME", "operation": "create", "what": "built a Set plan of 27 tracks, score 93.23", "tracks": 27, "score": 93.23, "current": false}]}
```

`revision` is the Run that made it; `set-plan edit ID --restore REVISION` goes back to the draft as that revision left it. The whole history is kept for as long as the draft is. When the DJ says "undo that swap" and it was not the latest edit, find it here and restore the revision before it, or make the opposite edit; `--undo` only ever takes back the latest. The MCP tool is `read_set_plan_history`.

### `wreckordbox set-plan from-playlist`

`set-plan from-playlist PLAYLIST [--recipe FILE] [--name NAME] --source agent:NAME` keeps the playlist's exact order in a new Sidecar draft. Without a Recipe it scores key and tempo with default weights and draws no target. The draft's pool is the playlist's own tracks, so `suggest` and `--refill` need a wider pool named. The MCP tool is `change_set_plan_from_playlist`.

### `wreckordbox set-plan to-playlist`

`set-plan to-playlist ID [--name NAME] [--folder FOLDER] --source agent:NAME` saves the draft as an ordinary playlist in one Undo step. Library Protection must allow the edit. `runs unwind` of the answer's `run` takes it back: a new playlist is deleted, a replaced one gets the order and contents it had. `--replace PLAYLIST --dry-run` shows which track occurrences leave and join and counts moved positions with up to five examples. Omit `--dry-run` to apply. For a replacement, the CLI Run description names the target playlist and the Set plan ID. Repeated tracks retain their own entries. The MCP tool is `change_set_plan_to_playlist`. `playlists tracks` includes the saved plan reference, even after the draft is deleted. The window read `setplans.playlist {playlist}` and MCP `read_playlist_set_view` return the current order, transition scores, problems, Recipe text and criteria, and the saved origin.

### `wreckordbox set-plan rename`

`wreckordbox set-plan rename ID NAME --source agent:NAME` changes the draft's name. The Recipe stays as written.

### `wreckordbox set-plan delete`

Deleting a draft cannot be undone.

`wreckordbox set-plan delete ID --dry-run` says what would be deleted and what stays behind; omit `--dry-run` to delete the draft from the Sidecar (`--source agent:NAME` attributes the Run). The Library is never changed. A playlist saved from the draft keeps the draft's Recipe, so its Set view still draws the Recipe's target; the answer says so and where:

```json
{"id": 3, "name": "Saturday sunset", "deleted": true, "tracks": 26, "run": 41,
 "linked_playlists": [{"playlist_id": "1453978463", "name": "Saturday Sunset"}],
 "message": "Deleted the draft \"Saturday sunset\" (Set plan 3, 26 tracks). The Library is not changed. Its Recipe stays on the playlist \"Saturday Sunset\" (1453978463), whose Set view still draws the Recipe's target: `wreckordbox set-plan unlink 1453978463` removes it."}
```

Rename and delete refresh the window's Set plan list. MCP tools are `change_set_plan_rename` and `change_set_plan_delete`.

### `wreckordbox set-plan unlink`

Changes the Sidecar, never the Library: `set-plan unlink PLAYLIST [--dry-run] --source agent:NAME` removes the Recipe a playlist remembers from the Set plan it was saved from. The playlist and its tracks are untouched; its Set view then scores key and tempo with default weights and draws no target, like any hand-built playlist. Works with Library Protection on. Fails with `bad_request` when the playlist has no Recipe. To link it again, save a draft over it (`set-plan to-playlist ID --replace PLAYLIST`). The MCP tool is `change_set_plan_unlink`.

### `wreckordbox set-plan list`

Reads the kept Set plans, newest first. The JSON field `linked_playlists` lists each playlist that remembers a Recipe: `{"playlist_id", "plan_id", "plan_exists", "plan_name"}`. The link survives deletion of the draft: `plan_exists` is then `false`, and `plan_id` no longer names a draft that `set-plan show` can read.

### `wreckordbox lyrics`

The group for Lyrics: the words of a track, in the Sidecar, so tracks can be
matched on their themes. Never written to the Library or a Stick; `lyrics fetch`
queries LRCLIB from the CLI process (ADR 0009) while the Library service stays
offline. Each record is a Fact of the reserved Judgement kind `lyrics` (it
follows the music through a re-add, never goes stale), its value
`{"instrumental", "text", "synced", "lines": [{"at_ms", "text"}], "language",
"origin": "embedded" | "supplied", "tag", "address", "retrieved"}`. Which
record stands follows the DJ's source rules (`facts standing`).

### `wreckordbox lyrics show`

Reads the lyrics of a track. Argument: `<TRACK_ID>`. `status` is `lyrics`,
`instrumental` or `unknown` (nothing recorded).

```json
{"track": {"id": "10002", "title": "..."}, "status": "lyrics",
 "standing": {"id": 4, "kind": "lyrics", "source": {"kind": "web", "name": "https://..."},
              "value": {"instrumental": false, "text": "...", "origin": "supplied", "address": "https://...", "retrieved": "2026-11-15"}, ...},
 "records": [ /* every source's live record, newest first */ ]}
```

### `wreckordbox lyrics set`

Changes the Sidecar: one track's lyrics, from `[FILE]` or standard input, or
`--instrumental` (an explicit "no lyrics"). `--lrc` reads LRC (`[mm:ss.xx]`
lines) as synced lyrics. `--source-url URL --date YYYY-MM-DD` for lyrics taken
from the web (the record's source is then `web:URL`; the Run is `--source`'s),
`--language`, `--confidence` (default 1), `--source` (required unless `--run`),
`--run`, `--description`. The same source again replaces its own record.
Fails: `invalid_lyrics` (no words and not instrumental, both, an address
without a date, a bad date), `invalid_source`, `track_not_found`,
`sidecar_on_stick`.

```json
{"created_run": true, "run": {"id": 3, "source": {"kind": "agent", "name": "claude"}, ...},
 "fact": {"id": 4, "track_id": "10002", "kind": "lyrics", "value": {...}, ...}}
```

### `wreckordbox lyrics import-embedded`

Changes the Sidecar: reads the lyrics already in tracks' audio tags (ID3v2
`SYLT` then `USLT` in MP3, AIFF and WAV; Vorbis `LYRICS` then `UNSYNCEDLYRICS`
in FLAC and Ogg; MP4 `©lyr`) and records each as source `tool:file-tags`, all
in one Run of `--source` (required unless `--run`). The tracks are plain
arguments, `<TRACK_ID>...`, or `--tracks ID...`, or both (left out: every
track). `--dry-run` (reads and reports, records nothing, needs no source).
The audio files are only read. A file without lyrics is `none` and records
nothing (it does not mean the track has none); a missing or unreadable file is
`failed` with its `problem`. Refused, dry run included, for a Library hosted on
a Stick (`sidecar_on_stick`).

```json
{"dry_run": false, "run": {...}, "found": 5, "none": 1, "failed": 1,
 "tracks": [{"track": {"id": "10010", "title": "..."}, "found": "found", "tag": "ID3v2 USLT", "synced": false,
             "language": "eng", "fact": 12}, ...]}
```

### `wreckordbox lyrics fetch`

Changes the Sidecar (none of it with `--dry-run`): queries LRCLIB from the CLI
process (ADR 0009; no key needed) for `<TRACK_ID>...` using each track's
artist, title, album and duration. Accepts a result only when duration is
within tolerance (`--tolerance SECONDS`, default 3) and artist and title match
by the same rules `lookup check` uses, then records it through `lyrics set`
with origin `supplied`, source `web:<address>` and today's date, all in one Run
(`--source` required unless `--run` or `--dry-run`; `--description`). **Output
never contains lyric text** in either text or `--json`: per track it reports
only `status` (`found`, `instrumental`, `not_found`, `ambiguous`, `skipped`,
`failed`), `synced`, `line_count`, `language` when known, `address`, `date`,
`fact` ID and `reason`. Never overwrites a DJ-supplied or embedded lyrics
record unless `--replace` is given.

A batch is not refused whole for one track. A track that is not in the
Library, or that was not reached because the Library service was lost or
recording stopped part-way, is listed in `not_reached` with its `reason`
(and `stopped` says why the batch ended early); the text output ends with
`N not reached: ID ... Ask for these again.` What was recorded before stays
recorded: ask again for only the tracks in `not_reached`.

```sh
wreckordbox --json lyrics fetch 10001 10002 --source agent:claude
```
```json
{"dry_run": false, "run": {"id": 9, ...}, "found": 1, "instrumental": 0, "not_found": 1, "ambiguous": 0, "skipped": 0, "failed": 0,
 "tracks": [{"track": "10001", "artist": "Kessler", "title": "Night Signal", "status": "found",
             "synced": true, "line_count": 24, "address": "https://lrclib.net/api/get/12345",
             "date": "2026-11-28", "fact": 15},
            {"track": "10002", "artist": "Vane", "title": "Quiet Pulse", "status": "not_found",
             "synced": false, "line_count": 0}]}
```

Fails: `invalid_source`, `run_finished`, `sidecar_on_stick`.

### `wreckordbox lyrics list`

Reads the Library's tracks by what is known of their words. `--status
lyrics|instrumental|unknown`, `--limit` (100), `--offset`.

```json
{"counts": {"lyrics": 12, "instrumental": 3, "unknown": 85}, "total": 100, "offset": 0, "limit": 100,
 "next_offset": null, "tracks": [{"id": "10001", "title": "...", "artist": "...", "status": "unknown"}, ...]}
```

### `wreckordbox lyrics search`

Reads: full-text search of the stored lyrics with SQLite FTS5 (`engine:
"sqlite-fts5"`). `<WORDS>...`: every word must appear, in any case and order;
punctuation is ignored. Only live records are searched. `--limit` (100).

```json
{"engine": "sqlite-fts5", "text": "harbour night",
 "hits": [{"track": {"id": "10002", "title": "...", "artist": "..."}, "fact": {...}, "standing": true,
           "snippet": "Neon tide pulls the [harbour] lights...", "rank": -1.2}]}
```

### `wreckordbox schema`

The group for the Tag schema (`tag-schema.toml` in the Sidecar's folder).

### `wreckordbox schema check`

Reads the Tag schema (or `[FILE]`) and shows the MyTag categories its deck view
makes. Exits 1, naming each mistake and its line, when it cannot be used.
Fails with `tag_schema_missing` when there is none.

### `wreckordbox schema convert`

Changes the Sidecar (never the Library): writes a first Tag schema from the
MyTags and records every tag on a track as the DJ's Fact. `--dry-run` writes
nothing; `--tree CATEGORY`, `--name CATEGORY=NAME`, `--parent CHILD=PARENT`,
`--replace`, `--reimport`. Run it only when the DJ asks; the dry run is always
safe.

The genre tree's parents come from evidence first and the list's order second:
a first-level child (`> Name`) goes under the top tag that at least 60% of its
tracks, and at least 2, carry beside it, when that tag leads alone (more than
any other top tag, so more than the positional parent); otherwise it stays under
the un-prefixed tag above it in the list. `> >` tags follow the child above
them. `reparented` lists children moved against the list's order (`by`:
`evidence` or `told`), `unsettled` those left on their positional parent
because no track carries them or the evidence is weak or tied; each has its
`evidence` in words. `--parent CHILD=PARENT` (repeatable; the child's text as
written or without the `>`, the parent a top tag's text) wins over both; a
name the tree does not have is `bad_request`. The file lists the tree as it
is, each parent followed by its children, and so does the deck view. Show the
DJ the dry run's `reparented` and `unsettled` before converting for real.

```json
{"file_state": "not_written", "categories": [{"category": "Situation", "dimension": "situation", "terms": 2, ...}],
 "reparented": [{"tag": "> Fusion", "id": "jazz-fusion", "parent": "Jazz", "parent_id": "jazz", "position": "Rock",
   "by": "evidence", "tracks": 3, "carried": [{"tag": "Jazz", "tracks": 3}, {"tag": "Rock", "tracks": 0}],
   "evidence": "3 of 3 tracks carry Jazz; 0 carry Rock"}],
 "unsettled": [{"tag": "> Smooth", "position": "Rock", "by": "position", "evidence": "no track carries it", ...}],
 "facts_recorded": 3, "conflicts": [], "text": "# The Tag schema: ...", "run": null}
```

### `wreckordbox set-plan`

The group for Recipes and Set plans. A Recipe is a TOML file the DJ writes:
how Intensity should move across the set, how far tempo and key may shift
between neighbours, which Situations belong where, and weights for recency and
genre mix. The Sidecar keeps the draft. `to-playlist` saves its order through the Library edit path. Use `tracks` or `length` to size a set, `start_clock` to label it, `[[pin]]` for a fixed track and `[[section]]` for a pool within a span. [Sunset Recipe and selectors](set-planning.md).

```toml
version = 1
name = "Warm-up to peak"
tracks = 8
[intensity]
version = 3             # the Intensity method version the numbers below are written for
shape = [{ at = 0, intensity = 0.3 }, { at = 0.7, intensity = 0.85 }, { at = 1, intensity = 0.5 }]
[tempo]
max_change = 4          # percent; a hard limit
[key]
max_moves = 1           # Camelot moves; a hard limit
[situations]
place = [{ situation = "opener", from = 0, to = 0, require = true }]
```

### `wreckordbox set-plan check`

Reads a Recipe file (`<RECIPE>`) and names each mistake and its line. Exits 1
when the Recipe cannot be used. A Situation must be a term of the Tag schema's
`situation` dimension when there is one.

**The Intensity version marker.** An `[intensity]` section must say which
Intensity method version its `shape` and `max_step` are written for:
`version = 3`. A Recipe with Intensity numbers and no marker, or an older one,
is a mistake here and is refused by `build` (`recipe_invalid`): its numbers
were written for version 2's scale and would pick other tracks on version 3's.
Convert them, then add the marker. At the same Library rank:

| Version 2 | 0.70 | 0.75 | 0.79 | 0.83 | 0.87 |
|---|---|---|---|---|---|
| Version 3 | 0.41 | 0.50 | 0.61 | 0.74 | 0.85 |

The spread is about 2.5 times wider, so a `max_step` of 0.2 becomes about 0.5.
The ranks moved too (the two versions agree on which track is harder only
partly), so read the pool's version 3 values (`intensity list`) and check the
shape against them instead of trusting the table alone.

```json
{"valid": false, "problems": [{"line": 8, "message": "unknown field `max_chnge`, expected `max_change` or `weight`"}], "recipe": null}
```

### `wreckordbox set-plan build`

Changes the Sidecar (never the Library): builds a Set plan from `<RECIPE>` and a
pool (`[TRACK_ID]...`, `--playlist`, `--search`, `--genre`, `--energy`,
`--all`) and keeps it with the Recipe's text, in a Run of its own (`--source`,
default `tool:wreckordbox`; an agent passes `agent:NAME`). The same Recipe, pool and Facts
always give the same plan. Tracks with no Intensity (or no tempo or key under a
limit) are listed in `left_out` with why. A pool track whose Intensity is of an
older method version is never used beside current ones: it is left out as
"waiting to be measured again" and named in `waiting_remeasure`; run
`intensity measure` on those identifiers and build again. The plan records the
version its Intensity values are of (`plan.intensity_version`). When no plan keeps the limits, it
exits 1 with `built: false` and the criterion in the way (`tempo_change`,
`key_moves`, `intensity_step`, `situations`, `tracks`), and keeps nothing.
Refused (`sidecar_on_stick`) for a Library hosted on a Stick.

```json
{"built": true, "unsatisfiable": null,
 "set_plan": {"id": 1, "run": 4, "name": "Warm-up to peak", "pool": ["10001", "..."],
  "plan": {"intensity_version": 3,
           "tracks": [{"position": 1, "id": "10004", "bpm": 128.03, "key": "8A", "intensity": 0.31, ...}],
           "transitions": [{"from": 1, "to": 2, "score": 2.41,
             "criteria": [{"criterion": "key", "score": 0.75, "reason": "8A to 9A, 1 move"}, ...]}],
           "left_out": [], "score": 11.2}}}
```

### `wreckordbox set-plan show`

Reads one kept Set plan (`<SET_PLAN_ID>`): its tracks in order, each
transition's score and reasons, and what was left out. A plan keeps the
Intensity values and targets it was built with. One built before plans
recorded the version (`plan.intensity_version` is `null` and its tracks have
Intensity values) was built with method version 2 or earlier: it says so, its
numbers are on that scale, and it is not comparable with a current plan. Build
it again from a converted Recipe to plan on the current measure. Fails with
`set_plan_not_found`.

### `wreckordbox set-plan list`

Reads the kept Set plans, newest first.

```json
{"set_plans": [{"id": 2, "run": 5, "name": "Warm-up to peak", "tracks": 8, "score": 11.2, ...}]}
```

### `wreckordbox project`

**Changes the Library** unless `--dry-run`: writes standing Facts into Energy
(the rating) and Prep colour under `projection-policy.toml`; never overwrites a
value the DJ set by hand. `--dry-run`, `--expect PLAN` (apply only exactly
what that dry run listed), `--track ID` (repeatable), `--mytags` (the deck
view's MyTags instead). Takes the Run options; applying is one Run by
`tool:projection` unless `--source` says otherwise.

```sh
wreckordbox --json project --dry-run
```
```json
{"dry_run": true, "plan": "9d1af8d157e34e1f", "changes": [],
 "held": [{"track": "10002", "field": "energy", "before": null, "after": 3, "fact": 2, "reason": "waits_for_dj", ...}],
 "kept": [], "invalid": [], "stale": [], "library_protected": false, "policy": {...}}
```

Fails: `library_protected` when applying; refused with nothing written when
`--expect` no longer matches.

### `wreckordbox projection`

The group for Projection's barriers: writes the Ledger cannot account for.

### `wreckordbox projection barriers`

Reads the barriers and whether the DJ cleared each.

```json
{"barriers": [], "standing": 0, "allows": "A cleared barrier lets Projection fill an empty field ..."}
```

### `wreckordbox projection acknowledge`

Changes the Ledger: clears a barrier **as the DJ's decision**. Only
`--source dj` is accepted (`barrier_not_the_djs` otherwise). Only when the DJ
asked for that barrier. Not an MCP tool.

### `wreckordbox review`

The group for Facts Projection held back for the DJ, and for the titles,
artists, native Genre (`genre_field`) and Label (`label`) fields, tags and first-beat fixes agents
proposed (never projected: they wait for the DJ, and the Intake queue shows
proposed titles, artists and tags). Each waiting row also carries
`fact_reason` when the Fact was recorded with `--reason`. Filters on every
subcommand: `--track`,
`--field energy|prep_colour|title|artist|genre_field|label|tag|first_beat`,
`--from SOURCE`,
`--at-least CONFIDENCE`.

### `wreckordbox review waiting`

Reads the waiting Facts and a `token` for the listing. Default text output is
one compact line per waiting Fact (fact id, track id, title, field,
`before → after`, source, confidence). Pass `--json --compact` to drop
window-only `runs`, `row_tokens`, `library_protected`, and per-row `reason` /
`threshold`. The compact answer includes `count`, `token` and `waiting`.
Each row keeps `fact_reason` when supplied, including the reason a lookup
was held. Competing spellings for one track and field are listed by confidence
descending, newest Fact first on a tie. A held lookup carries `held: true` in
either JSON form and a `held` mark in the text row and window.

```json
{"count": 0, "waiting": [], "token": "7b7d.09612b07b5ecb5a5", "row_tokens": {}, "runs": [], "library_protected": true}
```

`stale` (left out when empty) maps each listed Fact that can no longer be
accepted as it stands to why, as `{"12": "grid changed since measured"}`:
accepting it would be refused (`review_changed`). The text output adds a
`stale:` line under the row, and `--compact` rows carry `stale` (null when
not). Whoever proposed it measures again: see
[`facts stale`](#wreckordbox-facts-stale).

Show these to the DJ; their answer is theirs to give.

A proposed title or artist is compared with the Library's text as it is
stored. `before` is that text untouched, so a row whose `before` and `after`
look alike differs by a space at the end of `before` (or a non-breaking
one): a real difference, which accepting removes.

The window can narrow this listing by field and minimum confidence, then
confirm the exact count. Its bulk decision sends `rows: [{fact, token}]`
with `skip_changed: true` to `review.accept` or `review.reject`. The service
checks each listed row, applies only unchanged rows through the existing
decision path in one Run, and returns `skipped` Fact ids. New arrivals are
never included. Without `skip_changed`, a changed row refuses the whole
selection. Library Protection and Stick-hosted refusals still apply.


### `wreckordbox review accept`

**Changes the Library** as the DJ's own hand set. `--source dj` and
`--token` (from the listing the DJ decided from) are required; `[FACT]...` or
`--all`. An optional `--run` must name an open Run owned by the DJ.
Another source or another source's Run is refused with `review_not_the_djs`. A proposed
title, artist, native Genre (`genre_field`), Label (`label`) or first beat is accepted only by
naming its Fact: `--all` and a filter or confidence never take one, and
`--field title|artist|genre_field|label|first_beat` is refused. Accepting a `first_beat` Fact applies the Downbeat grid edit and adds a plain
memory cue on the accepted beat (when none already sits within 20 ms) as one
edit through the shared edit path — one Undo step taking back both, same grid
lock, Library Protection and analysis journal as the window's Wave editor — and
refuses (writing neither) if the grid is locked or changed since the proposal
was made. Memory cues before the entry point are removed in that same edit and
come back with its Undo, because Pioneer/AlphaTheta players with Auto Cue set
to **Memory** load at the earliest memory cue: `review waiting` lists them in
`after.removes_memory_cues_ms` and `review accept` says what went in `notices`.
Later memory cues and all hot cues are never moved or deleted. A proposed tag is field `tag`;
`before` and `after` carry `dimension`, `terms`, `label` and `dimension_label`.
Plain list proposals **add** their terms to the tags the track already has in a
multi-tag dimension (and replace the tag in a single-tag one); proposals
recorded with `--remove` (optionally with `--add`) remove or replace only the
named terms (and, in a tree, any set descendants of a removed parent) while
keeping unrelated tags. `after.accept` says which (`add`, `remove` or
`replace`), with `after.adds`/`adds_label` and `after.removes`/`removes_label`
naming what actually changes. A proposal that is already true does not wait.
A rejection is keyed on the dimension and the proposed add/remove terms, not
on the word `tag`. `--all` and a confidence filter do take tag rows.
Two proposals for the same track and field (for a tag, the same dimension)
in one accept are refused (`review_competing`): the DJ chooses one. Each
accepted tag is the tag panel's own edit, after any native rows in the same
accept, so several tags are separate Undo steps; a later tag failure leaves
the earlier ones written (`review_partial`). Only on the DJ's word. Not an
MCP tool.

### `wreckordbox review reject`

Changes the Ledger: rejects waiting Facts as the DJ's decision; they are never
offered again. Requires `--source dj`. Optional `--run` joins an open Run owned by the DJ.

### `wreckordbox review rejected`

Reads the rejected suggestions and the rejection each is in. A rejected tag's
`field` is its dimension's id; `--field tag` lists it (and reopens it).

### `wreckordbox review reopen`

Changes the Ledger: rejected suggestions wait again, as the DJ's decision.
`[FACT]...`, `--all` or `--rejection ENTRY`. Requires `--source dj`. Optional
`--run` joins an open Run owned by the DJ.

### `wreckordbox backup`

The group for backups of the Library and its Sidecar. Only `backup create`
needs the service.

### `wreckordbox backup create`

Backs up the Library and its Sidecar now, as a `.zip` in the backup folder the
window uses. Changes nothing in the Library, and works while the window is open
and while Library Protection is on. Stem audio is in it only when the DJ's
backup settings say so. Older backups are kept, so make one before a change
`runs unwind` cannot take back, not before every edit.

```sh
wreckordbox --json backup create
```
```json
{"backup": {"path": "...", "created_at": 1798570800000, "bytes": 48210432, "sidecar": true, "stems": false}}
```

MCP: `change_backup_create`. Fails: `run_backup_failed` (the disk is full, say),
`stick_protected` (the backup folder is on a protected Stick).

### `wreckordbox backup list`

Reads this Library's backups, newest first. MCP: `read_backups`.

```json
{"backups": []}
```

### `wreckordbox backup restore`

**Replaces the Library and the Sidecar** with a backup. Without `--yes`,
refused with `restore_refused` and nothing done. Also refused while the window
or a service has the Library (`wreckordbox stop` first) or rekordbox runs.
Only when the DJ asks. Not an MCP tool.

### `wreckordbox sources`

The group for the DJ's configured outside lookup sources (`Preferences ›
Sources`). Answered directly from the per-user configuration file: needs no
Library and starts no service. Not an MCP tool.

### `wreckordbox sources list`

Reads which lookup sources and fields are configured, and whether command-line
access (`sources env`) is turned on. Never prints secret values.

```sh
wreckordbox --json sources list
```
```json
{"allow_cli_read": false, "sources": [{"id": "musicbrainz", "name": "MusicBrainz",
  "fields": [{"id": "contact", "label": "Contact string (User-Agent)",
              "env": "WRECKORDBOX_MUSICBRAINZ_CONTACT", "optional": false, "set": true}]}]}
```

Fails: `sources_corrupt` (file left untouched), `sources_unavailable`.

### `wreckordbox sources env`

Prints POSIX-quoted `export NAME='value'` lines (or with `--json`, `{"env": {...}}`)
for each stored lookup key. Refused with `sources_cli_disabled` unless the DJ
turned on *"Let command-line tools read these keys"* in **Preferences ›
Sources**. Never echo these values into a Fact, Run description or chat.

Fails: `sources_cli_disabled`, `sources_corrupt`, `sources_unavailable`.

### `wreckordbox stop`

Stops a Library service running by itself (not the window's: `stop_refused`).
Prints `{}`. Fails with `service_not_running` when none is.

### `wreckordbox serve`

Runs the service in the foreground. Not needed: every command starts one on
demand. Refuses (`service_already_running`) when a service owns the Library.

## The MCP server

`wreckordbox-mcp` (crate `crates/wreckordbox-mcp`) speaks the Model Context
Protocol over stdio, so an MCP client such as Claude Code can call the Library
service's commands as tools. It is a thin client of the service, exactly like
the `wreckordbox` command: it has no Library access of its own, the Library
service stays offline, and only the explicit fetch tools (`read_lookup_fetch`,
`change_lyrics_fetch`) reach the four named lookup sources (ADR 0009).
Each tool call connects to the service for this machine's Library (starting
one with the `wreckordbox` command beside it, as the CLI does), sends one
service command, and answers the service's result. A change therefore goes
through the same single edit path, Library Protection, Ledger and live update
of the window as the same change from the CLI.

The JSON-RPC it needs (`initialize`, `ping`, `tools/list`, `tools/call`) is
implemented by hand, newline-delimited on stdin and stdout; no MCP SDK is
used.

### Register it with Claude Code

From the window: **Preferences › Assistant** (or "Open an assistant in a
terminal" in the command palette) finds Claude Code, Codex, Antigravity
(`agy`) or Grok, writes this configuration (`.mcp.json`; Codex's project
`.codex/config.toml`; Grok's project `.grok/config.toml`; for Antigravity a
workspace plugin in `.agents/plugins/wreckordbox/`, with `agy mcp add` offered
for its user-wide settings) with an `AGENTS.md` of these rules into a working
folder outside the Library, and opens a terminal there with a starter prompt. It writes only the variables
below that the window itself was started with, so the agent reaches the same
Library.

By hand: build both binaries (`cargo build --release -p wreckordbox -p wreckordbox-mcp`)
and keep them in the same folder. Then, in the project's `.mcp.json` (or with
`claude mcp add wreckordbox -- /path/to/wreckordbox-mcp`):

```json
{
  "mcpServers": {
    "wreckordbox": {
      "type": "stdio",
      "command": "/path/to/target/release/wreckordbox-mcp",
      "args": [],
      "env": {}
    }
  }
}
```

The server uses the environment the CLI does: the Library rekordbox's settings
name (or `RBXPORT_OPTIONS`), `WRECKORDBOX_RUNTIME_DIR`,
`WRECKORDBOX_SIDECAR_DIR`, `WRECKORDBOX_LOADING_WAIT_SECS`. Set
`WRECKORDBOX_CLI` when the `wreckordbox` command is not beside it.

### How tools behave

- A tool whose name starts `read_` changes nothing; its description starts
  `Read only.` and it is marked `readOnlyHint`. A tool whose name starts
  `change_` changes something, and its description starts by saying what:
  the Library (through the edit path, refused while Library Protection is on),
  the Sidecar, or Library Protection.
- Each tool's input is a typed JSON schema whose properties are the service
  command's own arguments. The server checks every call against that schema
  at every level before anything reaches the service: an argument it does not
  advertise, at the top or nested (such as a `source` inside one Fact), or a
  value of the wrong type, is refused with `bad_request` naming its path
  (`facts[0].source`). Presentation options stay in MCP; bulk selections resolve
  to explicit identifiers before the service receives the command.
- A result is the service's JSON, in `structuredContent` and as text, with a
  `run` key when the call's changes are in a Run, as the CLI's `--json`. A
  refusal is a tool result with `isError: true` and the text
  `{"error":{"code":"...","message":"..."}}`: tell the DJ the message.
- **Whose work it is.** Changing tools take `run`, `source` and `description`
  as the CLI's options. `source` is `agent:NAME`, `tool:NAME` or
  `web:ADDRESS`, never the DJ (`dj` is refused with `invalid_source`). With
  neither `run` nor `source`, the change is recorded as
  `agent:<the MCP client's name>`, the `clientInfo.name` it sent with
  `initialize` (anything but letters, digits, `-`, `_` and `.` becomes `-`).
  That holds for every changing tool, `change_decision_create` included. A
  `run` the DJ started is refused (`invalid_source`), with or without a
  `source`: an agent's change never joins the DJ's Run, so it never inherits
  the DJ's attribution. Start a Run of your own with `change_run_start`.

### Where you are, the guides, and long answers

- **`read_status` first.** The server's `initialize` instructions start with
  the same lines as `wreckordbox status` (see [`wreckordbox status`](#wreckordbox-status)):
  the Library by the window's name for it and its path, the build, whether a
  window hosts the service, Library Protection, the guide's version, and any
  warning. `initialize` starts nothing, so with no service running it names
  the Library this server's environment points at and says no window is open
  on it. `read_status` answers the same text as `summary`, with the fields
  of `status --json`. Say in your first answer, in one line, which Library
  and build you are on; on a warning, or `no window is open` while the DJ
  has one open, stop and say so.
- **`read_guide`** answers this guide and **`read_set_planning_guide`** the
  set planning guide, from the documents built into the server, with no
  service: the table of contents with no arguments (and, for this guide, its
  version and the latest entries of [What changed](#what-changed)); one
  section with `section` (an id, or a command's name); the matching
  paragraphs with `search` (`limit`, `offset`); and, for this guide, only
  what changed after a version with `since`. `full` answers everything.
- **No read answers more than about 20,000 characters unless you ask.** The
  track reads page by `limit` (20, at most 200) and `offset` with compact
  rows. Every other read tool takes `full` and `skip`: when its answer is
  too long, its longest list is cut to fit and `truncated` says which list,
  how many rows of how many are shown, and the `skip` that answers the next
  ones (`next_skip`); `full: true` answers everything. A long text with no
  list is cut and named in `truncated_text`.

### Tools

Reads (each named after the CLI command it mirrors in its description):
`read_status`, `read_tracks`, `read_track`, `read_tracks_file_tags`, `read_names_check`, `read_tracks_query`, `read_mytags`,
`read_track_mytags`, `read_mytag_tracks`, `read_playlists`,
`read_playlist_tracks`, `read_history`, `read_history_tracks`,
`read_protection`, `read_intake`, `read_problems`, `read_intake_counts`,
`read_prep_colours`, `read_track_tag_panel`, `read_fact_kinds`,
`read_track_facts`, `read_standing_fact`, `read_runs`, `read_run`,
`read_decisions`, `read_decision`, `read_lookup_description`,
`read_lookup_fetch` (queries MusicBrainz, Discogs and AcoustID; records nothing),
`read_lookup_check` (a dry run), `read_mutants`, `read_mutant`,
`read_cues`, `read_review_waiting`, `read_facts_stale`, `read_review_rejected`, `read_projection_barriers`,
`read_projection_plan`, `read_sticks`, `read_stick_load_preview`,
`read_stems`, `read_intensity` (short by default; `curve: true` for the curve),
`read_sound` (short by default; `vectors: true` for the vectors), `read_sound_similar`, `read_lyrics`, `read_lyrics_list`,
`read_lyrics_search`, `read_lyrics_embedded` (`lyrics import-embedded --dry-run`),
`read_playlist_set_view`, `read_schema_check`, `read_set_plan_check`, `read_set_plans`, `read_set_plan`,
`read_set_plan_suggest`, `read_set_plan_history`,
`read_set_planning_guide` and `read_guide` (answered by the server itself, with no service).

Changes to the Library: `change_set_plan_to_playlist`, `change_track_rating`, `change_prep_colour`, `change_cues_remove`,
`change_mytag_assign`, `change_mytag_unassign`, `change_mytag_create`,
`change_mytag_rename`, `change_mytag_move`, `change_track_tags`,
`change_playlist_create`, `change_playlist_create_folder`,
`change_playlist_add_tracks`, `change_playlist_rename`,
`change_playlist_move`, `change_playlist_copy`,
`change_playlist_remove_tracks`, `change_playlist_reorder`, `change_project` (needs the `plan` of
`read_projection_plan`).

Changes to the Sidecar: `change_set_plan_edit`, `change_set_plan_delete`, `change_set_plan_unlink`,
`change_set_plan_rename`, `change_set_plan_from_playlist`, `change_run_start`, `change_run_finish`,
`change_record_facts`, `change_names_propose` (`names check --propose`; takes `dry_run`),
`change_decision_create`, `change_decision_answer`,
`change_lookup_check` (takes `run` only: the check's Decider and the Facts'
web source are the service's),
`change_mutant_create`, `change_mutant_edit`, `change_mutant_remove`,
`change_intensity_measure` (`intensity measure`, a batch of at most 50 a call),
`change_sound_measure` (`sound measure`, a batch of at most 50 a call; the model runs in the MCP server),
`change_lyrics_set`, `change_lyrics_import_embedded`,
`change_lyrics_fetch` (fetches from LRCLIB and records via `lyrics.set`; never returns lyric text),
`change_set_plan_build` (makes its own Run: takes `source`, not `run`).

Import: `read_import` (`tracks import --dry-run`) and `change_import`
(`tracks import`), which take `paths` as absolute paths. `change_import`
always answers `unwind: null`: an agent cannot take an import back. When it
answers `recording_pending: true`, its `unwind_note` says so too.

Analysis: `read_analyze` (`tracks analyze --dry-run`; `unanalysed: true` for
every track not analysed yet) and `change_analyze` (`tracks analyze`), which
takes `tracks`, at most 50 and better about ten a call, since it answers when
all are done. `again: true` is `--force`: only when the DJ asked. It always
answers `unwind: null`: an agent cannot take an analysis back.

Many changes: `read_apply` (`tracks apply --dry-run`) and `change_apply`
(`tracks apply`), which take the file's `tracks` and `create_tags` as
arguments. `change_apply` also takes `max`, `all` and `dry_run` as the bulk
tools below do.

Backups: `read_backups` (`backup list`) and `change_backup_create` (`backup
create`), which changes nothing in the Library or the Sidecar. Restoring one is
the DJ's and has no tool.

Artwork: `read_artwork_fill` (`tracks artwork fill`, the dry run) and
`change_artwork_fill` (`tracks artwork fill --apply`), a bulk Library edit
behind the same `max`, `all` and `dry_run` as the others.

Changes to Library Protection: `change_protection_on` and `change_protection_off`;
`read_protection` reports status. An agent calls `change_protection_off` only when
the DJ explicitly asked for exactly that: turning Library Protection off. A request
to edit tracks is not permission to turn it off.

MCP track lists and queries default to 20 compact rows (id, title, artist, BPM,
key, Energy/rating, duration_seconds), with total and next_offset (null at the end).
Pass offset to continue, fields (an array of TrackRecord field names) for additional
fields, or full=true for complete records. Limits must be 1..200. Intake and
Problems use the same compact pages, keeping needs; request grid, suggestions
or empty_dimensions explicitly for their detail.
CLI `tracks query --json --compact` opts into the same rows; `--fields genre,album`
adds fields. Existing CLI JSON defaults, including its 50-row query page, stay unchanged.
CLI `tracks list` keeps its existing six-field output; use query for compact pages
with length and explicit pagination.

Bulk tools taking tracks also accept selection (the read_tracks_query filters)
instead. Selection pagination is ignored: the entire match is the write target.
Use dry_run=true to see affected_count before writing, and max to refuse a larger
selection. Whole-Library targets require all=true, including omitted or empty
tracks for Projection and embedded lyrics. Facts count distinct tracks, not Facts.
Selections are resolved to explicit IDs before sending the write; Projection also
requires its existing expect plan. Counts are conservative target counts, including
tracks whose value already agrees. No match is refused, never treated as all.
Playlist copy/reorder, MyTag rename, Set plan build, Unwind and rebuild also
accept max and dry_run. Unwind previews and rebuilds report count_is_upper_bound=true.
Unwind counts distinct tracks in reversible entries (including Facts), using
the Library count only for non-track inverses; rebuild counts matched tracks. They name
a Run/Stick rather than a whole-Library filter and do not require all.
Bulk preflights are bound to the Library generation: if another client edits
before the write, selection_changed refuses it. Rebuild checks its ceiling
again against its actual plan before making its backup.

Every successful changing tool returns run_id and unwind (for a reversible Run, `change_run_unwind {"id":20}`). Finish an open Run first; preview with `read_run_unwind {"id":20}` before unwinding. Some
Ledger kinds cannot be reversed; the Unwind preview explains those. Protection
switches have no Ledger Run: run_id and unwind are null, with unwind_note explaining
why. A result that made no Run likewise never invents one.

A recipe in tools, rating a selection in one Run:

```text
change_run_start      {"description": "Energy for the new arrivals"}          -> {"id": 7, ...}
change_track_rating   {"id": "10001", "rating": 4, "run": 7}
change_mytag_assign   {"id": "700003", "tracks": ["10001", "10002"], "run": 7}
change_run_finish     {"id": 7, "outcome": "2 rated, 2 tagged"}
read_run              {"id": 7}
```

### CLI only, in this first version

Not tools, by design: the DJ's own decisions (`stick unlock`,
`projection acknowledge`, `review accept`, `review reject`, `review reopen`,
`runs spills discard`), and what is destructive or long
enough to need a person watching: `backup restore`, `tracks remove`, `playlists delete`,
`mytags merge`, `mytags delete`, `stick load`, `stems separate`,
`stems write`, `intensity measure`, `schema convert`, `runs spills replay`
(Ledger recovery, which the DJ should see). Also left out for now:
`mytags reorder`, `mytags create-category` (always refused),
`decisions decide`, `mutants clear`, `project --mytags`, `intensity cancel`,
`tracks date-added`, `stick lock` and `stick status` (Stick Protection state is kept beside the
window, not in the service), `runs spills list` and `runs spills show`,
`backup list`, `sources list` and `sources env`, `stop`, `serve`.

### MCP Unwind tools

`read_run_unwind` reads the dry run (`runs.unwind.plan`); `change_run_unwind`
applies it (`runs.unwind`). Its receipt gives a sentence describing what was put back. `reversed` counts reversed Ledger entries. `affected_count` counts distinct tracks for track changes, or reversed Ledger entries for mixed and non-track changes. `affected_unit` names the unit. Both take `id` and optional `force`. The changing
tool retains the calling agent's source and returns the new Run. A dry run
has no Run attribution and cannot write. These use the same service behavior
as `wreckordbox runs unwind`, including protection and conflict reporting.

### `wreckordbox tracks artwork`

Local artwork repair commands.

#### `wreckordbox tracks artwork fill`: missing covers from local audio

`wreckordbox tracks artwork fill [ID ...] --dry-run` (also the default without a flag)
reads embedded covers from the selected tracks' audio files. Omit IDs for the whole
Library. It reports `would_fill`, `kept`, `no_cover`, `failed` or `not_read` for each
track; it changes neither the Library nor audio files. Review that report first, then run
`wreckordbox tracks --source agent:NAME artwork fill [ID ...] --apply`. MCP:
`read_artwork_fill`, `change_artwork_fill`.

The audio files are read one at a time with no lock held, so the service answers
everyone else meanwhile. Each file has 15 seconds to answer: one on a disk that does
not (a network mount gone quiet) is `not_read`, and the files after it on the same
disk are not tried in that command. Run it again when the disk is back.

Service command: `tracks.artwork.fill`, arguments `{ "ids": [], "dry_run": true }`.
Apply is one recorded edit through the single edit path, like the window's Add
Artwork: one step of the window's Undo, reversible entries in the Ledger (`runs
unwind <RUN>` takes the artwork off again), in the Run given with `--run` or a Run
of its own under `--source` with your `--description`, answered as `run`. It takes
the backup before a large Run (`large_run`), honours Library Protection and Stick
Protection before anything is read or begun (also when nothing would be filled),
and notifies connected windows. Existing artwork is never replaced, even if its
file is missing: each track is checked again as it is written, so artwork set
while the covers were being read is `kept`. Front covers are preferred; otherwise
the first embedded picture is used. Only JPEG and PNG covers that decode are
filled (anything else is `no_cover` or `failed` with the reason); they receive the
Library's small and medium thumbnails. Unreadable files and invalid covers are
reported per track; other tracks can still be filled. No online lookup or
audio-file write is involved.

Rebuild from a Stick now carries artwork for matched tracks with no Library
artwork, into the Library's share tree with fresh references and thumbnails. A
missing or unreadable Stick image is reported as a failed artwork value; existing
Library artwork is kept. The Stick is only read.
