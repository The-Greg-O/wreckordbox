# Intake

![Intake](intake-1280.png)

The view for preparing new tracks: fix the title and artist, tag, check the grid and cues, mark Clean. Source: `../mock.html#intake-1280`, `#intake-640`, `#waves-1280`.

**Behaviour**
- The queue is every track with no Prep colour. Selecting "Problems" in the tree shows the same view over tracks marked Problem. A switcher at the top of the queue switches between the present queue and **Suggestions** (every track with proposals waiting, whether or not it already has a Prep colour, with the track count).
- Selecting a queue row loads it in the large player (Space plays and pauses; dragging a row to the Player band loads it). Phrases run above the detail waveform and under the overview.
- Title, artist and genre are edited in place. When an agent has proposals waiting for the chosen track, every proposed value is pre-filled directly in its control — Title, Artist, Genre, Energy, Prep colour, tags by dimension (proposed additions dashed; proposed removals shown as going), and First beat with its entry cue and "Show proposed" Wave switch — visibly marked as proposed with who proposed it, confidence, the agent's reason where given, and the current saved value still readable. Nothing is saved by showing a proposal.
- The DJ can edit any pre-filled value before saving: leaving it as proposed accepts the Fact on save (`review.accept`), changing it rejects the Fact and writes the DJ's own edit, and clearing/dismissing it rejects the Fact without changing the Library. Each field can also be decided on its own (`✓` / `✕`, or `Y` / `N` when focused), or the whole track saved in one pass ("Save and next" in Suggestions, or "Save" / "Mark done and next" in Intake), bringing up the next track with something waiting.
- Live proposals from a running agent appear without leaving the track (via Review's event-driven store). A value the DJ is editing is never overwritten under their hands; a newer proposal is announced inline with "Use newer" / "Keep mine".
- Tags are aligned rows in ordered dimension columns, clicked to toggle (or, in a dimension with a waiting proposal, clicked to drop a proposed addition, keep a proposed removal, or adjust tags before saving). Dimensions come from the Tag schema, or the Library’s MyTag categories; the ones projected to the deck carry a diamond and come first. Each column has a thin dimension-colour rule. Set tags are filled; a suggested tag is dashed until accepted. Library tags with no live track memberships are dimmed in place (the Library does not record starter-set provenance). `T`, or Find a tag, opens a popup: type dimension or tag words, arrows move, Enter toggles or accepts a proposal, Escape closes.
- "Mark done and next" (`Ctrl+Enter`) saves any proposals/edits, sets the Done Prep colour and loads the next track. `P` marks Problem; `]` skips. Library Protection disables saving and accepting with the reason shown (rejecting writes only the Sidecar).
- The line beside the button lists what is still empty, each thing by name ("needs Energy · Situation · cues · grid check"), never a bare "tags" while the empty dimensions are known. It informs; it does not block. A queue row, which has little room, says "needs everything" when Energy, tags, cues and the grid check are all missing.
- The grid's controls sit under the detail waveform with "First beat" (jumps to the grid's first downbeat; its key, `U`, is printed on it) and "Mark grid checked". When the controls are off, the reason is written beside them with the button that lifts it ("Library Protection is on · Turn off in Preferences"). A checked grid adds no note, so nothing below moves: the same button, at the same width, reads "✓ Checked · Unlock".

**What "needs" means** (the service's `intake::needs`; `src/lib/intakeQueue.ts` words it). A track needs nothing when:
- no proposed title or artist is still waiting for a decision;
- it has an Energy;
- it has at least one tag in every dimension that reaches the deck: with a Tag schema, the schema's deck categories; without one, every MyTag category of the Library that holds tags (the columns marked with a diamond);
- it has at least one hot cue;
- its grid is checked: the DJ locked it (rekordbox's Analysis Lock), which "Mark grid checked" does and "Unlock" on the same button undoes. Both are ordinary edits, one Undo step each.

The panel says the rule in one line under the actions. A Library with no Tag schema is the ordinary case: saving a tag there says "Tags saved." and nothing about a schema.

**States**
- Queue empty: the view says so and offers Problems.
- A tool running (Stems being split) shows as a Run in the status line and on the Stems control.
- No Stems yet: the Stems control is a single "Split" action. The same split starts from "Split into Stems" in a track's right-click menu in the Library. On a computer without the separation engine both are off and say so.

**Sizes**
- Half width (`intake-640.png`): the queue becomes "2 of 23" with what the track needs; dimension buttons page through fixed banks of columns; a long dimension reads down two subcolumns to keep fifteen tags visible without scrolling at ordinary window heights; grid, Stems and key tools move behind the command palette.

**Waveform themes** (`waves-1280.png`): 3Band, RGB, Blue, Theme, chosen from the top bar.
