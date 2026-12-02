import { describe, expect, it } from "vitest";
import type { TreeNode } from "@/ipc/types";
import {
  ancestorFolderIds,
  defaultSaveFolder,
  folderOptions,
  splitMiddleEllipsis,
} from "./setPlanTreeHelpers";

const node = (id: string, name: string, kind: TreeNode["kind"], depth: number): TreeNode => ({
  id, name, kind, depth,
});

describe("setPlanTreeHelpers", () => {
  it("picks last saved folder, else first folder containing 'set' (case-insensitive), else top level", () => {
    const tree: TreeNode[] = [
      node("f1", "Catalog", "folder", 1),
      node("f2", "Set Lists", "folder", 1),
      node("f3", "Night Sets", "folder", 2),
      node("f4", "Genres", "folder", 1),
    ];
    const folders = folderOptions(tree);
    expect(folders.map(f => f.label)).toEqual([
      "Catalog",
      "Set Lists",
      "Set Lists / Night Sets",
      "Genres",
    ]);

    // No prior choice -> first folder containing "set"
    expect(defaultSaveFolder(folders, null)).toBe("f2");
    // Prior choice still exists -> uses it
    expect(defaultSaveFolder(folders, "f4")).toBe("f4");
    // Prior choice was explicit top level ("") -> respects it
    expect(defaultSaveFolder(folders, "")).toBe("");
    // Prior choice deleted -> falls back to "Set Lists"
    expect(defaultSaveFolder(folders, "f999")).toBe("f2");
    // No folder matching "set" -> top level ""
    expect(defaultSaveFolder(folders.filter(f => !/set/i.test(f.name)), null)).toBe("");
  });

  it("splits long names for middle-ellipsis without losing characters", () => {
    expect(splitMiddleEllipsis("DJ STICK")).toBeNull();
    expect(splitMiddleEllipsis("All Tracks")).toBeNull();

    const a = splitMiddleEllipsis("Sunset set draft 1");
    const b = splitMiddleEllipsis("Sunset set draft 2");
    expect(a).not.toBeNull();
    expect(b).not.toBeNull();
    expect(a!.start + a!.end).toBe("Sunset set draft 1");
    expect(b!.start + b!.end).toBe("Sunset set draft 2");
    expect(a!.end).toContain("1");
    expect(b!.end).toContain("2");
    expect(a!.end).not.toBe(b!.end);
  });

  it("finds ancestor folders of a nested playlist", () => {
    const tree: TreeNode[] = [
      node("f1", "Set Lists", "folder", 1),
      node("f2", "Summer", "folder", 2),
      node("p1", "Saturday Sunset", "playlist", 3),
      node("p2", "Top Level", "playlist", 1),
    ];
    expect(ancestorFolderIds(tree, "p1")).toEqual(["f1", "f2"]);
    expect(ancestorFolderIds(tree, "p2")).toEqual([]);
  });
});
