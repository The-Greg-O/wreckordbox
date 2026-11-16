import { describe, expect, it } from "vitest";

import { shownStick, stickNameOf } from "./stickShown";

const a = { path: "/run/media/dj/A" };
const b = { path: "/run/media/dj/B" };

describe("shownStick: the Stick that Eject and Load act on", () => {
  it("is the one selected in the tree, or picked in the view over it", () => {
    expect(shownStick([a, b], null, b.path)).toBe(b);
    expect(shownStick([a, b], a.path, b.path)).toBe(a);
  });

  it("is the first Stick only when nothing was chosen", () => {
    expect(shownStick([a, b], null, null)).toBe(a);
    expect(shownStick([], null, null)).toBeNull();
  });

  it("is never another Stick when the chosen one is not in the list", () => {
    // A dropped out of the list; B is still there. Showing B would put
    // B under an Eject the DJ meant for A.
    expect(shownStick([b], null, a.path)).toBeNull();
    expect(shownStick([b], a.path, b.path)).toBeNull();
    expect(shownStick([], null, a.path)).toBeNull();
  });

  it("keeps showing a Stick that is listed as not answering", () => {
    const silent = { path: a.path, notAnswering: true };
    expect(shownStick([silent, b], null, a.path)).toBe(silent);
  });
});

describe("stickNameOf", () => {
  it("is the mount path's last folder", () => {
    expect(stickNameOf("/run/media/dj/GIG STICK")).toBe("GIG STICK");
    expect(stickNameOf("/Volumes/GIG/")).toBe("GIG");
    expect(stickNameOf("E:\\")).toBe("E:");
  });
});
