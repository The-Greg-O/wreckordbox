import { describe, expect, it } from "vitest";

import { gridWithBarAt } from "./proposedGrid";

const grid = () => ({
  times: Uint32Array.from([445, 893, 1341, 1788, 2236]),
  numbers: Uint8Array.from([2, 3, 4, 1, 2]),
  tempos: Uint16Array.from([13400, 13400, 13400, 13400, 13400]),
});

describe("gridWithBarAt", () => {
  it("renumbers the bars and leaves the beats where they are when the time is on a beat", () => {
    const shown = gridWithBarAt(grid(), 893);
    expect(Array.from(shown.times)).toEqual([445, 893, 1341, 1788, 2236]);
    expect(Array.from(shown.numbers)).toEqual([4, 1, 2, 3, 4]);
  });

  it("slides the grid so its nearest beat sits on a time that is not on a beat", () => {
    const shown = gridWithBarAt(grid(), 0);
    expect(Array.from(shown.times)).toEqual([0, 448, 896, 1343, 1791]);
    expect(Array.from(shown.numbers)).toEqual([1, 2, 3, 4, 1]);
  });

  it("drops beats a slide would put before the start", () => {
    const shown = gridWithBarAt(grid(), 600);
    expect(Array.from(shown.times)).toEqual([600, 1048, 1496, 1943, 2391]);
    const early = gridWithBarAt({ ...grid(), times: Uint32Array.from([100, 893, 1341, 1788, 2236]) }, 500);
    expect(Array.from(early.times)).toEqual([500, 948, 1395, 1843]);
    expect(Array.from(early.numbers)).toEqual([1, 2, 3, 4]);
  });
});
