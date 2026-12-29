import { describe, expect, it } from "vitest";
import { loadSelection, onStickPlaylists } from "./stickSelection";

const tree = [
  { id: "f", name: "Sets", folder: true, depth: 1 },
  { id: "a", name: "Opening", folder: false, depth: 2 },
  { id: "g", name: "Late", folder: true, depth: 2 },
  { id: "b", name: "Closing", folder: false, depth: 3 },
  { id: "c", name: "Loose", folder: false, depth: 1 },
];

describe("the playlists a choice puts on a Stick", () => {
  it("expands folders, deduplicates children, and counts parent folders separately", () => {
    expect(loadSelection(tree, ["f", "b"])).toEqual({ playlists: ["a", "b"], folders: ["f", "g"] });
    expect(loadSelection(tree, ["b", "c"])).toEqual({ playlists: ["b", "c"], folders: ["f", "g"] });
  });
  it("uses Library identifiers, not a matching name from another Library, for preselection", () => {
    expect(onStickPlaylists(tree, {
      selected: [{ libraryId: "a", name: "Opening" }, { libraryId: "gone", name: "Closing" }],
      onDevice: ["Opening", "Closing"], automatic: false,
    })).toEqual(["a"]);
  });
  it("does not tick a stale sync record whose playlist is no longer on the Stick", () => {
    expect(onStickPlaylists(tree, {
      selected: [{ libraryId: "a", name: "Opening" }], onDevice: [], automatic: false,
    })).toEqual([]);
  });
});
