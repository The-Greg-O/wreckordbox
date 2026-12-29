/** @vitest-environment jsdom */
import { act } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import type { RowDto } from "@/ipc/types";
import { emptyBoard, type ShownRow, type WaitingFact } from "@/lib/reviewQueue";
import { cardLines, ReviewCards } from "./ReviewCards";

vi.mock("@/ipc/client", () => ({
  getBackend: () => Promise.resolve({
    intakeTagPanel: () => Promise.resolve(null),
  }),
}));

vi.mock("@/store/usePreferences", () => ({
  usePreferences: () => ({
    view: { keyDisplay: "alphanumeric" as const },
  }),
}));

function makeDeck(overrides: Partial<RowDto> = {}): RowDto {
  return {
    id: "10001",
    title: "Night Signal",
    artist: "Kessler",
    album: "Horizon EP",
    genre: "Rock",
    label: "Northside",
    comment: "",
    key: "8A",
    bpmX100: 12400,
    durationSec: 372,
    rating: 2,
    colorId: 0,
    year: 2025,
    playCount: 0,
    analysed: true,
    missing: false,
    hasArtwork: false,
    location: "/music/night-signal.flac",
    ...overrides,
  } as RowDto;
}

function makeRow(fact: Partial<WaitingFact> & Pick<WaitingFact, "fact" | "field" | "before" | "after">): ShownRow {
  return {
    ghost: null,
    fact: {
      track: "10001",
      title: "Night Signal",
      source: { kind: "agent", name: "tagger" },
      confidence: 0.84,
      reason: "waits_for_dj",
      threshold: undefined,
      ...fact,
    },
  };
}

describe("ReviewCards cardLines", () => {
  it("keeps the base Genre line from RowDto.genre and highlights a genre_field proposal with its reason on both sides", () => {
    const deck = makeDeck({ genre: "Rock" });
    const why = "Original release was Rock, but this remix plays as Indie Dance";
    const row = makeRow({
      fact: 10,
      field: "genre_field",
      before: "Rock",
      after: "Indie Dance",
      factReason: why,
    });

    const { now, proposed } = cardLines(deck, deck.title, [row], "alphanumeric", null);
    expect(now.map((line) => line.key)).toEqual(proposed.map((line) => line.key));

    expect(now.some(line => line.key === "label")).toBe(false);
    expect(renderToStaticMarkup(<>{now.find(line => line.key === "album")?.value}</>)).toContain(deck.label);
    const nowGenre = now.find((line) => line.key === "genre_field");
    const proposedGenre = proposed.find((line) => line.key === "genre_field");
    expect(nowGenre).toMatchObject({ label: "Genre", changed: true, reason: why });
    expect(proposedGenre).toMatchObject({ label: "Genre", changed: true, reason: why });
    expect(renderToStaticMarkup(<>{nowGenre?.value}</>)).toContain("Rock");
    expect(renderToStaticMarkup(<>{proposedGenre?.value}</>)).toContain("Indie Dance");
  });

  it("shows a held label with the two spellings, source, confidence and lookup reason", () => {
    const deck = makeDeck({ label: "Cloud Loom" });
    const why = "held by lookup check: the candidate gives no duration";
    const row = makeRow({
      fact: 11, field: "label", before: deck.label, after: "Cloudloom",
      confidence: 0.4, source: { kind: "web", name: "https://catalogue.example/release/1" }, factReason: why,
    });
    const another = makeRow({ fact: 12, field: "label", before: deck.label, after: "Cloud Loom Records" });
    const { now, proposed } = cardLines(deck, deck.title, [another, row], "alphanumeric", null);
    expect(now.find(line => line.key === "label")).toMatchObject({ label: "Label", value: "Cloud Loom", changed: true });
    expect(proposed.filter(line => line.label === "Label").map(line => line.value)).toEqual(["Cloud Loom Records", "Cloudloom"]);
    expect(proposed.find(line => line.row === row)).toMatchObject({ label: "Label", value: "Cloudloom", reason: why, row });
  });

  it.each(["title", "artist", "genre_field", "label"])("lists all %s spellings surest then newest", (field) => {
    const deck = makeDeck();
    const rows = [0.4, 0.9, 0.9].map((confidence, i) =>
      makeRow({ fact: i + 1, field, before: "", after: String(i), confidence }));
    const { proposed } = cardLines(deck, deck.title, rows, "alphanumeric", null);
    expect(proposed.filter(line => line.row).map(line => line.row?.fact.fact)).toEqual([3, 2, 1]);
  });

  it("draws tag removal with removed chip struck on Now and absent with a removes note on Proposed", () => {
    const deck = makeDeck();
    const row = makeRow({
      fact: 20,
      field: "tag",
      before: { dimension: "genre", terms: ["prog", "deep"], label: "Progressive, Deep", dimension_label: "Sub-genre" },
      after: {
        dimension: "genre",
        terms: ["deep"],
        label: "Deep",
        dimension_label: "Sub-genre",
        accept: "remove",
        adds: [],
        adds_label: "",
        removes: ["prog"],
        removes_label: "Progressive",
        proposed_add: [],
        proposed_remove: ["prog"],
      },
      factReason: "Too mellow for Progressive",
    });

    const { now, proposed } = cardLines(deck, deck.title, [row], "alphanumeric", null);
    const nowTag = now.find((line) => line.key === "dim:genre");
    const proposedTag = proposed.find((line) => line.key === "dim:genre");
    expect(nowTag?.reason).toBe("Too mellow for Progressive");
    expect(proposedTag?.reason).toBe("Too mellow for Progressive");

    const nowHtml = renderToStaticMarkup(<>{nowTag?.value}</>);
    const proposedHtml = renderToStaticMarkup(<>{proposedTag?.value}</>);
    expect(nowHtml).toContain('data-how="removed">Progressive</span>');
    expect(nowHtml).toContain(">Deep</span>");
    expect(proposedHtml).toContain(">Deep</span>");
    expect(proposedHtml).not.toContain(">Progressive<");
    expect(proposedHtml).toContain("removes Progressive");
  });

  it("draws tag replacement with removed struck on Now, added marked and removed noted on Proposed", () => {
    const deck = makeDeck();
    const row = makeRow({
      fact: 21,
      field: "tag",
      before: { dimension: "genre", terms: ["prog", "deep"], label: "Progressive, Deep", dimension_label: "Sub-genre" },
      after: {
        dimension: "genre",
        terms: ["deep", "downtempo"],
        label: "Deep, Downtempo",
        dimension_label: "Sub-genre",
        accept: "replace",
        adds: ["downtempo"],
        adds_label: "Downtempo",
        removes: ["prog"],
        removes_label: "Progressive",
        proposed_add: ["downtempo"],
        proposed_remove: ["prog"],
      },
    });

    const { now, proposed } = cardLines(deck, deck.title, [row], "alphanumeric", null);
    const nowHtml = renderToStaticMarkup(<>{now.find((line) => line.key === "dim:genre")?.value}</>);
    const proposedHtml = renderToStaticMarkup(<>{proposed.find((line) => line.key === "dim:genre")?.value}</>);

    expect(nowHtml).toContain('data-how="removed">Progressive</span>');
    expect(nowHtml).toContain(">Deep</span>");
    expect(proposedHtml).toContain('data-how="added">+ Downtempo</span>');
    expect(proposedHtml).toContain(">Deep</span>");
    expect(proposedHtml).not.toContain(">Progressive<");
    expect(proposedHtml).toContain("removes Progressive");
  });

  it("shows none plus removes note when removing the last tag of a dimension", () => {
    const deck = makeDeck();
    const row = makeRow({
      fact: 22,
      field: "tag",
      before: { dimension: "situation", terms: ["peak"], label: "Peak", dimension_label: "Situation" },
      after: {
        dimension: "situation",
        terms: [],
        label: "",
        dimension_label: "Situation",
        accept: "remove",
        adds: [],
        adds_label: "",
        removes: ["peak"],
        removes_label: "Peak",
        proposed_add: [],
        proposed_remove: ["peak"],
      },
    });

    const { now, proposed } = cardLines(deck, deck.title, [row], "alphanumeric", null);
    const nowHtml = renderToStaticMarkup(<>{now.find((line) => line.key === "dim:situation")?.value}</>);
    const proposedHtml = renderToStaticMarkup(<>{proposed.find((line) => line.key === "dim:situation")?.value}</>);

    expect(nowHtml).toContain('data-how="removed">Peak</span>');
    expect(proposedHtml).toContain(">none</span>");
    expect(proposedHtml).toContain("removes Peak");
  });

  it("renders the proposer reason visibly on Proposed and as an aria-hidden spacer on Now so both cards stay level", async () => {
    globalThis.IS_REACT_ACT_ENVIRONMENT = true;
    if (typeof globalThis.CSS === "undefined") {
      Object.defineProperty(globalThis, "CSS", { configurable: true, value: { escape: (s: string) => s } });
    }
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    const deck = makeDeck({ genre: "Rock" });
    const why = "Original release was Rock, but this remix plays as Indie Dance";
    const row = makeRow({
      fact: 30,
      field: "genre_field",
      before: "Rock",
      after: "Indie Dance",
      factReason: why,
    });
    try {
      await act(async () => {
        root.render(
          <ReviewCards
            rows={[row]}
            deckOf={() => deck}
            board={emptyBoard()}
            busy={false}
            protectedLibrary={false}
            loadedTrackId={null}
            canListen={() => false}
            onListen={() => {}}
            onDecide={() => {}}
            undo={null}
            onUndo={() => {}}
            once={(fn) => () => fn()}
          />,
        );
        await Promise.resolve();
      });
      const nowCard = host.querySelector('[data-testid="review-card-now"]')!;
      const proposedCard = host.querySelector('[data-testid="review-card-proposed"]')!;
      const visibleReason = proposedCard.querySelector('[data-field="genre_field"] [data-part="reason"]');
      const spacerReason = nowCard.querySelector('[data-field="genre_field"] p[aria-hidden="true"]');
      expect(visibleReason?.textContent).toBe(why);
      expect(spacerReason?.textContent).toBe(why);
      expect(nowCard.querySelectorAll("dt").length).toBe(proposedCard.querySelectorAll("dt").length);
    } finally {
      act(() => root.unmount());
      host.remove();
    }
  });
});
