import { describe, expect, it } from "vitest";
import {
  defaultSetViewColumns, dropTarget, normalizeSetViewColumns, setViewGridTemplate,
  shownSetViewColumns, toggleSetViewColumn,
} from "./setViewColumns";

describe("Set view columns", () => {
  it("shows artist, BPM, key and Energy by default, artist in a column of its own", () => {
    expect(shownSetViewColumns(defaultSetViewColumns()).map(c => c.key)).toEqual(["artist", "bpm", "key", "energy"]);
  });

  it("keeps the catalogue's order whatever order columns were turned on in", () => {
    let prefs = toggleSetViewColumn(defaultSetViewColumns(), "genre");
    prefs = toggleSetViewColumn(prefs, "time");
    expect(shownSetViewColumns(prefs).map(c => c.key)).toEqual(["artist", "bpm", "key", "energy", "time", "genre"]);
    expect(shownSetViewColumns(toggleSetViewColumn(prefs, "artist")).map(c => c.key)).not.toContain("artist");
  });

  it("drops what it does not know and bounds a stored width", () => {
    const prefs = normalizeSetViewColumns({ shown: ["bpm", "nonsense", "bpm"], widths: { bpm: 5, artist: 9000, other: 10 } });
    expect(prefs.shown).toEqual(["bpm"]);
    expect(prefs.widths).toEqual({ bpm: 32, artist: 600 });
    expect(normalizeSetViewColumns("x")).toEqual(defaultSetViewColumns());
  });

  it("builds the grid with the clock widened for wall-clock times", () => {
    const columns = shownSetViewColumns({ shown: ["bpm"], widths: { bpm: 70 } });
    expect(setViewGridTemplate(columns, false)).toBe("52px 26px minmax(140px, 1fr) 70px 40px 28px");
    expect(setViewGridTemplate(columns, true).startsWith("64px ")).toBe(true);
  });
});

describe("where a dragged row lands", () => {
  it("lands in the gap the pointer is nearest", () => {
    expect(dropTarget(0, 3, false)).toBe(2);
    expect(dropTarget(0, 3, true)).toBe(3);
    expect(dropTarget(4, 1, false)).toBe(1);
    expect(dropTarget(4, 1, true)).toBe(2);
  });

  it("is nothing when the row would stay where it is", () => {
    expect(dropTarget(2, 2, false)).toBeNull();
    expect(dropTarget(2, 2, true)).toBeNull();
    expect(dropTarget(2, 1, true)).toBeNull();
    expect(dropTarget(2, 3, false)).toBeNull();
  });
});
