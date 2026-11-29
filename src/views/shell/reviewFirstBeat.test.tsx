/** @vitest-environment jsdom */
/* eslint-disable @typescript-eslint/require-await -- Async act flushes effects and their promise continuations. */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { RowDto } from "@/ipc/types";
import { bulkAcceptable, emptyBoard, type ShownRow, type WaitingFact } from "@/lib/reviewQueue";
import { ReviewCards } from "./ReviewCards";
import {
  firstBeatAfterText,
  firstBeatBeforeText,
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

  it("formats Now bar position and Proposed text with flags", () => {
    expect(firstBeatBeforeText({ time_ms: 1840, grid_bar: 1, grid_beat: 4 })).toBe("beat 4 of bar 1 at 0:01.84");
    expect(firstBeatAfterText({ time_ms: 1840, shift_beats: 3, flags: [] })).toBe("bar 1 starts here");
    expect(firstBeatFlags({ flags: ["possible_count_in", "tempo_drift"] })).toEqual([
      "possible count-in",
      "tempo drift",
    ]);
    expect(firstBeatAfterText({ time_ms: 1840, shift_beats: 3, flags: ["possible_count_in"] }))
      .toBe("bar 1 starts here (possible count-in)");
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

  it("renders Now bar position, Proposed text with quiet flags, and Show control", async () => {
    const fact = makeFact({
      after: { time_ms: 1840, shift_beats: 3, flags: ["possible_count_in"], grid_hash: "bg1:abc" },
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
    expect(proposedCard?.textContent).toContain("bar 1 starts here");
    expect(proposedCard?.querySelector('[data-testid="review-first-beat-flags"]')?.textContent)
      .toContain("possible count-in");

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

  it("omits quiet flags element when there are no uncertainty flags", async () => {
    const rows: ShownRow[] = [{ fact: makeFact(), ghost: null }];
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
    expect(proposedCard?.querySelector('[data-testid="review-first-beat-flags"]')).toBeNull();
  });
});
