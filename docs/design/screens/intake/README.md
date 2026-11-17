# Intake

![Intake](intake-1280.png)

The view for preparing new tracks: fix the title and artist, tag, check the grid and cues, mark Clean. Source: `../mock.html#intake-1280`, `#intake-640`, `#waves-1280`.

**Behaviour**
- The queue is every track with no Prep colour. Selecting "Problems" in the tree shows the same view over tracks marked Problem.
- Selecting a queue row loads it in the large player. Phrases run above the detail waveform and under the overview.
- Title and artist are edited in place. A proposed value from an agent appears under the field; `Tab` accepts it.
- Tags are aligned rows in ordered dimension columns, clicked to toggle. Dimensions come from the Tag schema, or the Library’s MyTag categories; the ones projected to the deck carry a diamond and come first. Each column has a thin dimension-colour rule. Set tags are filled; a suggested tag is dashed until accepted. Accepting a suggested tag adds it to the tags set in that dimension (its mark reads “+ proposed”, its title says what it adds to); in a dimension that takes one tag it replaces that tag, and the chip shows what it replaces. Library tags with no live track memberships are dimmed in place (the Library does not record starter-set provenance). `T`, or Find a tag, opens a popup: type dimension or tag words, arrows move, Enter toggles or accepts a proposal, Escape closes.
- "Mark Clean and next" (`Ctrl+Enter`) sets the Prep colour and loads the next track. `P` marks Problem; `]` skips.
- The line beside the button lists what is still empty, each thing by name ("needs Energy · Situation · cues · grid check"), never a bare "tags" while the empty dimensions are known. It informs; it does not block. A queue row, which has little room, says "needs everything" when Energy, tags, cues and the grid check are all missing.
- An accepted proposal leaves its row behind ("✓ Accepted") and the field shows the value at once, so the next proposal's button never moves under the pointer.
- The grid's controls sit under the detail waveform with "First beat" (jumps to the grid's first downbeat; its key, `U`, is printed on it) and "Mark grid checked". When the controls are off, the reason is written beside them with the button that lifts it ("Grid is checked and locked · Unlock to edit", "Library Protection is on · Turn off in Preferences").

**What "needs" means** (the service's `intake::needs`; `src/lib/intakeQueue.ts` words it). A track needs nothing when:
- no proposed title or artist is still waiting for a decision;
- it has an Energy;
- it has at least one tag in every dimension that reaches the deck: with a Tag schema, the schema's deck categories; without one, every MyTag category of the Library that holds tags (the columns marked with a diamond);
- it has at least one hot cue;
- its grid is checked: the DJ locked it (rekordbox's Analysis Lock), which "Mark grid checked" does and "Unlock to edit" undoes. Both are ordinary edits, one Undo step each.

The panel says the rule in one line under the actions. A Library with no Tag schema is the ordinary case: saving a tag there says "Tags saved." and nothing about a schema.

**States**
- Queue empty: the view says so and offers Problems.
- A tool running (Stems being split) shows as a Run in the status line and on the Stems control.
- No Stems yet: the Stems control is a single "Split" action.

**Sizes**
- Half width (`intake-640.png`): the queue becomes "2 of 23" with what the track needs; dimension buttons page through fixed banks of columns; a long dimension reads down two subcolumns to keep fifteen tags visible without scrolling at ordinary window heights; grid, Stems and key tools move behind the command palette.

**Waveform themes** (`waves-1280.png`): 3Band, RGB, Blue, Theme, chosen from the top bar.
