/**
 * The backend's offline-copy changes (`offline:changed`) into the list's
 * live store (`lib/offline.ts`): started once, by whichever part of the
 * window first shows offline copies (an Offline cell, the status line,
 * Preferences), and kept for the window's life.
 */
import { useSyncExternalStore } from "react";

import { getBackend } from "@/ipc/client";
import type { OfflineStatus } from "@/ipc/types";
import { applyOfflineChange, offlineStatus, setOfflineStatus, subscribeOffline } from "@/lib/offline";

let started = false;

export function ensureOfflineFeed(): void {
  if (started) return;
  started = true;
  void getBackend().then((backend) => {
    const offline = backend.offline as typeof backend.offline | undefined;
    if (!offline) return;
    offline.onChanged(applyOfflineChange);
    void offline.status().then(setOfflineStatus).catch(() => undefined);
  }).catch(() => { started = false; });
}

/** The offline folder's status as last reported. */
export function useOfflineStatus(): OfflineStatus | null {
  ensureOfflineFeed();
  return useSyncExternalStore(subscribeOffline, offlineStatus);
}
