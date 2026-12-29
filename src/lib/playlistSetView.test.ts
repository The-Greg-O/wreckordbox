import { describe, expect, it } from "vitest";
import type { TreeNode } from "@/ipc/types";
import { canShowPlaylistSetView, effectivePlaylistViewMode, playlistSetViewKeyAction } from "./playlistSetView";

const MAC = { mac: true, linux: false, windows: false };
const LINUX = { mac: false, linux: true, windows: false };

describe("playlistSetView", () => {
  it("allows Set view only on ordinary Library playlists, not smart playlists, folders, or All Tracks", () => {
    const node = (kind: TreeNode["kind"]): TreeNode => ({ id: "n1", name: "X", kind, depth: 1 });
    expect(canShowPlaylistSetView(node("playlist"))).toBe(true);
    expect(canShowPlaylistSetView(node("smartPlaylist"))).toBe(false);
    expect(canShowPlaylistSetView(node("allTracks"))).toBe(false);
    expect(canShowPlaylistSetView(node("folder"))).toBe(false);
    expect(canShowPlaylistSetView(node("devicePlaylist"))).toBe(false);
    expect(canShowPlaylistSetView(null)).toBe(false);
  });

  it("remembers per-playlist mode in session and defaults plan-origin playlists to Set view", () => {
    const session = new Map<string, "list" | "set">([["p1", "set"], ["p2", "list"]]);
    const planned = new Set<string>(["p2", "p3"]);

    expect(effectivePlaylistViewMode("p1", session, planned)).toBe("set");
    expect(effectivePlaylistViewMode("p2", session, planned)).toBe("list"); // explicit session override wins
    expect(effectivePlaylistViewMode("p3", session, planned)).toBe("set"); // came from plan -> defaults to Set
    expect(effectivePlaylistViewMode("p4", session, planned)).toBe("list"); // ordinary playlist -> defaults to List
  });

  it("matches Cmd+Shift+S on macOS and Ctrl+Shift+S on Linux/Windows", () => {
    expect(playlistSetViewKeyAction({ key: "S", code: "KeyS", metaKey: true, shiftKey: true, ctrlKey: false, altKey: false }, MAC)).toBe(true);
    expect(playlistSetViewKeyAction({ key: "S", code: "KeyS", metaKey: false, shiftKey: true, ctrlKey: true, altKey: false }, LINUX)).toBe(true);
    expect(playlistSetViewKeyAction({ key: "S", code: "KeyS", metaKey: false, shiftKey: true, ctrlKey: true, altKey: false }, MAC)).toBe(false);
    expect(playlistSetViewKeyAction({ key: "s", code: "KeyS", metaKey: false, shiftKey: false, ctrlKey: false, altKey: false }, LINUX)).toBe(false);
  });
});
