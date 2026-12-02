import type { TreeNode } from "@/ipc/types";

export interface FolderOption {
  id: string;
  name: string;
  label: string;
}

const LAST_SAVE_FOLDER_KEY = "rbl.lastSetPlanFolder";

/** Collect folder options in tree order with full hierarchical labels. */
export function folderOptions(tree: readonly TreeNode[]): FolderOption[] {
  const out: FolderOption[] = [];
  const stack: { depth: number; name: string }[] = [];
  for (const node of tree) {
    if (node.kind !== "folder") continue;
    while (stack.length > 0 && stack[stack.length - 1]!.depth >= node.depth) stack.pop();
    const label = [...stack.map(s => s.name), node.name].join(" / ");
    out.push({ id: node.id, name: node.name, label });
    stack.push({ depth: node.depth, name: node.name });
  }
  return out;
}

/**
 * Default folder for "Save as playlist…":
 * 1. The folder the DJ last saved a plan into (if still present in `folders`;
 *    an explicit `""` means the DJ last chose top level).
 * 2. Otherwise the first folder whose name contains "set" (case-insensitive).
 * 3. Otherwise `""` (top level, directly under the Set plans group).
 */
export function defaultSaveFolder(
  folders: readonly FolderOption[],
  lastFolderId: string | null | undefined,
): string {
  if (lastFolderId === "") return "";
  if (lastFolderId && folders.some(f => f.id === lastFolderId)) return lastFolderId;
  const setFolder = folders.find(f => /set/i.test(f.name));
  if (setFolder) return setFolder.id;
  return "";
}

export function readLastSaveFolder(): string | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage.getItem(LAST_SAVE_FOLDER_KEY);
  } catch {
    return null;
  }
}

export function writeLastSaveFolder(folder: string | null): void {
  try {
    if (typeof localStorage === "undefined") return;
    localStorage.setItem(LAST_SAVE_FOLDER_KEY, folder ?? "");
  } catch {
    // Storage unavailable (private/test environments).
  }
}

/**
 * Split a long Tree label into `{ start, end }` for CSS middle-ellipsis so
 * shared prefixes (e.g. "Sunset set draft 1" vs "Sunset set draft 2") stay
 * distinguishable while preserving `start + end === name` identically.
 */
export function splitMiddleEllipsis(name: string): { start: string; end: string } | null {
  if (name.length < 12) return null;
  const minTail = 5;
  const maxTail = Math.min(8, Math.floor(name.length / 2));
  // Prefer breaking cleanly at a space within the trailing window when one fits.
  const searchFrom = name.length - maxTail;
  const searchTo = name.length - minTail;
  let splitAt = name.length - 6;
  for (let i = searchFrom; i <= searchTo; i++) {
    if (name[i] === " " && i >= 4) {
      splitAt = i;
      break;
    }
  }
  if (splitAt <= 3 || splitAt >= name.length - 2) return null;
  return { start: name.slice(0, splitAt), end: name.slice(splitAt) };
}

/** Ancestor folder IDs for `targetId` in a flat depth-ordered Library tree. */
export function ancestorFolderIds(tree: readonly TreeNode[], targetId: string): string[] {
  const stack: { id: string; depth: number; kind: TreeNode["kind"] }[] = [];
  for (const node of tree) {
    while (stack.length > 0 && stack[stack.length - 1]!.depth >= node.depth) stack.pop();
    if (node.id === targetId) {
      return stack.filter(item => item.kind === "folder").map(item => item.id);
    }
    if (node.kind === "folder") {
      stack.push({ id: node.id, depth: node.depth, kind: node.kind });
    }
  }
  return [];
}
