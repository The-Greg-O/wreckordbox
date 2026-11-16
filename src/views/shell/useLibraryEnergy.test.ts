import { describe, expect, it } from "vitest";

import { listHoldsKeys } from "./useLibraryEnergy";

const inList = { tagName: "DIV", closest: (selector: string) => (selector.includes("list") ? {} : null) };
const inPlayer = { tagName: "DIV", closest: () => null };

describe("listHoldsKeys", () => {
  it("is true with the focus inside the track list, wherever the last press was", () => {
    expect(listHoldsKeys(inList, false)).toBe(true);
  });
  it("with the focus on the page, follows the last press: a row yes, the player or drawer no", () => {
    expect(listHoldsKeys({ tagName: "BODY" }, true)).toBe(true);
    expect(listHoldsKeys({ tagName: "BODY" }, false)).toBe(false);
    expect(listHoldsKeys(null, false)).toBe(false);
  });
  it("is false with the focus in the player, even after a press in the list", () => {
    expect(listHoldsKeys(inPlayer, true)).toBe(false);
  });
});
