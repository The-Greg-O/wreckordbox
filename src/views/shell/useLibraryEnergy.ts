import { runCommand } from "@/lib/commands";
import { useEffect } from "react";
import { browserFocus } from "@/lib/browserFocus";
import { LIBRARY_ENERGY } from "@/lib/libraryEnergy";
import { chordMatches, isTyping, type Platform } from "@/lib/shortcuts";
import { sourceOwnsKeyboard } from "@/lib/targetList";
import { useCommands } from "@/store/useCommands";
import { useEventCallback } from "@/store/useEventCallback";

/** Library Energy uses Intake's Shift+digits; plain digits remain view keys. */
export function useLibraryEnergy(active: boolean, platform: Platform, ids: readonly string[], rate: (ids: readonly string[], level: number) => void) {
  const apply = (level: number, repeat: boolean) => {
    if (ids.length === 0) return false;
    if (!repeat) rate(ids, level);
    return true;
  };
  useCommands(Object.fromEntries(LIBRARY_ENERGY.map(({ action, level }) => [action, ({ repeat }: { repeat: boolean }) => apply(level, repeat)])), undefined, active && ids.length > 0);
  const key = useEventCallback((event: KeyboardEvent) => {
    const focus = event.target as HTMLElement | null;
    if (event.defaultPrevented || event.ctrlKey || event.metaKey || isTyping(focus)
      || focus?.closest('[role="dialog"], [role="alertdialog"], [role="menu"], button')
      || !sourceOwnsKeyboard(focus, browserFocus())) return;
    const entry = LIBRARY_ENERGY.find(({ chord }) => chordMatches(chord, event, platform));
    if (!entry || !runCommand(entry.action, { repeat: event.repeat })) return;
    event.preventDefault();
    event.stopPropagation();
  });
  useEffect(() => {
    if (!active) return;
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, [active, key]);
}
