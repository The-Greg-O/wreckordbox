/** @vitest-environment jsdom */
/* eslint-disable @typescript-eslint/require-await -- Async act flushes effects and their promise continuations. */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { RowDto } from "@/ipc/types";
import { bulkAcceptable, emptyBoard, outcomeOf, type ShownRow, type WaitingFact } from "@/lib/reviewQueue";
import { ReviewCards } from "./ReviewCards";
import {
  firstBeatAfterText,
  firstBeatBeforeText,
  firstBeatCueActionText,
  firstBeatEarlierCueNotice,
  firstBeatEvidenceText,
  firstBeatFlags,
  formatFirstBeatTime,
} from "./reviewFirstBeat";

vi.mock("@/ipc/client", () => ({
  getBackend: async () => ({
    intakeTagPanel: async () => null,
  }),
}));

vi.mock("./TrackArtwork", () => ({
  TrackArtwork: () => null,
}));

const TRACK: RowDto = {
  id: "100001",
  trackNo: 1,
  title: "Synthetic Pulse",
  artist: "Fixture Artist",
  album: "Test EP",
  genre: "House",
  label: "Test Label",
  comment: "",
  bpmX100: 12500,
  key: "8A",
  durationSec: 240,
  rating: 0,
  analysed: 1,
  dateAdded: "2026-11-28",
  releaseDate: "2026-11-28",
  hotCues: [],
  artworkHue: 210,
  hasArtwork: false,
  missing: false,
};

function makeFact(overrides: Partial<WaitingFact> = {}): WaitingFact {
  return {
    track: TRACK.id,
    title: TRACK.title,
    field: "first_beat",
    before: { time_ms: 1840, grid_bar: 1, grid_beat: 4, grid_hash: "bg1:abc" },
    after: { time_ms: 1840, shift_beats: 3, flags: [], grid_hash: "bg1:abc" },
    fact: 201,
    source: { kind: "agent", name: "first-beat" },
    confidence: 0.91,
    reason: "waits_for_dj",
    threshold: undefined,
    ...overrides,
  };
}

describe("reviewFirstBeat helpers", () => {
  it("formats milliseconds as M:SS.ss", () => {
    expect(formatFirstBeatTime(0)).toBe("0:00.00");
    expect(formatFirstBeatTime(1840)).toBe("0:01.84");
    expect(formatFirstBeatTime(65432)).toBe("1:05.43");
  });

  it("formats Now bar position and Proposed text with phrase evidence, cue action, flags and earlier cue", () => {
    expect(firstBeatBeforeText({ time_ms: 1840, grid_bar: 1, grid_beat: 4 })).toBe("beat 4 of bar 1 at 0:01.84");
    // Legacy Fact without candidate/agreement still renders cleanly
    expect(firstBeatEvidenceText({ time_ms: 1840, shift_beats: 3, flags: [] })).toBe("bar 1 starts here");
    expect(firstBeatAfterText({ time_ms: 1840, shift_beats: 3, flags: [] })).toBe(
      "bar 1 starts here · adds a memory cue here",
    );
    // Phrase-anchored with 3 agreeing landmarks
    expect(
      firstBeatEvidenceText({
        time_ms: 1840,
        shift_beats: 3,
        candidate: "both",
        agreement: "agree",
        agreeing_landmarks: 3,
      }),
    ).toBe("first phrase starts here: 3 landmarks agree");
    // First kick with no phrase evidence
    expect(
      firstBeatEvidenceText({
        time_ms: 1840,
        shift_beats: 3,
        candidate: "first_kick",
        agreement: "no_phrase_evidence",
      }),
    ).toBe("first kick; no phrase evidence");
    expect(firstBeatCueActionText({ adds_memory_cue: true })).toBe("adds a memory cue here");
    expect(firstBeatCueActionText({ adds_memory_cue: false })).toBe("memory cue already here");
    expect(firstBeatEarlierCueNotice({ earlier_memory_cue_ms: 460 })).toBe(
      "an earlier memory cue at 0:00.46 will still be the first: the player would load there",
    );
    expect(firstBeatFlags({ flags: ["possible_count_in", "phrase_overrides_first_kick"] })).toEqual([
      "possible count-in",
      "first phrase starts after first kick",
    ]);
    expect(
      firstBeatAfterText({
        time_ms: 1840,
        shift_beats: 3,
        candidate: "phrase_anchored",
        agreeing_landmarks: 3,
        adds_memory_cue: true,
        flags: ["phrase_overrides_first_kick"],
        earlier_memory_cue_ms: 460,
      }),
    ).toBe(
      "first phrase starts here: 3 landmarks agree · adds a memory cue here (first phrase starts after first kick) — an earlier memory cue at 0:00.46 will still be the first: the player would load there",
    );
  });

  it("carries accept notices through outcomeOf", () => {
    const out = outcomeOf({
      ok: true,
      count: 1,
      decided: [{ fact: 201 }],
      notices: ["an earlier memory cue at 0:00.46 will still be the first: the player would load there"],
    });
    expect(out.kind).toBe("done");
    if (out.kind === "done") {
      expect(out.notices).toEqual([
        "an earlier memory cue at 0:00.46 will still be the first: the player would load there",
      ]);
    }
  });

  it("excludes first_beat from bulkAcceptable", () => {
    const firstBeat = makeFact();
    const energy: WaitingFact = {
      ...makeFact({ fact: 202, field: "energy", before: 0, after: 4 }),
    };
    expect(bulkAcceptable([firstBeat, energy], 0.5)).toEqual([energy.fact]);
  });
});

describe("ReviewCards first_beat line", () => {
  let host: HTMLDivElement;
  let root: Root;

  beforeEach(() => {
    globalThis.IS_REACT_ACT_ENVIRONMENT = true;
    if (typeof globalThis.CSS === "undefined") {
      Object.defineProperty(globalThis, "CSS", {
        configurable: true,
        value: { escape: (value: string) => value },
      });
    }
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
  });

  afterEach(() => {
    act(() => root.unmount());
    host.remove();
  });

  it("renders phrase evidence, memory cue action, earlier-cue notice, quiet flags, and Show control", async () => {
    const fact = makeFact({
      after: {
        time_ms: 1840,
        shift_beats: 3,
        candidate: "phrase_anchored",
        agreement: "disagree",
        agreeing_landmarks: 3,
        phrase_beats: 32,
        adds_memory_cue: true,
        earlier_memory_cue_ms: 460,
        flags: ["phrase_overrides_first_kick"],
        grid_hash: "bg1:abc",
      },
    });
    const rows: ShownRow[] = [{ fact, ghost: null }];
    const onShowFirstBeat = vi.fn();
    const onDecide = vi.fn();

    await act(async () => {
      root.render(
        <ReviewCards
          rows={rows}
          deckOf={(id) => (id === TRACK.id ? TRACK : undefined)}
          board={emptyBoard()}
          busy={false}
          protectedLibrary={false}
          loadedTrackId={null}
          canListen={() => true}
          onListen={() => {}}
          onShowFirstBeat={onShowFirstBeat}
          onDecide={onDecide}
          undo={null}
          onUndo={() => {}}
          once={(run) => () => run()}
        />,
      );
    });

    const nowCard = host.querySelector('[data-testid="review-card-now"]');
    const proposedCard = host.querySelector('[data-testid="review-card-proposed"]');
    expect(nowCard?.textContent).toContain("First beat");
    expect(nowCard?.textContent).toContain("beat 4 of bar 1 at 0:01.84");
    expect(proposedCard?.textContent).toContain("First beat");
    expect(proposedCard?.textContent).toContain("first phrase starts here: 3 landmarks agree");
    expect(proposedCard?.querySelector('[data-testid="review-first-beat-cue-note"]')?.textContent)
      .toContain("adds a memory cue here");
    expect(proposedCard?.querySelector('[data-testid="review-first-beat-flags"]')?.textContent)
      .toContain("first phrase starts after first kick");
    expect(proposedCard?.querySelector('[data-testid="review-first-beat-earlier-cue"]')?.textContent)
      .toContain("an earlier memory cue at 0:00.46 will still be the first: the player would load there");

    const showBtn = proposedCard?.querySelector<HTMLButtonElement>('[data-testid="review-first-beat-show"]');
    expect(showBtn).not.toBeNull();
    act(() => { showBtn?.click(); });
    expect(onShowFirstBeat).toHaveBeenCalledWith(TRACK.id, 1840);

    // Track bar's Accept-all must stay disabled when only first_beat is waiting.
    const acceptAll = host.querySelector<HTMLButtonElement>('[data-testid="review-accept-all"]');
    expect(acceptAll?.disabled).toBe(true);

    // Accepting on the First beat line itself calls onDecide with that single Fact id.
    const lineAccept = proposedCard?.querySelector<HTMLButtonElement>(
      `[data-fact="${fact.fact}"] button[aria-label^="Accept First beat"]`,
    );
    expect(lineAccept).not.toBeNull();
    act(() => { lineAccept?.click(); });
    expect(onDecide).toHaveBeenCalledWith("accept", [fact.fact]);
  });

  it("omits quiet flags and earlier-cue notice when absent, and renders first kick with no phrase evidence", async () => {
    const fact = makeFact({
      after: {
        time_ms: 1840,
        shift_beats: 3,
        candidate: "first_kick",
        agreement: "no_phrase_evidence",
        adds_memory_cue: false,
        flags: [],
        grid_hash: "bg1:abc",
      },
    });
    const rows: ShownRow[] = [{ fact, ghost: null }];
    await act(async () => {
      root.render(
        <ReviewCards
          rows={rows}
          deckOf={(id) => (id === TRACK.id ? TRACK : undefined)}
          board={emptyBoard()}
          busy={false}
          protectedLibrary={false}
          loadedTrackId={null}
          canListen={() => true}
          onListen={() => {}}
          onShowFirstBeat={() => {}}
          onDecide={() => {}}
          undo={null}
          onUndo={() => {}}
          once={(run) => () => run()}
        />,
      );
    });

    const proposedCard = host.querySelector('[data-testid="review-card-proposed"]');
    expect(proposedCard?.textContent).toContain("first kick; no phrase evidence");
    expect(proposedCard?.querySelector('[data-testid="review-first-beat-cue-note"]')?.textContent)
      .toContain("memory cue already here");
    expect(proposedCard?.querySelector('[data-testid="review-first-beat-flags"]')).toBeNull();
    expect(proposedCard?.querySelector('[data-testid="review-first-beat-earlier-cue"]')).toBeNull();
  });
});
