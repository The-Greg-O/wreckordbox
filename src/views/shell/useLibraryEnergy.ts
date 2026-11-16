import { runCommand } from "@/lib/commands";
import { useEffect, useRef } from "react";
import { browserFocus } from "@/lib/browserFocus";
import { LIBRARY_ENERGY } from "@/lib/libraryEnergy";
import { chordMatches, isTyping, type Platform } from "@/lib/shortcuts";
import { sourceOwnsKeyboard } from "@/lib/targetList";
import { useCommands } from "@/store/useCommands";
import { useEventCallback } from "@/store/useEventCallback";

const LIST = '[data-browser-pane="list"]';

/**
 * Whether the track list holds the keyboard for an Energy key: the focus is
 * inside it, or the focus is with the page and the last press landed in it.
 * A press on the player strip, the waveform drawer or anywhere else takes
 * the keys away until a row is pressed again (round 3 of the user tests: a
 * tester previewing a track pressed Shift+1 for a hot cue and re-rated the
 * selected track).
 */
export function listHoldsKeys(focus: { tagName?: string; closest?: (selector: string) => unknown } | null, lastPressInList: boolean): boolean {
  const tag = focus?.tagName?.toUpperCase();
  if (focus === null || tag === "BODY" || tag === "HTML") return lastPressInList;
  return focus.closest?.(LIST) != null;
}

/**
 * Library Energy uses Intake's Shift+digits; plain digits remain view keys.
 * `rate` gets `byKey` so the edit a key made is said in the status line
 * with its Undo. A key pressed while the list does not hold the keyboard
 * changes nothing and `hint` says how to make it.
 */
export function useLibraryEnergy(
  active: boolean, platform: Platform, ids: readonly string[],
  rate: (ids: readonly string[], level: number, byKey: boolean) => void,
  hint?: (text: string) => void,
) {
  const byKey = useRef(false);
  const apply = (level: number, repeat: boolean) => {
    if (ids.length === 0) return false;
    if (!repeat) rate(ids, level, byKey.current);
    return true;
  };
  useCommands(Object.fromEntries(LIBRARY_ENERGY.map(({ action, level }) => [action, ({ repeat }: { repeat: boolean }) => apply(level, repeat)])), undefined, active && ids.length > 0);
  const pressedInList = useRef(false);
  const press = useEventCallback((event: PointerEvent) => {
    pressedInList.current = (event.target as Element | null)?.closest?.(LIST) != null;
  });
  const key = useEventCallback((event: KeyboardEvent) => {
    const focus = event.target as HTMLElement | null;
    if (event.defaultPrevented || event.ctrlKey || event.metaKey || isTyping(focus)
      || focus?.closest('[role="dialog"], [role="alertdialog"], [role="menu"]')) return;
    const entry = LIBRARY_ENERGY.find(({ chord }) => chordMatches(chord, event, platform));
    if (!entry) return;
    // A control inside the list (an Energy pip) keeps its own keys, as before.
    if (focus?.closest("button") && focus.closest(LIST)) return;
    if (!sourceOwnsKeyboard(focus, browserFocus()) || !listHoldsKeys(focus, pressedInList.current)) {
      if (!event.repeat && ids.length > 0) {
        hint?.(`Shift+${entry.level} sets Energy on the selected track only while the track list has the keyboard: click a row first. Nothing was changed.`);
      }
      return;
    }
    byKey.current = true;
    const ran = runCommand(entry.action, { repeat: event.repeat });
    byKey.current = false;
    if (!ran) return;
    event.preventDefault();
    event.stopPropagation();
  });
  useEffect(() => {
    if (!active) return;
    window.addEventListener("keydown", key, true);
    window.addEventListener("pointerdown", press, true);
    return () => {
      window.removeEventListener("keydown", key, true);
      window.removeEventListener("pointerdown", press, true);
    };
  }, [active, key, press]);
}
