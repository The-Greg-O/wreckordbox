/**
 * The old layout's own parts (its tree, top bar, status bar, filter row,
 * sub-browser, side panels and mixer), loaded only when the old layout is
 * drawn. The view shell (`view.viewShell`) is the default and draws none of
 * them, so they stay out of the window's start-up code.
 *
 * `main.tsx` awaits `loadOldLayout` before the first render when the stored
 * preference asks for the old layout, so that layout still mounts whole in
 * its first render. A switch to it while the window is open loads the parts
 * then; `useOldLayout` gives them once they have arrived.
 */
import { useEffect, useSyncExternalStore } from "react";

export type OldLayout = typeof import("./oldLayoutParts");

let parts: OldLayout | null = null;
let failure: string | null = null;
let loading: Promise<OldLayout> | null = null;
const listeners = new Set<() => void>();
const changed = () => { for (const listener of listeners) listener(); };
const subscribe = (listener: () => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; };

/** Loads the old layout's parts; resolves at once when they are already here. */
export function loadOldLayout(): Promise<OldLayout> {
  if (parts) return Promise.resolve(parts);
  loading ??= import("./oldLayoutParts").then(
    (loaded) => { parts = loaded; failure = null; loading = null; changed(); return loaded; },
    (error: unknown) => {
      loading = null;
      failure = error instanceof Error ? error.message : String(error);
      changed();
      throw error;
    },
  );
  return loading;
}

/**
 * The old layout's parts, or null while they are on the way (or not wanted
 * and never loaded). `failed` says why a load did not arrive.
 */
export function useOldLayout(wanted: boolean): { parts: OldLayout | null; failed: string | null } {
  const now = useSyncExternalStore(subscribe, () => parts, () => parts);
  const failed = useSyncExternalStore(subscribe, () => failure, () => failure);
  useEffect(() => { if (wanted && parts === null) loadOldLayout().catch(() => {}); }, [wanted]);
  return { parts: wanted ? now : null, failed: wanted && now === null ? failed : null };
}
