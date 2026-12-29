/**
 * What the rest of the window needs to know of the command palette without
 * loading its registry (`palette.ts`), which arrives with the palette's own
 * code after the first paint.
 */
import { chordMatches, type KeyChord, type Platform } from "./shortcuts";

/**
 * The attribute on the palette's own surface. A part of the window that
 * gives up the keyboard when the focus or a press goes elsewhere (the
 * compact player's arming) ignores the palette, which is only passing
 * through: closing it gives the keyboard back as it was.
 */
export const PALETTE_SURFACE = "data-command-palette";

/** The key that opens the palette, on every platform. */
export const PALETTE_OPEN_CHORD: KeyChord = { key: "p", metaKey: true, shiftKey: true };

/** Whether a key press is the palette's own opener. */
export function asksToOpenPalette(pressed: KeyChord, platform: Platform): boolean {
  if (platform.mac ? pressed.ctrlKey === true : pressed.metaKey === true) return false;
  return chordMatches(PALETTE_OPEN_CHORD, pressed, platform);
}
