import { describe, expect, it } from "vitest";

import type { RowDto } from "@/ipc/types";
import type { ReviewListing, WaitingFact } from "./reviewQueue";
import type { PanelDimension } from "./tagPanel";
import {
  buildFieldPlan,
  buildTrackSavePlan,
  classifyDraftValue,
  indexTrackProposals,
  reconcileDrafts,
  suggestionsQueue,
  suggestionsTrackCount,
  tagProposalFromFact,
  toggleProposedTag,
  type ProposalDraftMap,
  type SavedTrackValues,
} from "./intakeProposals";

const row = (id: string, over: Partial<RowDto> = {}): RowDto => ({
  id,
  trackNo: 1,
  title: `Track ${id}`,
  artist: `Artist ${id}`,
  album: "",
  genre: "House",
  label: "",
  comment: "",
  bpmX100: 12400,
  key: "8A",
  durationSec: 360,
  rating: 0,
  analysed: 1,
  dateAdded: "",
  releaseDate: "",
  hotCues: [],
  artworkHue: 120,
  hasArtwork: false,
  ...over,
});

const fact = (over: Partial<WaitingFact> & Pick<WaitingFact, "fact" | "track" | "field">): WaitingFact => ({
  title: `Track ${over.track}`,
  before: null,
  after: null,
  source: { kind: "agent", name: "tagger" },
  confidence: 0.85,
  reason: "waits_for_dj",
  threshold: undefined,
  ...over,
});

const situationDim: PanelDimension = {
  id: "setting",
  label: "Situation",
  deck: true,
  tree: false,
  tagParents: false,
  single: false,
  edit: "my_tag",
  tags: [
    { id: "warm-up", name: "Warm-up", parent: null, depth: 0, myTag: "t-warm" },
    { id: "opener", name: "Opener", parent: null, depth: 0, myTag: "t-open" },
    { id: "peak", name: "Peak", parent: null, depth: 0, myTag: "t-peak" },
    { id: "closer", name: "Closer", parent: null, depth: 0, myTag: "t-close" },
  ],
};

const vocalsDim: PanelDimension = {
  id: "vocals",
  label: "Vocals",
  deck: false,
  tree: false,
  tagParents: false,
  single: true,
  edit: "fact",
  tags: [
    { id: "male", name: "Male", parent: null, depth: 0, myTag: null },
    { id: "female", name: "Female", parent: null, depth: 0, myTag: null },
  ],
};

const saved: SavedTrackValues = {
  trackId: "1",
  title: "Old Title",
  artist: "Old Artist",
  genre: "House",
  energy: 2,
  prepColourId: null,
  tagsByDimension: { setting: ["peak"], vocals: ["male"] },
};

describe("suggestionsQueue", () => {
  it("groups waiting facts by track with counts and field summaries", () => {
    const listing: ReviewListing = {
      facts: [
        fact({ fact: 1, track: "1", field: "energy", after: 4, confidence: 0.9 }),
        fact({ fact: 2, track: "2", field: "title", after: "New", confidence: 0.52 }),
        fact({ fact: 3, track: "1", field: "genre_field", after: "Deep House", confidence: 0.88 }),
        fact({
          fact: 4,
          track: "1",
          field: "tag",
          after: { dimension: "setting", terms: ["warm-up"], label: "Warm-up", dimension_label: "Situation", accept: "add" },
          confidence: 0.84,
        }),
      ],
      token: "tok.1",
      rowTokens: { 1: "r1.0", 2: "r2.0", 3: "r3.0", 4: "r4.0" },
      runs: [],
      libraryProtected: false,
      decks: { "1": row("1"), "2": row("2") },
    };

    expect(suggestionsTrackCount(listing)).toBe(2);
    const entries = suggestionsQueue(listing);
    expect(entries.map((e) => e.trackId)).toEqual(["1", "2"]);
    expect(entries[0]?.facts.map((f) => f.fact)).toEqual([1, 3, 4]);
    expect(entries[0]?.fieldsSummary).toBe("3 proposals: Energy, Genre, Situation");
    expect(entries[0]?.hasLowConfidence).toBe(false);
    expect(entries[1]?.fieldsSummary).toBe("1 proposal: Title");
    expect(entries[1]?.hasLowConfidence).toBe(true);
  });

  it("returns empty when listing is null or has no waiting facts", () => {
    expect(suggestionsTrackCount(null)).toBe(0);
    expect(suggestionsQueue(null)).toEqual([]);
  });
});

describe("pre-fill & tag proposal extraction", () => {
  it("extracts proposed additions, removals, and resulting term sets for add, remove, replace, and single-tag proposals", () => {
    const addFact = fact({
      fact: 10,
      track: "1",
      field: "tag",
      before: { dimension: "setting", terms: ["peak"], label: "Peak", dimension_label: "Situation" },
      after: {
        dimension: "setting",
        terms: ["warm-up", "opener"],
        label: "Warm-up, Opener",
        dimension_label: "Situation",
        accept: "add",
        adds: ["warm-up", "opener"],
        adds_label: "Warm-up, Opener",
      },
    });
    const added = tagProposalFromFact(addFact, "r10.0", ["peak"], situationDim);
    expect(added?.proposedAdds).toEqual(["warm-up", "opener"]);
    expect(added?.proposedRemoves).toEqual([]);
    expect(added?.proposedResult).toEqual(["warm-up", "opener", "peak"]);

    const deltaFact = fact({
      fact: 11,
      track: "1",
      field: "tag",
      before: { dimension: "setting", terms: ["peak"], label: "Peak", dimension_label: "Situation" },
      after: {
        dimension: "setting",
        terms: ["warm-up"],
        label: "Warm-up",
        dimension_label: "Situation",
        accept: "replace",
        adds: ["warm-up"],
        removes: ["peak"],
        proposed_add: ["warm-up"],
        proposed_remove: ["peak"],
      },
    });
    const delta = tagProposalFromFact(deltaFact, "r11.0", ["peak"], situationDim);
    expect(delta?.proposedAdds).toEqual(["warm-up"]);
    expect(delta?.proposedRemoves).toEqual(["peak"]);
    expect(delta?.proposedResult).toEqual(["warm-up"]);

    const removeOnly = fact({
      fact: 12,
      track: "1",
      field: "tag",
      before: { dimension: "setting", terms: ["peak"], label: "Peak", dimension_label: "Situation" },
      after: {
        dimension: "setting",
        terms: [],
        label: "",
        dimension_label: "Situation",
        accept: "remove",
        adds: [],
        removes: ["peak"],
        proposed_add: [],
        proposed_remove: ["peak"],
      },
    });
    const removed = tagProposalFromFact(removeOnly, "r12.0", ["peak"], situationDim);
    expect(removed?.proposedAdds).toEqual([]);
    expect(removed?.proposedRemoves).toEqual(["peak"]);
    expect(removed?.proposedResult).toEqual([]);

    const singleReplace = fact({
      fact: 13,
      track: "1",
      field: "tag",
      before: { dimension: "vocals", terms: ["male"], label: "Male", dimension_label: "Vocals" },
      after: {
        dimension: "vocals",
        terms: ["female"],
        label: "Female",
        dimension_label: "Vocals",
        accept: "replace",
      },
    });
    const single = tagProposalFromFact(singleReplace, "r13.0", ["male"], vocalsDim);
    expect(single?.proposedAdds).toEqual(["female"]);
    expect(single?.proposedRemoves).toEqual(["male"]);
    expect(single?.proposedResult).toEqual(["female"]);
  });

  it("indexes all proposal kinds for a track, picking newest per field", () => {
    const facts: WaitingFact[] = [
      fact({ fact: 1, track: "1", field: "title", before: "Old Title", after: "Older Proposal" }),
      fact({ fact: 2, track: "1", field: "title", before: "Old Title", after: "Newer Proposal" }),
      fact({ fact: 3, track: "1", field: "artist", before: "Old Artist", after: "New Artist" }),
      fact({ fact: 4, track: "1", field: "genre_field", before: "House", after: "Deep House" }),
      fact({ fact: 5, track: "1", field: "energy", before: 2, after: 4 }),
      fact({ fact: 6, track: "1", field: "prep_colour", before: null, after: { id: 5, colour: "Green", label: "Clean" } }),
      fact({ fact: 7, track: "1", field: "first_beat", before: { time_ms: 1840, grid_bar: 1, grid_beat: 4 }, after: { time_ms: 1840, shift_beats: 3 } }),
      fact({
        fact: 8,
        track: "1",
        field: "tag",
        after: { dimension: "setting", terms: ["warm-up"], label: "Warm-up", dimension_label: "Situation", accept: "add", adds: ["warm-up"] },
      }),
    ];
    const tokens = { 1: "r1", 2: "r2", 3: "r3", 4: "r4", 5: "r5", 6: "r6", 7: "r7", 8: "r8" };
    const indexed = indexTrackProposals(facts, tokens, saved, [situationDim, vocalsDim]);
    expect(indexed.title?.fact.fact).toBe(2);
    expect(indexed.artist?.fact.fact).toBe(3);
    expect(indexed.genre_field?.fact.fact).toBe(4);
    expect(indexed.energy?.fact.fact).toBe(5);
    expect(indexed.prep_colour?.fact.fact).toBe(6);
    expect(indexed.first_beat?.fact.fact).toBe(7);
    expect(indexed.tags.get("setting")?.fact.fact).toBe(8);
  });
});

describe("Step 3 save rules (accept unchanged, reject+write changed, reject cleared/dismissed, multi-term tags)", () => {
  const allFacts: WaitingFact[] = [
    fact({ fact: 101, track: "1", field: "title", before: "Old Title", after: "Proposed Title" }),
    fact({ fact: 102, track: "1", field: "artist", before: "Old Artist", after: "Proposed Artist" }),
    fact({ fact: 103, track: "1", field: "genre_field", before: "House", after: "Deep House" }),
    fact({ fact: 104, track: "1", field: "energy", before: 2, after: 4 }),
    fact({ fact: 105, track: "1", field: "prep_colour", before: null, after: { id: 5, colour: "Green", label: "Clean" } }),
    fact({
      fact: 106,
      track: "1",
      field: "tag",
      before: { dimension: "setting", terms: ["peak"], label: "Peak", dimension_label: "Situation" },
      after: {
        dimension: "setting",
        terms: ["warm-up", "opener"],
        label: "Warm-up, Opener",
        dimension_label: "Situation",
        accept: "add",
        adds: ["warm-up", "opener"],
      },
    }),
    fact({
      fact: 107,
      track: "1",
      field: "first_beat",
      before: { time_ms: 1840, grid_bar: 1, grid_beat: 4 },
      after: { time_ms: 1840, shift_beats: 3, adds_memory_cue: true },
    }),
  ];
  const tokens: Record<number, string> = {
    101: "t101", 102: "t102", 103: "t103", 104: "t104", 105: "t105", 106: "t106", 107: "t107",
  };
  const indexed = indexTrackProposals(allFacts, tokens, saved, [situationDim]);

  it("rule 1: proposed values left untouched are all ACCEPTED with their row tokens and no hand writes", () => {
    const plan = buildTrackSavePlan(indexed, saved, new Map());
    expect(plan.accepts).toEqual([
      { fact: 101, token: "t101" },
      { fact: 102, token: "t102" },
      { fact: 103, token: "t103" },
      { fact: 104, token: "t104" },
      { fact: 105, token: "t105" },
      { fact: 106, token: "t106" },
      { fact: 107, token: "t107" },
    ]);
    expect(plan.rejects).toEqual([]);
    expect(plan.writes).toEqual([]);
  });

  it("rule 2: proposed values the DJ changed are REJECTED and the DJ's own value is written", () => {
    const drafts: ProposalDraftMap = new Map([
      ["title", { factId: 101, token: "t101", status: "edited", value: "My Own Title" }],
      ["genre_field", { factId: 103, token: "t103", status: "edited", value: "Tech House" }],
      ["energy", { factId: 104, token: "t104", status: "edited", value: 5 }],
      ["prep_colour", { factId: 105, token: "t105", status: "edited", value: 3 }],
    ]);
    const plan = buildTrackSavePlan(indexed, saved, drafts);
    expect(plan.accepts).toEqual([
      { fact: 102, token: "t102" },
      { fact: 106, token: "t106" },
      { fact: 107, token: "t107" },
    ]);
    expect(plan.rejects).toEqual([101, 103, 104, 105]);
    expect(plan.writes).toEqual([
      { kind: "field", field: "title", value: "My Own Title" },
      { kind: "field", field: "genre", value: "Tech House" },
      { kind: "energy", level: 5 },
      { kind: "prep_colour", colourId: 3 },
    ]);
  });

  it("rule 3: cleared or dismissed proposals (or values edited back to saved) are REJECTED and write nothing", () => {
    const drafts: ProposalDraftMap = new Map([
      ["title", { factId: 101, token: "t101", status: "dismissed", value: "Old Title" }],
      ["artist", { factId: 102, token: "t102", status: "edited", value: "Old Artist" }],
      ["energy", { factId: 104, token: "t104", status: "edited", value: 2 }],
      ["prep_colour", { factId: 105, token: "t105", status: "dismissed", value: null }],
      ["first_beat", { factId: 107, token: "t107", status: "dismissed", value: false }],
    ]);
    const plan = buildTrackSavePlan(indexed, saved, drafts);
    expect(plan.accepts).toEqual([
      { fact: 103, token: "t103" },
      { fact: 106, token: "t106" },
    ]);
    expect(plan.rejects).toEqual([101, 102, 104, 105, 107]);
    expect(plan.writes).toEqual([]);
  });

  it("rule 4: multi-term tag proposal where DJ keeps one term and drops another REJECTS the Fact and writes the DJ's tags", () => {
    const tagProposal = indexed.tags.get("setting")!;
    // Toggle off "opener" (one of the two proposed additions), keeping "warm-up" + saved "peak".
    const draft = toggleProposedTag(situationDim, saved.tagsByDimension.setting!, tagProposal, undefined, "opener");
    expect(draft?.status).toBe("edited");
    expect(draft?.value).toEqual(["warm-up", "peak"]);

    const plan = buildFieldPlan(indexed, saved, "tag:setting", new Map([["tag:setting", draft!]]));
    expect(plan.accepts).toEqual([]);
    expect(plan.rejects).toEqual([106]);
    expect(plan.writes).toEqual([{ kind: "tags", dimension: "setting", terms: ["warm-up", "peak"] }]);

    // Toggle off "warm-up" as well -> back to saved ["peak"] -> dismissed (reject only, no tag write!).
    const draft2 = toggleProposedTag(situationDim, saved.tagsByDimension.setting!, tagProposal, draft ?? undefined, "warm-up");
    expect(draft2?.status).toBe("dismissed");
    const plan2 = buildFieldPlan(indexed, saved, "tag:setting", new Map([["tag:setting", draft2!]]));
    expect(plan2.accepts).toEqual([]);
    expect(plan2.rejects).toEqual([106]);
    expect(plan2.writes).toEqual([]);
  });

  it("proposed tag removal kept by the DJ reverts to saved (reject only) or edits when combined with an addition", () => {
    const deltaFact = fact({
      fact: 201,
      track: "1",
      field: "tag",
      before: { dimension: "setting", terms: ["peak"], label: "Peak", dimension_label: "Situation" },
      after: {
        dimension: "setting",
        terms: ["warm-up"],
        label: "Warm-up",
        dimension_label: "Situation",
        accept: "replace",
        adds: ["warm-up"],
        removes: ["peak"],
        proposed_add: ["warm-up"],
        proposed_remove: ["peak"],
      },
    });
    const idx = indexTrackProposals([deltaFact], { 201: "t201" }, saved, [situationDim]);
    const prop = idx.tags.get("setting")!;
    // DJ clicks "peak" (which is proposed for removal) to keep it alongside proposed "warm-up":
    const kept = toggleProposedTag(situationDim, ["peak"], prop, undefined, "peak");
    expect(kept?.status).toBe("edited");
    expect(kept?.value).toEqual(["warm-up", "peak"]);

    const plan = buildFieldPlan(idx, saved, "tag:setting", new Map([["tag:setting", kept!]]));
    expect(plan.accepts).toEqual([]);
    expect(plan.rejects).toEqual([201]);
    expect(plan.writes).toEqual([{ kind: "tags", dimension: "setting", terms: ["warm-up", "peak"] }]);
  });

  it("editing back to the exact proposed value restores untouched proposed state", () => {
    expect(classifyDraftValue("Proposed Title", "Proposed Title", "Old Title")).toBe("proposed");
    expect(classifyDraftValue("Old Title", "Proposed Title", "Old Title")).toBe("dismissed");
    expect(classifyDraftValue("Custom Title", "Proposed Title", "Old Title")).toBe("edited");
  });
});

describe("Step 4 live reconciliation (never overwrite edited values under the DJ's hands)", () => {
  it("keeps the DJ's draft intact and flags newerArrival when a proposal changes live", () => {
    const oldFacts = [fact({ fact: 101, track: "1", field: "title", before: "Old", after: "Proposal A" })];
    const newFacts = [fact({ fact: 101, track: "1", field: "title", before: "Old", after: "Proposal B" })];
    const oldIndexed = indexTrackProposals(oldFacts, { 101: "r101.0" }, saved, []);
    const newIndexed = indexTrackProposals(newFacts, { 101: "r101.1" }, saved, []);

    const drafts: ProposalDraftMap = new Map([
      ["title", { factId: 101, token: "r101.0", status: "edited", value: "Halfway Typed" }],
    ]);
    const next = reconcileDrafts(drafts, oldIndexed, newIndexed);
    const titleDraft = next.get("title");
    expect(titleDraft?.value).toBe("Halfway Typed");
    expect(titleDraft?.status).toBe("edited");
    expect(titleDraft?.newerArrival?.fact.after).toBe("Proposal B");
    expect(titleDraft?.newerArrival?.token).toBe("r101.1");
  });

  it("drops a draft cleanly when its proposal disappears from the waiting queue", () => {
    const oldFacts = [fact({ fact: 101, track: "1", field: "energy", before: 2, after: 4 })];
    const oldIndexed = indexTrackProposals(oldFacts, { 101: "r101.0" }, saved, []);
    const emptyIndexed = indexTrackProposals([], {}, saved, []);
    const drafts: ProposalDraftMap = new Map([
      ["energy", { factId: 101, token: "r101.0", status: "edited", value: 5 }],
    ]);
    const next = reconcileDrafts(drafts, oldIndexed, emptyIndexed);
    expect(next.size).toBe(0);
  });
});
