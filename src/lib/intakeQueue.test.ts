import { describe, expect, it } from "vitest";

import type { RowDto } from "@/ipc/types";
import { fromServicePage, INTAKE_RULE, needsLine, needsWords, queuePosition, type QueuedTrack } from "./intakeQueue";

const track = (over: Partial<QueuedTrack> = {}): QueuedTrack => ({
  id: "1", title: "T", artist: "A", bpm: 124, key: "8A",
  needs: [], emptyDimensions: [], grid: "confirmed", suggestions: [],
  ...over,
});

describe("needsLine", () => {
  it("names every missing thing, each empty tag dimension by name, in the service's order", () => {
    expect(needsLine(track({ needs: ["title", "energy", "tags", "hot_cues"], emptyDimensions: [{ id: "1", name: "Mood" }, { id: "2", name: "Situation" }] })))
      .toBe("needs proposed title · Energy · Mood · Situation · cues");
  });

  it("names the one empty dimension rather than saying tags, and says what the grid needs", () => {
    expect(needsLine(track({ needs: ["tags", "grid"], grid: "not_confirmed", emptyDimensions: [{ id: "3", name: "Situation" }] })))
      .toBe("needs Situation · grid check");
    expect(needsLine(track({ needs: ["grid"], grid: "not_analysed" }))).toBe("needs analysis");
  });

  it("says tags only when the service did not say which dimensions are empty", () => {
    expect(needsLine(track({ needs: ["tags"] }))).toBe("needs tags");
  });

  it("says everything on a queue row when Energy, tags, cues and grid are all missing", () => {
    expect(needsLine(track({ needs: ["energy", "tags", "hot_cues", "grid"] }))).toBe("needs everything");
    expect(needsLine(track({ needs: ["title", "energy", "tags", "hot_cues", "grid"] }))).toBe("needs everything");
  });

  it("names each one beside Mark done, even when everything is missing", () => {
    const all = track({ needs: ["energy", "tags", "hot_cues", "grid"], grid: "not_confirmed", emptyDimensions: [{ id: "1", name: "Mood" }, { id: "2", name: "Sound" }] });
    expect(needsLine(all, true)).toBe("needs Energy · Mood · Sound · cues · grid check");
    expect(needsWords(all)).toEqual(["Energy", "Mood", "Sound", "cues", "grid check"]);
  });

  it("says nothing is missing when nothing is", () => {
    expect(needsLine(track())).toBe("nothing missing");
    expect(needsLine(track(), true)).toBe("nothing missing");
  });

  it("passes over a need it does not know, so a new one cannot break the list", () => {
    expect(needsLine(track({ needs: ["energy", "stems"] }))).toBe("needs Energy");
  });

  it("states the rule in one line", () => {
    expect(INTAKE_RULE).toMatch(/Energy.*tag in each.*hot cue.*checked grid/);
    expect(INTAKE_RULE).not.toMatch(/schema/i);
  });
});

describe("queuePosition", () => {
  it("reads as the design's 2 of 23", () => {
    expect(queuePosition(1, 23)).toBe("2 of 23");
    expect(queuePosition(-1, 23)).toBe("23");
    expect(queuePosition(0, 0)).toBe("0");
  });
});

describe("fromServicePage", () => {
  const row = { id: "10", title: "Row title" } as RowDto;

  it("lifts the service's queue into the view's terms, with each track's row", () => {
    const page = fromServicePage({
      queue: {
        tracks: [{
          id: "10", title: "Row title", artist: "Who", bpm: 125.5, key: "7A", energy: null,
          needs: ["energy", "tags"], empty_dimensions: [{ id: "3", name: "Situation", kind: "mytag_category" }],
          grid: "not_confirmed",
          suggestions: [{ field: "title", fact_id: 4, value: "Better", source: { kind: "agent", name: "tagger" }, confidence: 0.9, token: "abc", before: "Row title" }],
        }],
        total: 61, offset: 0, limit: 50, next_offset: 50, prep_colour: null, suggestions_unavailable: "the Sidecar is busy",
      },
      rows: [row],
      unavailable: null,
    });

    expect(page.total).toBe(61);
    expect(page.nextOffset).toBe(50);
    expect(page.rows).toEqual([row]);
    expect(page.unavailable).toBeNull();
    expect(page.suggestionsUnavailable).toBe("the Sidecar is busy");
    expect(page.tracks[0]).toEqual({
      id: "10", title: "Row title", artist: "Who", bpm: 125.5, key: "7A",
      needs: ["energy", "tags"], emptyDimensions: [{ id: "3", name: "Situation" }], grid: "not_confirmed",
      // The row Review lists, with the token an accept of it carries (wbx-66).
      suggestions: [{ field: "title", value: "Better", source: "tagger", confidence: 0.9, fact: 4, token: "abc", before: "Row title" }],
    });
  });

  it("keeps a proposed tag's terms, which a title suggestion does not carry", () => {
    const page = fromServicePage({
      queue: {
        tracks: [{
          id: "10", title: "Row title", artist: "Who", bpm: null, key: "",
          needs: ["tags"], empty_dimensions: [], grid: "not_confirmed",
          suggestions: [{
            field: "situation", fact_id: 8, value: "Peak", terms: ["peak"],
            source: { kind: "agent", name: "tagger" }, confidence: 0.84, token: "row", before: "",
          }],
        }],
        total: 1, offset: 0, next_offset: null,
      },
      rows: [row],
      unavailable: null,
    });
    expect(page.tracks[0]?.suggestions).toEqual([{
      field: "situation", value: "Peak", source: "tagger", confidence: 0.84,
      fact: 8, token: "row", before: "", terms: ["peak"],
    }]);
  });

  it("keeps why a queue cannot be listed", () => {
    const page = fromServicePage({ queue: null, rows: [], unavailable: { code: "problem_colour_not_found", message: "No colour is named Problem." } });
    expect(page.tracks).toEqual([]);
    expect(page.total).toBe(0);
    expect(page.unavailable).toBe("No colour is named Problem.");
  });
});
