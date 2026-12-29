/**
 * Which Library the window has open: the rekordbox Library or a copy of it
 * (wbx-689). One store for the page, read by the status line's marker and
 * by Preferences, asked again whenever the backend says it changed or a
 * Library is loaded.
 */
import { useSyncExternalStore } from "react";

import { getBackend } from "@/ipc/client";
import type { LibraryCopyState } from "@/ipc/types";

let state: LibraryCopyState | null = null;
const listeners = new Set<() => void>();
let started = false;

async function refresh() {
  const backend = await getBackend();
  // A partial test backend may not know about the copy: nothing is shown.
  if (typeof backend.libraryCopyState !== "function") return;
  const now = await backend.libraryCopyState().catch(() => null);
  if (now === null) return;
  state = now;
  for (const listener of listeners) listener();
}

function start() {
  if (started) return;
  started = true;
  void getBackend().then((backend) => {
    if (typeof backend.onLibraryCopyChanged !== "function") return;
    backend.onLibraryCopyChanged(() => { void refresh(); });
    backend.onLibraryReady(() => { void refresh(); });
  });
  void refresh();
}

/** Asks the backend again, after the window changed which Library is open. */
export function refreshLibraryCopy(): Promise<void> {
  return refresh();
}

/** Which Library is open, or null until the backend has said. */
export function useLibraryCopy(): LibraryCopyState | null {
  return useSyncExternalStore(
    (listener) => {
      start();
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    () => state,
    () => null,
  );
}
