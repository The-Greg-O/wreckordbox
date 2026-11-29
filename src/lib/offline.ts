/**
 * Offline copies in the list: what each row's Offline cell says, and the
 * live changes the backend reports (`offline:changed`) laid over the rows
 * it sent.
 *
 * A row carries its state as the page was fetched (`RowDto.offline`); a
 * copy made, removed, flagged stale or in progress since then is held here
 * by track id, so a virtualised row's cell costs one map lookup and no page
 * has to be fetched again to show it.
 */
import type { OfflineState, OfflineStatus, OfflineTrack, RowDto } from "@/ipc/types";
import type { MenuRow, TrackAction } from "./contextMenus";

/** What a cell shows: absent is a file on a local disk. */
export type OfflineCellState = OfflineState | "local";

export interface OfflineCell {
  state: OfflineCellState;
  /** 0 to 1 while copying; undefined while it waits. */
  progress?: number;
}

/** The cell's word, short enough for a narrow column. */
export function offlineLabel(cell: OfflineCell): string {
  switch (cell.state) {
    case "offline": return "Offline";
    case "stale": return "STALE";
    case "streaming": return "Streaming";
    case "copying": return cell.progress === undefined ? "Waiting" : `${Math.round(cell.progress * 100)}%`;
    case "local": return "";
  }
}

/** The cell's tooltip: what the state means for the DJ. */
export function offlineTooltip(cell: OfflineCell): string {
  switch (cell.state) {
    case "offline": return "Available offline: played from its local copy.";
    case "stale": return "The original changed after the offline copy was made. Refresh offline copy to copy it again.";
    case "streaming": return "Streaming: the file is on a cloud mount and has no offline copy.";
    case "copying": return cell.progress === undefined
      ? "Waiting to be copied for offline use."
      : `Copying for offline use: ${Math.round(cell.progress * 100)}%.`;
    case "local": return "On this machine's disk: no offline copy is needed.";
  }
}

/** Which offline commands apply to a selection with these states. */
export function offlineActions(states: readonly OfflineCellState[]): { make: boolean; remove: boolean; refresh: boolean } {
  return {
    make: states.some((state) => state === "streaming"),
    remove: states.some((state) => state === "offline" || state === "stale" || state === "copying"),
    refresh: states.some((state) => state === "offline" || state === "stale"),
  };
}

/**
 * The track menu with the offline copies' rows after it: each greyed when
 * none of the selection is a track it applies to.
 */
export function withOfflineCopies(
  rows: readonly MenuRow<TrackAction>[],
  actions: { make: boolean; remove: boolean; refresh: boolean },
): readonly MenuRow<TrackAction>[] {
  return [
    ...rows,
    "-",
    { label: "Make available offline", action: actions.make ? "offlineMake" : null },
    { label: "Refresh offline copy", action: actions.refresh ? "offlineRefresh" : null },
    { label: "Remove offline copy", action: actions.remove ? "offlineRemove" : null },
  ];
}

/** The status line's note while copies are made; null when none are. */
export function offlineProgressNote(status: Pick<OfflineStatus, "copying"> | null): string | null {
  if (!status || status.copying <= 0) return null;
  return status.copying === 1 ? "Copying 1 track for offline use" : `Copying ${status.copying} tracks for offline use`;
}

/** Live changes by track id, newer than the rows fetched. */
const live = new Map<string, OfflineCell>();
let status: OfflineStatus | null = null;
let version = 0;
const listeners = new Set<() => void>();

function changed(): void {
  version += 1;
  for (const listener of [...listeners]) listener();
}

/** Takes in a change the backend reported. */
export function applyOfflineChange(change: { tracks: readonly OfflineTrack[]; status?: OfflineStatus | null }): void {
  for (const track of change.tracks) {
    live.set(track.id, track.progress === undefined ? { state: track.state } : { state: track.state, progress: track.progress });
  }
  if (change.status) status = change.status;
  changed();
}

/** Sets what the folder holds, as `offline.status()` said. */
export function setOfflineStatus(next: OfflineStatus): void {
  status = next;
  changed();
}

/** Forgets the live changes: a new page of rows carries them. */
export function clearOfflineChanges(): void {
  live.clear();
  changed();
}

/** A row's cell: its live change, else what the row was sent with. */
export function offlineCell(row: Pick<RowDto, "id" | "offline">): OfflineCell {
  return live.get(row.id) ?? { state: row.offline ?? "local" };
}

export function offlineStatus(): OfflineStatus | null {
  return status;
}

/** For `useSyncExternalStore`. */
export function subscribeOffline(listener: () => void): () => void {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

export function offlineVersion(): number {
  return version;
}
