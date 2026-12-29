/**
 * Why the beat grid's controls are off, in words for the DJ, and what
 * turns them back on where something does (round 3 of the user tests: a
 * tester could not double a half-tempo track's BPM because the controls
 * were dim and nothing said the grid was locked).
 *
 * One reason at a time, the outermost first: nothing loaded, then the file,
 * then the analysis, then the Library, then the grid's own lock. `null` is
 * "the grid can be edited".
 */

/** What the DJ can press to lift the reason. */
export type GridOffAction = "load" | "analyse" | "protection";

export interface GridOff {
  /** A short sentence, shown beside the controls and as their tooltip. */
  text: string;
  action: GridOffAction | null;
  /** The action's button. */
  actionLabel: string | null;
  /**
   * Said in the tooltips alone. A note beside the controls can wrap them onto
   * a second line and move everything below, so a reason that comes and goes
   * as the DJ works a track (its grid being read, the DJ's own lock, which
   * the checked button already says and lifts) shows none.
   */
  quiet: boolean;
}

export interface GridOffState {
  /** A track is on the deck. */
  hasTrack: boolean;
  /** A track is selected in the list and can be loaded. */
  canLoadSelected: boolean;
  /** The deck cannot play its track (no audio engine, or nothing loaded into it). */
  idle: boolean;
  /** The track's audio file is missing. */
  missing: boolean;
  /** The track is being analysed now. */
  analysing: boolean;
  analysed: boolean;
  /** The track can be sent to the analyser from here. */
  canAnalyse: boolean;
  /** The loaded track's own grid has been read. */
  gridRead: boolean;
  hasGrid: boolean;
  /** The Library refuses edits. */
  readOnly: boolean;
  /** ...because Library Protection is on (otherwise rekordbox is running). */
  protection: boolean;
  /** Preferences can be opened from here. */
  canOpenProtection: boolean;
  /** rekordbox's Analysis Lock is on for the track. */
  locked: boolean;
}

const say = (text: string, action: GridOffAction | null = null, actionLabel: string | null = null): GridOff => ({ text, action, actionLabel, quiet: false });
const quietly = (text: string): GridOff => ({ ...say(text), quiet: true });

export function gridOffReason(s: GridOffState): GridOff | null {
  if (!s.hasTrack) {
    return s.canLoadSelected
      ? say("No track is loaded", "load", "Load the selected track")
      : say("No track is loaded: load one to edit its grid");
  }
  if (s.missing) return say("The audio file is missing: relocate it to edit the grid");
  if (s.idle) return say("The player has not loaded this track's audio, so its grid cannot be edited");
  if (s.analysing) return say("Analysis is running: the grid can be edited when it finishes");
  if (!s.analysed) {
    return s.canAnalyse
      ? say("Not analysed yet, so there is no beat grid", "analyse", "Analyse now")
      : say("Not analysed yet, so there is no beat grid");
  }
  if (!s.gridRead) return quietly("Reading this track's beat grid…");
  if (!s.hasGrid) {
    return s.canAnalyse
      ? say("This track has no beat grid", "analyse", "Analyse now")
      : say("This track has no beat grid");
  }
  if (s.readOnly) {
    if (!s.protection) return say("rekordbox is running: quit it to edit the grid");
    return s.canOpenProtection
      ? say("Library Protection is on", "protection", "Turn off in Preferences")
      : say("Library Protection is on: turn it off in Preferences to edit the grid");
  }
  if (s.locked) return quietly("Grid is checked and locked: press Unlock to edit it");
  return null;
}
