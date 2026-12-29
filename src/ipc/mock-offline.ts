/**
 * Offline copies in the mock backend (`offline.rs`): every mock track's
 * file is taken as on a cloud mount, so each starts streaming; a copy takes
 * a second or so and reports its progress as the real workers do.
 * `window.__offlineOriginalChanged(id)` makes a copy's original differ, as
 * an edit on the cloud drive would.
 */
import type { OfflineApi, OfflineQueued, OfflineState, OfflineStatus, OfflineTrack } from "./types";

export interface MockOffline {
  api: OfflineApi;
  /** The state a row is sent with. */
  stateOf(id: string): OfflineState | undefined;
}

export function createMockOffline(): MockOffline {
  const copies = new Map<string, { bytes: number; stale: boolean }>();
  const copying = new Map<string, number | undefined>();
  const listeners = new Set<(change: { tracks: OfflineTrack[]; status: OfflineStatus }) => void>();
  let folder: string | null = null;
  let keepAll = false;
  const defaultFolder = "/home/mock/.local/share/wreckordbox/offline";

  const status = (): OfflineStatus => ({
    available: true,
    folder: folder ?? defaultFolder,
    defaultFolder,
    customFolder: folder !== null,
    keepAll,
    count: copies.size,
    bytes: [...copies.values()].reduce((sum, copy) => sum + copy.bytes, 0),
    copying: copying.size,
  });
  const stateOf = (id: string): OfflineState | undefined => {
    if (id.startsWith("file:")) return undefined;
    if (copying.has(id)) return "copying";
    const copy = copies.get(id);
    if (copy) return copy.stale ? "stale" : "offline";
    return "streaming";
  };
  const announce = (ids: readonly string[]) => {
    const tracks = ids.map((id): OfflineTrack => {
      const progress = copying.get(id);
      return { id, state: stateOf(id) ?? "local", ...(progress === undefined ? {} : { progress }) };
    });
    const change = { tracks, status: status() };
    for (const listener of [...listeners]) listener(change);
  };

  const queue: string[] = [];
  let running = 0;
  const next = () => {
    while (running < 2 && queue.length > 0) {
      const id = queue.shift()!;
      running += 1;
      let done = 0;
      const step = () => {
        if (!copying.has(id)) { running -= 1; next(); return; }
        done += 0.25;
        if (done >= 1) {
          copying.delete(id);
          copies.set(id, { bytes: 8_000_000, stale: false });
          running -= 1;
          announce([id]);
          next();
          return;
        }
        copying.set(id, done);
        announce([id]);
        setTimeout(step, 300);
      };
      copying.set(id, 0);
      announce([id]);
      setTimeout(step, 300);
    }
  };
  const enqueue = (tracks: readonly string[], refresh: boolean): OfflineQueued => {
    const done: OfflineQueued = { queued: 0, local: 0, already: 0 };
    for (const id of tracks) {
      if (id.startsWith("file:")) { done.local += 1; continue; }
      if (copying.has(id) || (copies.has(id) && !refresh)) { done.already += 1; continue; }
      copying.set(id, undefined);
      queue.push(id);
      done.queued += 1;
    }
    announce(tracks.filter((id) => copying.has(id)));
    next();
    return done;
  };

  if (typeof window !== "undefined") {
    (window as unknown as { __offlineOriginalChanged: (id: string) => void }).__offlineOriginalChanged = (id) => {
      const copy = copies.get(id);
      if (copy) { copy.stale = true; announce([id]); }
    };
  }

  const api: OfflineApi = {
    make: (tracks) => Promise.resolve(enqueue(tracks, false)),
    refresh: (tracks) => Promise.resolve(enqueue(tracks, true)),
    remove: (tracks) => {
      let removed = 0;
      for (const id of tracks) {
        if (copies.delete(id)) removed += 1;
        copying.delete(id);
        const at = queue.indexOf(id);
        if (at >= 0) queue.splice(at, 1);
      }
      announce(tracks);
      return Promise.resolve(removed);
    },
    status: () => Promise.resolve(status()),
    setSettings: (chosen, keep) => {
      folder = chosen;
      keepAll = keep;
      announce([]);
      return Promise.resolve(status());
    },
    chooseFolder: () => Promise.resolve("/home/mock/Offline"),
    onChanged: (listener) => {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
  };
  return { api, stateOf };
}
