import { useSyncExternalStore } from "react";

// Session observations only. A successful recheck clears an old failure.
const missing = new Map<string, boolean>();
const listeners = new Set<() => void>();
const subscribe = (listener: () => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; };
export function noteAudioAvailability(track: string, isMissing: boolean) {
  if (missing.get(track) === isMissing) return;
  missing.set(track, isMissing);
  for (const listener of listeners) listener();
}
export function useMissingAudio(track: string, listed = false): boolean {
  return useSyncExternalStore(subscribe, () => missing.get(track) ?? listed);
}
