import { describe, expect, it } from "vitest";
import {
  acceptNote,
  atOrAbove, atOrBelow, changedText, bulkLabel,
  bulkAcceptable,
  fieldText,
  emptyBoard,
  fromServiceListing,
  fromServiceRejected,
  groupByRun,
  isLow,
  listingChanges,
  outcomeOf,
  pendingChanges,
  pinBoard,
  received,
  toggleSelected,
  afterDecision,
  shownGroups,
  decidedNow,
  refusedBoard,
  showLatest,
  rowsToAccept,
  valueText,
  fieldChoices,
  reasonText,
  whyText,
  type ReviewListing,
} from "./reviewQueue";

const held = (fact: number, track: string, confidence: number, after: unknown = 3, field = "energy") => ({
  track, title: `Track ${track}`, field, before: null, after, fact,
  source: { kind: "agent", name: "tagger" }, confidence, reason: "waits_for_dj",
});

function service(rows: ReturnType<typeof held>[], runs: { id: number; facts: number[]; finished?: boolean }[], token = "t1") {
  return {
    listing: {
      waiting: rows, count: rows.length, library_protected: false, token,
      row_tokens: Object.fromEntries(rows.map((r) => [String(r.fact), `${token}:${r.fact}`])),
      runs: runs.map((r) => ({
        id: r.id, source: { kind: "agent", name: "tagger" }, description: `Run ${r.id}`,
        started_at: 1_700_000_000_000, finished_at: r.finished ? 1_700_000_100_000 : null, outcome: null, facts: r.facts,
      })),
    },
    rows: rows.map((r) => ({ id: r.track, title: r.title })),
  };
}

const listing = (rows: ReturnType<typeof held>[], runs: { id: number; facts: number[]; finished?: boolean }[], token = "t1"): ReviewListing =>
  fromServiceListing(service(rows, runs, token));

describe("the listing in the view's terms", () => {
  it("lifts the service's answer: facts, token, Runs and each track's deck row", () => {
    const l = listing([held(5, "10001", 0.9), held(7, "10002", 0.4)], [{ id: 2, facts: [5, 7] }]);
    expect(l.token).toBe("t1");
    expect(l.facts.map((f) => f.fact)).toEqual([5, 7]);
    expect(l.facts[0]).toMatchObject({ track: "10001", title: "Track 10001", field: "energy", before: null, after: 3, confidence: 0.9, source: { kind: "agent", name: "tagger" } });
    expect(l.runs[0]).toMatchObject({ id: 2, description: "Run 2", finishedAt: null, facts: [5, 7] });
    expect(l.decks["10002"]?.title).toBe("Track 10002");
  });

  it("groups by Run, lowest Run first, Facts by identifier, so a Fact that arrives later goes to the end of its Run", () => {
    const l = listing(
      [held(9, "10001", 0.9), held(3, "10002", 0.8), held(4, "10003", 0.7)],
      [{ id: 8, facts: [9] }, { id: 2, facts: [3, 4] }],
    );
    const groups = groupByRun(l);
    expect(groups.map((g) => g.run?.id)).toEqual([2, 8]);
    expect(groups[0]!.facts.map((f) => f.fact)).toEqual([3, 4]);
  });

  it("ranks competing spellings inside a Run without moving other rows", () => {
    const l = listing([
      held(1, "a", 0.4, "A", "artist"), held(2, "b", 0.3),
      held(3, "a", 0.9, "B", "artist"), held(4, "a", 0.9, "C", "artist"),
    ], [{ id: 1, facts: [1, 2, 3, 4] }]);
    expect(groupByRun(l)[0]?.facts.map(f => f.fact)).toEqual([4, 2, 3, 1]);
  });

  it("puts a Fact whose Run is not named in a group of its own rather than drop it", () => {
    const l = listing([held(3, "10002", 0.8), held(4, "10003", 0.7)], [{ id: 2, facts: [3] }]);
    const groups = groupByRun(l);
    expect(groups.map((g) => g.run?.id ?? null)).toEqual([2, null]);
    expect(groups[1]!.facts.map((f) => f.fact)).toEqual([4]);
  });

  it("chooses every Fact at or above a confidence, and only those", () => {
    const facts = listing([held(1, "a", 0.8), held(2, "b", 0.79), held(3, "c", 0.95)], [{ id: 1, facts: [1, 2, 3] }]).facts;
    expect(atOrAbove(facts, 0.8)).toEqual([1, 3]);
    expect(atOrAbove(facts, 0)).toEqual([1, 2, 3]);
    expect(atOrAbove(facts, 1)).toEqual([]);
  });

  it("calls a confidence below 0.6 low", () => {
    expect(isLow(0.59)).toBe(true);
    expect(isLow(0.6)).toBe(false);
  });

  it("words values and why a Fact was held back", () => {
    expect(valueText("energy", null)).toBe("—");
    expect(valueText("energy", 4)).toBe("4");
    expect(valueText("prep_colour", { id: 5, colour: "Green", label: "Clean" })).toBe("Clean");
    expect(valueText("prep_colour", { id: 5, colour: "Green", label: "" })).toBe("Green");
    expect(reasonText({ reason: "waits_for_dj", threshold: undefined })).toBe("waits for you");
    expect(reasonText({ reason: "below_confidence", threshold: 0.7 })).toBe("held: below 0.70");
    expect(reasonText({ reason: "duration mismatch", threshold: undefined })).toBe("held: duration mismatch");
  });
});

describe("the Why column and the Field menu", () => {
  const agent = { kind: "agent", name: "tagger" };

  it("says who proposed the value, how sure, and what it replaces", () => {
    expect(whyText({ reason: "waits_for_dj", threshold: undefined, source: agent, confidence: 0.86, field: "energy", before: null }))
      .toBe("agent:tagger suggested this at 0.86 · your value is empty");
    expect(whyText({ reason: "waits_for_dj", threshold: undefined, source: agent, confidence: 0.9, field: "title", before: "old name" }))
      .toBe("agent:tagger suggested this at 0.90 · replaces “old name”");
    expect(whyText({ reason: "waits_for_dj", threshold: undefined, source: { kind: "import", name: "" }, confidence: 1, field: "artist", before: "" }))
      .toBe("import suggested this at 1.00 · your value is empty");
  });

  it("adds why Projection held a Fact back when it was not only waiting for the DJ", () => {
    expect(whyText({ reason: "below_confidence", threshold: 0.7, source: agent, confidence: 0.55, field: "energy", before: 3 }))
      .toBe("agent:tagger suggested this at 0.55 · replaces “3” · held: below 0.70");
  });

  it("lists the fields in one fixed order whatever order they wait in, keeping the chosen one", () => {
    expect(fieldChoices(["artist", "title", "energy", "artist"], "all")).toEqual(["energy", "title", "artist"]);
    expect(fieldChoices(["title", "artist", "energy"], "all")).toEqual(["energy", "title", "artist"]);
    expect(fieldChoices(["tag", "zeta", "alpha", "prep_colour"], "all")).toEqual(["prep_colour", "tag", "alpha", "zeta"]);
    expect(fieldChoices(["energy"], "artist")).toEqual(["energy", "artist"]);
  });
});

describe("what changed between two listings", () => {
  it("names new Facts, Facts gone and Facts whose row changed", () => {
    const before = listing([held(1, "a", 0.8), held(2, "b", 0.7)], [{ id: 1, facts: [1, 2] }]);
    const after = listing([held(1, "z", 0.8), held(3, "c", 0.7)], [{ id: 1, facts: [1, 3] }], "t2");
    expect(listingChanges(before, after)).toEqual({ added: [3], gone: [2], changed: [1] });
  });
});

describe("the board: rows arriving live never move under the pointer", () => {
  const first = listing([held(1, "a", 0.9), held(2, "b", 0.5)], [{ id: 1, facts: [1, 2] }], "t1");
  const more = listing([held(1, "a", 0.9), held(2, "b", 0.5), held(3, "c", 0.95)], [{ id: 1, facts: [1, 2, 3] }], "t2");

  it("shows a new listing at once while the DJ is not over the list", () => {
    const board = received(received(emptyBoard(), first), more);
    expect(board.shown?.token).toBe("t2");
    expect(pendingChanges(board)).toBeNull();
  });

  it("holds a new listing while pinned, says what is pending, and shows it when let go", () => {
    let board = pinBoard(received(emptyBoard(), first), true);
    board = received(board, more);
    expect(board.shown?.token).toBe("t1");
    expect(pendingChanges(board)).toEqual({ added: [3], gone: [], changed: [] });
    board = pinBoard(board, false);
    expect(board.shown?.token).toBe("t2");
    expect(pendingChanges(board)).toBeNull();
  });

  it("keeps a selection to rows still shown unchanged when a listing is shown", () => {
    let board = received(emptyBoard(), first);
    board = toggleSelected(toggleSelected(board, 1), 2);
    expect([...board.selected]).toEqual([1, 2]);
    const changed = listing([held(1, "a", 0.9), held(2, "b", 0.6)], [{ id: 1, facts: [1, 2] }], "t3");
    board = received(board, changed);
    // Fact 2's row changed: it is no longer chosen; the DJ chooses it again.
    expect([...board.selected]).toEqual([1]);
  });

  it("a forced listing (after a refusal) is shown even when pinned, with the changes marked", () => {
    let board = pinBoard(received(emptyBoard(), first), true);
    board = received(board, more, { force: true });
    expect(board.shown?.token).toBe("t2");
    expect(board.marked).toEqual({ added: [3], gone: [], changed: [] });
  });
});

describe("after the DJ's own decision", () => {
  const three = listing([held(1, "a", 0.9), held(2, "b", 0.5), held(3, "c", 0.7)], [{ id: 1, facts: [1, 2, 3] }], "t1");
  const without2 = listing([held(1, "a", 0.9), held(3, "c", 0.7)], [{ id: 1, facts: [1, 3] }], "t2");

  it("while pinned, the decided rows stay in place, marked, and the new token is the one shown", () => {
    let board = pinBoard(received(emptyBoard(), three), true);
    board = afterDecision(board, without2, [2], "accepted");
    expect(board.shown?.token).toBe("t2");
    const rows = shownGroups(board)[0]!.rows;
    expect(rows.map((r) => [r.fact.fact, r.ghost])).toEqual([[1, null], [2, "accepted"], [3, null]]);
    // Leaving the list lets them go.
    board = pinBoard(board, false);
    expect(shownGroups(board)[0]!.rows.map((r) => r.fact.fact)).toEqual([1, 3]);
  });

  it("a Run whose last row was decided keeps its place while pinned", () => {
    const two = listing([held(1, "a", 0.9), held(5, "e", 0.9)], [{ id: 1, facts: [1] }, { id: 2, facts: [5] }], "t1");
    const after = listing([held(5, "e", 0.9)], [{ id: 2, facts: [5] }], "t2");
    const board = afterDecision(pinBoard(received(emptyBoard(), two), true), after, [1], "rejected");
    expect(shownGroups(board).map((g) => g.run?.id)).toEqual([1, 2]);
  });

  it("when something else changed too, the new listing is held, not shown, while pinned", () => {
    const other = listing([held(1, "a", 0.9), held(3, "c", 0.7), held(4, "d", 0.8)], [{ id: 1, facts: [1, 3, 4] }], "t3");
    let board = pinBoard(received(emptyBoard(), three), true);
    board = afterDecision(board, other, [2], "accepted");
    expect(board.shown?.token).toBe("t1");
    expect(pendingChanges(board)).toEqual({ added: [4], gone: [], changed: [] });
  });
});

describe("the outcome of a decision", () => {
  it("is done with what was decided", () => {
    expect(outcomeOf({ ok: true, count: 2, decided: [{ fact: 1 }, { fact: 2 }] })).toEqual({ kind: "done", count: 2, facts: [1, 2], rejection: null });
    expect(outcomeOf({ ok: true, count: 1, decided: [{ fact: 4 }], rejection: { entry: 17, run: 3, at: 1 } })).toMatchObject({ kind: "done", rejection: 17 });
  });

  it("a part-way accept is never success: it names what was applied and what was not", () => {
    expect(outcomeOf({ ok: false, error: { code: "review_partial", message: "stopped", applied: [1], notApplied: [2, 3] } }))
      .toEqual({ kind: "partial", message: "stopped", applied: [1], notApplied: [2, 3] });
  });

  it("a refusal keeps its code and words", () => {
    expect(outcomeOf({ ok: false, error: { code: "review_changed", message: "Fact 3 is no longer waiting" } }))
      .toEqual({ kind: "refused", code: "review_changed", message: "Fact 3 is no longer waiting" });
  });
});

describe("after a refusal (wbx-74 review)", () => {
  const first = listing([held(1, "a", 0.9), held(2, "b", 0.85)], [{ id: 1, facts: [1, 2] }], "t1");
  const more = listing([held(1, "a", 0.9), held(2, "b", 0.85), held(3, "c", 0.95)], [{ id: 1, facts: [1, 2, 3] }], "t2");

  it("keeps what was shown through reads, pins and unpins until the DJ asks for the list as it is now", () => {
    let board = refusedBoard(pinBoard(received(emptyBoard(), first), true));
    board = received(board, more);
    board = pinBoard(board, false);
    board = afterDecision(board, more, [], "accepted");
    expect(board.shown?.token).toBe("t1");
    board = showLatest(board);
    expect(board.held).toBe(false);
    expect(board.shown?.token).toBe("t2");
    expect(board.marked).toEqual({ added: [3], gone: [], changed: [] });
  });

  it("an accept sends each chosen row with its own token", () => {
    expect(rowsToAccept(first, [2])).toEqual([{ fact: 2, token: "t1:2" }]);
  });

  it("a decision applied is drawn inert at once, and leaves the selection", () => {
    let board = toggleSelected(received(emptyBoard(), first), 2);
    board = decidedNow(board, [2], "accepted");
    expect(shownGroups(board)[0]!.rows.map((r) => r.ghost)).toEqual([null, "accepted"]);
    expect(board.selected.size).toBe(0);
  });
});

describe("fieldText and valueText for proposed titles and artists (wbx-66)", () => {
  it("names the field and shows the text as proposed", () => {
    expect(fieldText("title")).toBe("Title");
    expect(fieldText("artist")).toBe("Artist");
    expect(valueText("title", "A Better Title")).toBe("A Better Title");
  });
});

describe("the confidence bulk accept (wbx-66 review)", () => {
  it("never takes a proposed title or artist, whatever its confidence", () => {
    const facts = listing([held(1, "a", 0.9), held(2, "b", 0.95), held(3, "c", 0.85)], [{ id: 1, facts: [1, 2, 3] }]).facts
      .map((f) => (f.fact === 2 ? { ...f, field: "title" } : f.fact === 3 ? { ...f, field: "artist" } : f));
    expect(bulkAcceptable(facts, 0.8)).toEqual([1]);
    expect(atOrAbove(facts, 0.8)).toEqual([1, 2, 3]);
  });
});

describe("a proposed tag in Review (wbx-45.26)", () => {
  const after = { dimension: "situation", terms: ["peak"], label: "Peak", dimension_label: "Situation" };

  it("names the field Tag and shows the dimension with the label", () => {
    expect(fieldText("tag")).toBe("Tag");
    expect(valueText("tag", after)).toBe("Situation: Peak");
  });

  it("is a Tag row in the rejected list, though the service files it under the dimension's id", () => {
    const [row] = fromServiceRejected({
      rejected: [{
        fact: 7, track: "10001", field: "situation", value: after, canonical: 1, source: { kind: "agent", name: "tagger" }, confidence: 0.84,
        rejection: { entry: 12, run: 3, at: 0 },
      }],
    });
    expect(row).toMatchObject({ fact: 7, field: "tag", entry: 12 });
    expect(`${fieldText(row!.field)} ${valueText(row!.field, row!.value)}`).toBe("Tag Situation: Peak");
  });

  it("is taken by a confidence bulk accept, which still leaves title and artist", () => {
    const facts = listing(
      [held(1, "a", 0.9), held(2, "b", 0.95), held(4, "d", 0.84, after, "tag")],
      [{ id: 1, facts: [1, 2, 4] }],
    ).facts.map((f) => (f.fact === 2 ? { ...f, field: "title" } : f));
    expect(bulkAcceptable(facts, 0.8)).toEqual([1, 4]);
  });
});

describe("overlapping reads after the DJ's decisions", () => {
  const first = listing([held(1, "a", 0.9), held(2, "b", 0.5), held(3, "c", 0.7)], [{ id: 1, facts: [1, 2, 3] }]);
  it("accounts for all confirmed decisions, even when their refreshes overlap", () => {
    let board = pinBoard(received(emptyBoard(), first), true);
    board = decidedNow(board, [1], "accepted");
    board = decidedNow(board, [2], "rejected");
    const fresh = listing([held(3, "c", 0.7)], [{ id: 1, facts: [3] }], "t2");
    board = afterDecision(board, fresh, [2], "rejected");
    expect(pendingChanges(board)).toBeNull();
    expect(shownGroups(board)[0]!.rows.map(r => r.ghost)).toEqual(["accepted", "rejected", null]);
  });
  it("still reports an outside removal while suppressing the DJ's own removal", () => {
    let board = decidedNow(pinBoard(received(emptyBoard(), first), true), [1], "accepted");
    board = received(board, listing([held(3, "c", 0.7)], [{ id: 1, facts: [3] }], "t2"));
    expect(pendingChanges(board)).toEqual({ added: [], changed: [], gone: [2] });
  });
});

 it("rejects below the ceiling inclusively and describes the actual fields", () => {
   const facts = listing([held(1, "a", 0.59), held(2, "b", 0.6), held(3, "c", 0.9)], []).facts;
   expect(atOrBelow(facts, 0.6)).toEqual([1, 2]);
   expect(bulkLabel("reject", facts, [1, 2], 0.6)).toBe("Reject 2 Energy suggestions at 0.60 or below");
 });
 it("highlights additions, deletions, casing, and Unicode without losing characters", () => {
   expect(changedText("Track (Extended Mix)", "Track (Radio Mix)")).toEqual(["Track (", "Extended", " Mix)"]);
   expect(changedText("Track", "Track (Dub)")).toEqual(["Track", "", ""]);
   expect(changedText("Track (Dub)", "Track")).toEqual(["Track", " (Dub)", ""]);
   expect(changedText("🌅 Mix", "🌃 Mix")).toEqual(["", "🌅", " Mix"]);
   expect(changedText("TRACK", "Track")).toEqual(["T", "RACK", ""]);
 });

describe("what accepting a proposed tag does (wbx-hpd)", () => {
  const before = { dimension: "setting", terms: ["peak"], label: "Peak", dimension_label: "Situation" };
  it("adds in a dimension of several tags, replaces in a single-tag one, and says nothing with nothing set", () => {
    expect(acceptNote("tag", before, { ...before, terms: ["warm-up"], label: "Warm-up", accept: "add" })).toBe("adds to “Peak”");
    expect(acceptNote("tag", before, { ...before, terms: ["warm-up"], label: "Warm-up", accept: "replace" })).toBe("replaces “Peak”");
    expect(acceptNote("tag", { ...before, terms: [], label: "" }, { ...before, accept: "add" })).toBe("");
    expect(acceptNote("energy", 3, 4)).toBe("");
  });
  it("the Why column does not say an added tag replaces the tags set", () => {
    const fact = { reason: "waits_for_dj", threshold: undefined, source: { kind: "agent" as const, name: "tagger" }, confidence: 0.84, field: "tag" as const, before };
    expect(whyText({ ...fact, after: { ...before, label: "Warm-up", accept: "add" } })).toBe("agent:tagger suggested this at 0.84 · adds to “Situation: Peak”");
    expect(whyText({ ...fact, after: { ...before, label: "Warm-up", accept: "replace" } })).toBe("agent:tagger suggested this at 0.84 · replaces “Situation: Peak”");
  });
});

describe("richer proposals: reasons, tag removals/replacements, and genre_field", () => {
  const agent = { kind: "agent", name: "tagger" };

  it("lifts fact_reason from the service listing and puts it ahead of generated text in whyText", () => {
    const raw = service(
      [{ ...held(10, "10001", 0.82, 2, "energy"), fact_reason: "Intensity 0.71 sits on the median of Energy 2 tracks" } as ReturnType<typeof held>],
      [{ id: 1, facts: [10] }],
    );
    const l = fromServiceListing(raw);
    expect(l.facts[0]?.factReason).toBe("Intensity 0.71 sits on the median of Energy 2 tracks");
    expect(whyText(l.facts[0]!)).toBe(
      "Intensity 0.71 sits on the median of Energy 2 tracks · agent:tagger suggested this at 0.82 · your value is empty",
    );
  });

  it("formats tag removal and replacement in valueText, acceptNote, and whyText", () => {
    const before = { dimension: "genre", terms: ["prog", "deep"], label: "Progressive, Deep", dimension_label: "Genre" };
    const removeAfter = {
      dimension: "genre",
      terms: ["deep"],
      label: "Deep",
      dimension_label: "Genre",
      accept: "remove",
      adds: [],
      adds_label: "",
      removes: ["prog"],
      removes_label: "Progressive",
    };
    const replaceAfter = {
      dimension: "genre",
      terms: ["deep", "downtempo"],
      label: "Deep, Downtempo",
      dimension_label: "Genre",
      accept: "replace",
      adds: ["downtempo"],
      adds_label: "Downtempo",
      removes: ["prog"],
      removes_label: "Progressive",
    };
    expect(valueText("tag", removeAfter)).toBe("Genre: removes Progressive");
    expect(acceptNote("tag", before, removeAfter)).toBe("removes “Progressive”");
    expect(whyText({
      reason: "waits_for_dj",
      threshold: undefined,
      source: agent,
      confidence: 0.81,
      field: "tag",
      before,
      after: removeAfter,
      factReason: "Too slow for Progressive",
    })).toBe("Too slow for Progressive · agent:tagger suggested this at 0.81 · removes “Progressive”");

    expect(valueText("tag", replaceAfter)).toBe("Genre: Downtempo (removes Progressive)");
    expect(acceptNote("tag", before, replaceAfter)).toBe("replaces “Progressive”");
    expect(whyText({
      reason: "waits_for_dj",
      threshold: undefined,
      source: agent,
      confidence: 0.86,
      field: "tag",
      before,
      after: replaceAfter,
    })).toBe("agent:tagger suggested this at 0.86 · replaces “Progressive”");
  });

  it("offers the Label filter and keeps label proposals out of bulk acceptance", () => {
    expect(fieldText("label")).toBe("Label");
    expect(fieldChoices(["tag", "label", "genre_field"], "all")).toEqual(["genre_field", "label", "tag"]);
    const facts = listing([held(1, "a", 1, "Cloud Loom", "label")], [{ id: 1, facts: [1] }]).facts;
    expect(bulkAcceptable(facts, 0)).toEqual([]);
  });

  it("handles genre_field like title and artist: named Genre, ordered before tag, excluded from bulk accept", () => {
    expect(fieldText("genre_field")).toBe("Genre");
    expect(valueText("genre_field", "Indie Dance")).toBe("Indie Dance");
    expect(fieldChoices(["tag", "genre_field", "artist"], "all")).toEqual(["artist", "genre_field", "tag"]);
    const facts = listing(
      [held(1, "a", 0.9, 3, "energy"), held(2, "b", 0.95, "Indie Dance", "genre_field")],
      [{ id: 1, facts: [1, 2] }],
    ).facts;
    expect(bulkAcceptable(facts, 0.8)).toEqual([1]);
  });
});
