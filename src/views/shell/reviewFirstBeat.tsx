/**
 * First-beat Review proposal formatting and card-line rendering.
 *
 * Kept in its own module so `ReviewCards.tsx` stays minimal and easy to merge
 * alongside sibling proposal tickets.
 */
import type { ReactNode } from "react";

import type { WaitingFact } from "@/lib/reviewQueue";

const FLAG_LABELS: Readonly<Record<string, string>> = {
  grid_off_beats: "grid beats do not match kicks",
  no_clear_kick: "no clear kick in intro",
  half_or_double_tempo: "half or double tempo",
  possible_count_in: "possible count-in",
  tempo_drift: "tempo drift",
};

type Obj = Record<string, unknown>;
const asObj = (value: unknown): Obj => (value && typeof value === "object" ? (value as Obj) : {});
const asNum = (value: unknown): number | null => (typeof value === "number" && Number.isFinite(value) ? value : null);

/** Formats milliseconds as `M:SS.ss` (for example `1840` -> `"0:01.84"`). */
export function formatFirstBeatTime(ms: number): string {
  const clamped = Math.max(0, ms);
  const totalHundredths = Math.round(clamped / 10);
  const mins = Math.floor(totalHundredths / 6000);
  const remHundredths = totalHundredths % 6000;
  const secs = Math.floor(remHundredths / 100);
  const hundredths = remHundredths % 100;
  return `${mins}:${String(secs).padStart(2, "0")}.${String(hundredths).padStart(2, "0")}`;
}

/** Proposed beat time in ms, from `after.time_ms` or fallback `before.time_ms`. */
export function firstBeatTimeMs(after: unknown, before?: unknown): number | null {
  return asNum(asObj(after).time_ms) ?? asNum(asObj(before).time_ms);
}

/** Uncertainty flags carried on a `first_beat` proposal, in plain words. */
export function firstBeatFlags(after: unknown): string[] {
  const raw = asObj(after).flags;
  if (!Array.isArray(raw)) return [];
  return raw
    .filter((item): item is string => typeof item === "string" && item.trim() !== "")
    .map((flag) => FLAG_LABELS[flag] ?? flag.replace(/_/g, " "));
}

/** Now-side text: which bar position the grid currently gives the proposed beat. */
export function firstBeatBeforeText(before: unknown): string {
  const obj = asObj(before);
  const beat = asNum(obj.grid_beat);
  const bar = asNum(obj.grid_bar);
  const timeMs = asNum(obj.time_ms);
  if (beat !== null && bar !== null && timeMs !== null) {
    return `beat ${beat} of bar ${bar} at ${formatFirstBeatTime(timeMs)}`;
  }
  if (timeMs !== null) return `at ${formatFirstBeatTime(timeMs)}`;
  return "—";
}

/** Proposed-side text (for table rows and aria-labels). */
export function firstBeatAfterText(after: unknown): string {
  const flags = firstBeatFlags(after);
  return flags.length > 0 ? `bar 1 starts here (${flags.join(", ")})` : "bar 1 starts here";
}

/** Plain value text for either side of a `first_beat` proposal. */
export function firstBeatValueText(value: unknown): string {
  const obj = asObj(value);
  if (asNum(obj.grid_beat) !== null && asNum(obj.grid_bar) !== null) {
    return firstBeatBeforeText(value);
  }
  if (asNum(obj.time_ms) !== null || asNum(obj.shift_beats) !== null) {
    return firstBeatAfterText(value);
  }
  return "—";
}

export interface FirstBeatLineStyles {
  firstBeat: string;
  flags: string;
  button: string;
}

/** Renders the Now and Proposed cell nodes for a `first_beat` line on ReviewCards. */
export function firstBeatLineNodes(
  fact: WaitingFact,
  options: {
    canShow: boolean;
    onShow?: ((track: string, timeMs: number) => void) | undefined;
    styles: FirstBeatLineStyles;
  },
): { before: ReactNode; after: ReactNode } {
  const timeMs = firstBeatTimeMs(fact.after, fact.before);
  const flags = firstBeatFlags(fact.after);
  const before = firstBeatBeforeText(fact.before);
  const after = (
    <span className={options.styles.firstBeat}>
      <span>bar 1 starts here</span>
      {flags.length > 0 ? (
        <span className={options.styles.flags} data-testid="review-first-beat-flags">
          {flags.join(" · ")}
        </span>
      ) : null}
      {timeMs !== null && options.onShow ? (
        <button
          type="button"
          className={options.styles.button}
          data-testid="review-first-beat-show"
          disabled={!options.canShow}
          title="Load this track, move the playhead to the proposed beat and open the Wave"
          onClick={() => options.onShow?.(fact.track, timeMs)}
        >
          Show
        </button>
      ) : null}
    </span>
  );
  return { before, after };
}
