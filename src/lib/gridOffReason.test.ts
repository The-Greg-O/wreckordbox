import { describe, expect, it } from "vitest";

import { gridOffReason, type GridOffState } from "./gridOffReason";

const editable: GridOffState = {
  hasTrack: true, canLoadSelected: false, idle: false, missing: false, analysing: false, analysed: true, canAnalyse: true,
  gridRead: true, hasGrid: true, readOnly: false, protection: false, canOpenProtection: true, locked: false,
};
const off = (patch: Partial<GridOffState>) => gridOffReason({ ...editable, ...patch });

describe("gridOffReason", () => {
  it("says nothing while the grid can be edited", () => {
    expect(gridOffReason(editable)).toBeNull();
  });

  it("explains a locked grid and a grid being read in the tooltips alone: a note would wrap the row", () => {
    expect(off({ locked: true })).toEqual({ text: "Grid is checked and locked: press Unlock to edit it", action: null, actionLabel: null, quiet: true });
    expect(off({ gridRead: false })?.quiet).toBe(true);
    expect(off({ hasGrid: false })?.quiet).toBe(false);
  });

  it("names Library Protection and where to turn it off, ahead of the lock", () => {
    expect(off({ readOnly: true, protection: true, locked: true })).toEqual({
      text: "Library Protection is on", action: "protection", actionLabel: "Turn off in Preferences", quiet: false,
    });
    expect(off({ readOnly: true, protection: true, canOpenProtection: false })?.text).toContain("turn it off in Preferences");
  });

  it("says rekordbox is running when that is what refuses edits", () => {
    expect(off({ readOnly: true })).toEqual({ text: "rekordbox is running: quit it to edit the grid", action: null, actionLabel: null, quiet: false });
  });

  it("offers to load the selected track when nothing is loaded", () => {
    expect(off({ hasTrack: false, canLoadSelected: true })?.action).toBe("load");
    expect(off({ hasTrack: false })?.action).toBeNull();
  });

  it("says a missing file, a running analysis, a track not analysed and a grid still being read", () => {
    expect(off({ missing: true })?.text).toMatch(/audio file is missing/);
    expect(off({ analysing: true, analysed: false })?.text).toMatch(/Analysis is running/);
    expect(off({ analysed: false, hasGrid: false })).toMatchObject({ action: "analyse", actionLabel: "Analyse now" });
    expect(off({ gridRead: false })?.text).toMatch(/^Reading/);
    expect(off({ hasGrid: false })?.text).toBe("This track has no beat grid");
    expect(off({ idle: true })?.text).toMatch(/not loaded this track's audio/);
  });

  it("every reason is one short sentence", () => {
    const states: Partial<GridOffState>[] = [
      { hasTrack: false }, { missing: true }, { idle: true }, { analysing: true }, { analysed: false }, { gridRead: false },
      { hasGrid: false }, { readOnly: true }, { readOnly: true, protection: true }, { locked: true },
    ];
    for (const state of states) expect(off(state)!.text.length).toBeLessThanOrEqual(80);
  });
});
