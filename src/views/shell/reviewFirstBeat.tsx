/**
 * First-beat Review proposal formatting and card-line rendering.
 *
 * Kept in its own module so `ReviewCards.tsx` stays minimal and easy to merge
 * alongside sibling proposal tickets.
 */
import { useEffect, type ReactNode } from "react";

import { hideProposedGrid, showProposedGrid, useProposedGrid } from "@/lib/proposedGrid";

import type { WaitingFact } from "@/lib/reviewQueue";

const FLAG_LABELS: Readonly<Record<string, string>> = {
  grid_off_beats: "grid beats do not match kicks",
  no_clear_kick: "no clear kick in intro",
  half_or_double_tempo: "half or double tempo",
  possible_count_in: "possible count-in",
  tempo_drift: "tempo drift",
  phrase_overrides_first_kick: "first phrase starts after first kick",
  weak_phrase_evidence: "weak phrase evidence; candidates disagree",
};

type Obj = Record<string, unknown>;
const asObj = (value: unknown): Obj => (value && typeof value === "object" ? (value as Obj) : {});
const asNum = (value: unknown): number | null => (typeof value === "number" && Number.isFinite(value) ? value : null);
const asStr = (value: unknown): string | null => (typeof value === "string" && value.trim() !== "" ? value : null);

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

/** Short evidence phrase explaining which candidate was proposed and why. */
export function firstBeatEvidenceText(after: unknown): string {
  const obj = asObj(after);
  const candidate = asStr(obj.candidate);
  const agreement = asStr(obj.agreement);
  const landmarks = asNum(obj.agreeing_landmarks);
  if (candidate === "both" || candidate === "phrase_anchored") {
    if (landmarks !== null && landmarks > 0) {
      return `first phrase starts here: ${landmarks} ${landmarks === 1 ? "landmark agrees" : "landmarks agree"}`;
    }
    return "first phrase starts here";
  }
  if (candidate === "first_kick") {
    if (agreement === "no_phrase_evidence" || landmarks === null || landmarks === 0) {
      return "first kick; no phrase evidence";
    }
    return "first kick";
  }
  return "bar 1 starts here";
}

/** What accepting does to the grid when the proposed time is not on one of its beats. */
export function firstBeatSlideText(after: unknown): string | null {
  const slide = asNum(asObj(after).slide_ms);
  const timeMs = asNum(asObj(after).time_ms);
  if (slide === null || slide === 0) return null;
  const where = timeMs === null ? "" : ` so a beat sits at ${formatFirstBeatTime(timeMs)}`;
  return `slides the grid ${Math.abs(slide)} ms ${slide < 0 ? "earlier" : "later"}${where}`;
}

/** Whether accepting will add a memory cue at the entry point. */
export function firstBeatCueActionText(after: unknown): string {
  return asObj(after).adds_memory_cue === false ? "memory cue already here" : "adds a memory cue here";
}

/** What accepting does to memory cues before the proposed entry point: it removes them. */
export function firstBeatEarlierCueNotice(after: unknown, before?: unknown): string | null {
  const raw = asObj(after).removes_memory_cues_ms;
  const listed = Array.isArray(raw) ? raw.map(asNum).filter((ms): ms is number => ms !== null) : [];
  // A row from a service that names only the earliest one.
  const one = asNum(asObj(after).earlier_memory_cue_ms) ?? asNum(asObj(before).earlier_memory_cue_ms);
  const times = listed.length > 0 ? listed : one !== null ? [one] : [];
  if (times.length === 0) return null;
  if (times.length === 1) return `removes the earlier memory cue at ${formatFirstBeatTime(times[0] ?? 0)}`;
  return `removes ${times.length} earlier memory cues (${times.map(formatFirstBeatTime).join(", ")})`;
}

/** Proposed-side text (for table rows and aria-labels). */
export function firstBeatAfterText(after: unknown): string {
  const base = `${firstBeatEvidenceText(after)} · ${firstBeatCueActionText(after)}`;
  const flags = firstBeatFlags(after);
  const earlier = firstBeatEarlierCueNotice(after);
  const parts = [base];
  const slide = firstBeatSlideText(after);
  if (slide) parts.push(`· ${slide}`);
  if (flags.length > 0) parts.push(`(${flags.join(", ")})`);
  if (earlier) parts.push(`— ${earlier}`);
  return parts.join(" ");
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
  const evidence = firstBeatEvidenceText(fact.after);
  const cueAction = firstBeatCueActionText(fact.after);
  const slide = firstBeatSlideText(fact.after);
  const earlierNotice = firstBeatEarlierCueNotice(fact.after, fact.before);
  const before = firstBeatBeforeText(fact.before);
  const after = (
    <span className={options.styles.firstBeat}>
      <span>{evidence}</span>
      <span className={options.styles.flags} data-testid="review-first-beat-cue-note">
        {cueAction}
      </span>
      {slide ? (
        <span className={options.styles.flags} data-testid="review-first-beat-slide">
          {slide}
        </span>
      ) : null}
      {flags.length > 0 ? (
        <span className={options.styles.flags} data-testid="review-first-beat-flags">
          {flags.join(" · ")}
        </span>
      ) : null}
      {earlierNotice ? (
        <span className={options.styles.flags} data-testid="review-first-beat-earlier-cue">
          {earlierNotice}
        </span>
      ) : null}
      {timeMs !== null && options.onShow ? (
        <ProposedOnWave
          fact={fact.fact}
          track={fact.track}
          timeMs={timeMs}
          addsCue={asObj(fact.after).adds_memory_cue !== false}
          disabled={!options.canShow}
          className={options.styles.button}
          onShow={options.onShow}
        />
      ) : null}
    </span>
  );
  return { before, after };
}

/**
 * The switch between the saved grid and the proposed one on the Wave. On: the
 * track is loaded at the proposed beat and the Wave draws the bar lines and
 * memory cue as accepting would leave them. Off, or the proposal gone
 * (decided, or another track chosen): the saved grid again. Nothing is saved.
 */
function ProposedOnWave({ fact, track, timeMs, addsCue, disabled, className, onShow }: {
  fact: number; track: string; timeMs: number; addsCue: boolean; disabled: boolean; className: string;
  onShow: (track: string, timeMs: number) => void;
}) {
  const on = useProposedGrid()?.fact === fact;
  useEffect(() => () => hideProposedGrid(fact), [fact]);
  return (
    <button
      type="button"
      className={className}
      data-testid="review-first-beat-show"
      aria-pressed={on}
      disabled={disabled}
      title={on
        ? "Draw the saved grid and cues on the Wave again"
        : "Load this track at the proposed beat and draw the proposed bar lines and memory cue on the Wave. Nothing is saved"}
      onClick={() => {
        if (on) { hideProposedGrid(fact); return; }
        showProposedGrid({ fact, track, timeMs, addsCue });
        onShow(track, timeMs);
      }}
    >
      {on ? "Show current" : "Show proposed"}
    </button>
  );
}
