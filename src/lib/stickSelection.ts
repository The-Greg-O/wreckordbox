/** Presentation of a Library selection; the service still plans and writes it. */
import type { DeviceSyncState } from "@/ipc/types";

interface Playlist { id: string; name: string; folder: boolean; depth: number }

/** Expand selected folders and include the ancestors the exporter preserves. */
export function loadSelection(tree: readonly Playlist[], chosen: readonly string[]): { playlists: string[]; folders: string[] } {
  const selected = new Set(chosen);
  const folders = new Set<string>();
  const playlists: string[] = [];
  const parents: Playlist[] = [];
  for (const node of tree) {
    while (parents.length && parents.at(-1)!.depth >= node.depth) parents.pop();
    const included = selected.has(node.id) || parents.some((p) => selected.has(p.id));
    if (included) {
      for (const p of parents) folders.add(p.id);
      if (node.folder) folders.add(node.id);
      else playlists.push(node.id);
    }
    if (node.folder) parents.push(node);
  }
  return { playlists, folders: tree.filter((p) => folders.has(p.id)).map((p) => p.id) };
}

/** A matching name alone never proves a playlist belongs to this Library. */
export function onStickPlaylists(tree: readonly Playlist[], state: DeviceSyncState): string[] {
  const known = new Set(state.selected.filter((p) => state.onDevice.includes(p.name)).map((p) => p.libraryId));
  return tree.filter((p) => !p.folder && known.has(p.id)).map((p) => p.id);
}
