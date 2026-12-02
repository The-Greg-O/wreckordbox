import type { RowDto } from "@/ipc/types";
import { toCamelot, transposeKey } from "./camelot";

export interface Recipe {
  overlap_seconds?: number;
  start_clock?: string | null;
  /** `version` is the Intensity method version the Recipe is marked with, as written (absent on an unmarked, version 2 Recipe). */
  intensity?: { max_step?: number; shape?: { at: number; intensity: number }[]; missing?: string; version?: number | null };
  tempo?: { max_change?: number; fold?: boolean; min_bpm?: number; max_bpm?: number };
  key?: { max_moves?: number; key_lock?: boolean; max_detune?: number };
  situations?: { place: { situation: string; from: number; to: number; require: boolean }[] };
}
export interface PlanTrack {
  energy?: number | null;
  start_seconds?: number;
  wall_clock?: string | null; section?: string;
  id: string; title: string; position: number; at: number; bpm: number | null; key: string;
  intensity: number | null; target_intensity: number | null; situations: string[]; genres: string[];
  /**
   * The summary of the track's current Measurement, taken only when that
   * Measurement's method version is the plan's (`planIntensityVersion`):
   * the curve's mean under version 2, the track at its hardest (the curve's
   * 90th percentile) under version 3. Numbers of two versions are never mixed.
   */
  measuredSummary?: number;
  /** The track holds a current Measurement of another method version than the plan's: the plan's own value is shown, with no curve. */
  otherVersion?: boolean;
  /** The method version of the track's current Measurement, where the service names one. */
  measurementVersion?: number;
  /** The service is waiting to measure this track again by its current method version. */
  needsRemeasure?: boolean;
  /** The Intensity shown has not been compared with the audio file yet (slow or silent disk). */
  unchecked?: boolean;
  row?: RowDto; duration?: number; curve?: number[]; curveOffset?: number; curveStep?: number; problem?: string;
}
export interface PlanTransition {
  from_track: string; to_track: string; criteria: { criterion: string; reason: string; score: number }[];
  mix_out_seconds?: number; mix_in_seconds?: number;
}
export interface SetPlanProblems {
  count: number;
  items: string[];
}
export interface SetPlan {
  run?: number;
  id: number; name: string; recipe: string; recipe_file: string | null; pool: string[];
  /** Service-supplied Recipe problems (transitions, length, pins, sections). */
  problems?: { count: number; sentences: string[] } | null;
  /** `intensity_version`: the method version of the plan's Intensity values; absent or null on a plan built under version 2. */
  plan: {
    pins?: { track: string; asked: string | null }[];
    tracks: PlanTrack[];
    transitions: PlanTransition[];
    intensity_version?: number | null;
    overlap_seconds?: number;
    start_clock?: string | null;
    problems?: { count: number; sentences: string[] } | null;
  };
}
export interface SetPlanListing { run?: number; id: number; name: string; tracks: number }
export interface SetPlanData {
  stored: SetPlan; recipe: Recipe; tracks: PlanTrack[]; pool: RowDto[];
  /** The method version the service measures Intensity with now; null when no answer named one. */
  methodVersion: number | null;
}
/** `summary.intensity` is the curve's mean under method version 2 and its 90th percentile under version 3 (which adds `mean`). */
export interface TrackMeasurement {
  method?: { version?: number };
  curve?: { intensity: number[]; offset_seconds: number; step_seconds: number };
  summary?: { intensity: number; mean?: number; low?: number; high?: number };
}

/**
 * The Intensity method version a plan's values were built with. A plan that
 * names none and holds Intensity values is version 2. One that holds none (its
 * Recipe had no Intensity shape) has no version (null): there is nothing of
 * its own to mix, so it takes Measurements of the service's current version.
 */
export const planIntensityVersion = (plan: Pick<SetPlan, "plan">): number | null =>
  plan.plan.intensity_version ?? (plan.plan.tracks.some(track => track.intensity != null) ? 2 : null);
/** What a track's Intensity summary is under a method version, as a short label. */
export const summaryName = (version: number) => version >= 3 ? "hardest" : "mean";
/** The same, as a sentence for a tooltip. */
export const summaryMeaning = (version: number) => version >= 3
  ? "Measured Intensity used by the plan: the track at its hardest (90th percentile of its curve)"
  : "Measured mean used by the plan";
/** Said of a plan built under an older Intensity version than the service measures with; null when there is nothing to say. */
export function olderVersionNotice(planVersion: number | null, methodVersion: number | null): string | null {
  if (planVersion === null || methodVersion === null || planVersion >= methodVersion) return null;
  return `Built with Intensity version ${planVersion}. The Library is now measured by version ${methodVersion}, whose scale differs, so this plan shows the values it was built with. Build it again from a Recipe marked version = ${methodVersion}.`;
}
/** The plan's tracks the service is waiting to measure again, counted and said plainly; null when there are none. */
export function remeasureNotice(tracks: readonly PlanTrack[], methodVersion: number | null): string | null {
  const waiting = tracks.filter(track => track.needsRemeasure);
  if (!waiting.length) return null;
  const from = [...new Set(waiting.flatMap(t => t.measurementVersion === undefined ? [] : [t.measurementVersion]))].sort((a, b) => a - b).join(", ");
  const versions = from && methodVersion !== null ? `${from} → ${methodVersion}` : from || (methodVersion ?? "");
  return `${waiting.length} ${waiting.length === 1 ? "track" : "tracks"} waiting to be re-measured${versions === "" ? "" : ` (Intensity version ${versions})`}`;
}

export function moveTrack<T>(tracks: readonly T[], from: number, to: number): T[] {
  const next = [...tracks];
  if (from < 0 || from >= next.length || to < 0 || to >= next.length) return next;
  const [item] = next.splice(from, 1);
  next.splice(to, 0, item!);
  return next;
}
/** The tracks whose Intensity has not been compared with the audio file yet. */
export const uncheckedTracks = (tracks: readonly PlanTrack[]) => tracks.filter(track => track.unchecked);
/** Track ids without a current Intensity curve (excluding tracks measured under another method version). */
export const missingCurveTrackIds = (tracks: readonly PlanTrack[]) => tracks.filter(t => !t.curve?.length && !t.otherVersion).map(t => t.id);
/** Track ids waiting to be re-measured under the Library's current Intensity method version. */
export const waitingRemeasureTrackIds = (tracks: readonly PlanTrack[]) => tracks.filter(t => t.needsRemeasure).map(t => t.id);
export const movedCount = (before: readonly PlanTrack[], after: readonly PlanTrack[]) => after.filter((t, i) => t.id !== before[i]?.id).length;

/** Matches the service's directed Camelot costs (sequence::Scorer); never calls -2 a boost. */
export function keyMove(from: string, to: string): { name: string; cost: number | null } {
  const a = toCamelot(from), b = toCamelot(to);
  if (!a || !b) return { name: "key unknown", cost: null };
  const d = (Number(b.slice(0, -1)) - Number(a.slice(0, -1)) + 12) % 12;
  const same = a.at(-1) === b.at(-1), minor = a.endsWith("A");
  if (same) {
    const names = ["same", "+1", "boost", "clash · +3", "clash · +4", "clash · −7", "clash · tritone", "clash · +7", "clash · −4", "clash · −3", "−2 · wind-down", "−1"];
    return { name: names[d]!, cost: [0, 1, 2, 3, 4, 5, 6, 5, 4, 3, 2, 1][d]! };
  }
  if (d === 0) return { name: "relative", cost: 1 };
  if (d === (minor ? 11 : 1)) return { name: "consonant diagonal", cost: 1.5 };
  if (d === (minor ? 3 : 9)) return { name: "parallel", cost: 2 };
  if (d === (minor ? 1 : 11)) return { name: "clash · diagonal", cost: 3 };
  if (d === (minor ? 9 : 3)) return { name: "clash · tritone", cost: 6 };
  return { name: "clash · ring change", cost: Math.min(6, Math.min(d, 12 - d) + 1) };
}
function scoringIntensity(track: PlanTrack, recipe: Recipe): number | null {
  const energy = track.energy ?? track.row?.rating ?? 0;
  return track.intensity ?? (recipe.intensity?.missing === "energy" && energy > 0 ? (energy - 1) / 4 : null);
}
/** Pool eligibility and required Situations also apply to a locally swapped track. */
export function trackProblems(track: PlanTrack, recipe: Recipe, index: number, length: number): string[] {
  const problems: string[] = [];
  if (recipe.intensity && recipe.intensity.missing !== "allow" && scoringIntensity(track, recipe) === null) problems.push("Recipe requires Intensity or its Energy fallback");
  const bpm = track.bpm && track.bpm > 0 ? track.bpm : null;
  if (!bpm && (recipe.tempo?.max_change != null || recipe.tempo?.min_bpm != null || recipe.tempo?.max_bpm != null || recipe.key?.max_detune != null)) problems.push("Recipe requires a tempo");
  if (recipe.key?.max_moves != null && !toCamelot(track.key)) problems.push("Recipe requires a key");
  if (bpm && recipe.tempo) {
    const low = recipe.tempo.min_bpm ?? 0, high = recipe.tempo.max_bpm ?? Infinity;
    if (!(recipe.tempo.fold ? [1, 0.5, 2] : [1]).some(f => bpm * f >= low - 1e-9 && bpm * f <= high + 1e-9)) problems.push("tempo is outside the Recipe’s range");
  }
  const at = index / Math.max(1, length - 1);
  for (const place of recipe.situations?.place ?? []) if (place.require && at >= place.from - 1e-9 && at <= place.to + 1e-9 && !track.situations.includes(place.situation)) problems.push(`requires Situation ${place.situation}`);
  return problems;
}
export function transition(a: PlanTrack, b: PlanTrack, recipe: Recipe, index: number, length: number) {
  const broken = trackProblems(b, recipe, index, length), unknown: string[] = [];
  const before = scoringIntensity(a, recipe), after = scoringIntensity(b, recipe);
  const step = before === null || after === null ? null : after - before;
  if (step === null) unknown.push("Intensity step unknown");
  else if (recipe.intensity?.max_step != null && Math.abs(step) > recipe.intensity.max_step + 1e-9) broken.push(`Intensity step exceeds ${recipe.intensity.max_step}`);
  let factor = 1;
  const x = a.bpm, y = b.bpm;
  if (x && y && recipe.tempo?.fold) factor = [1, 2, 0.5].sort((f, g) => Math.max(x, y * f) / Math.min(x, y * f) - Math.max(x, y * g) / Math.min(x, y * g))[0]!;
  const change = x && y ? (y * factor - x) / x * 100 : null;
  if (change === null) unknown.push("tempo unknown");
  else if (recipe.tempo?.max_change != null && (Math.max(x!, y! * factor) / Math.min(x!, y! * factor) - 1) * 100 > recipe.tempo.max_change + 1e-9) broken.push(`tempo stretch exceeds ${recipe.tempo.max_change}%`);
  let heard = b.key;
  if (recipe.key?.key_lock === false && x && y) {
    const semitones = 12 * Math.log2(x / (y * factor));
    const rounded = Math.sign(semitones) * Math.round(Math.abs(semitones));
    heard = transposeKey(b.key, rounded);
    if (recipe.key.max_detune != null && Math.abs(semitones - rounded) * 100 > recipe.key.max_detune + 1e-9) broken.push(`detune exceeds ${recipe.key.max_detune} cents`);
  }
  const key = keyMove(a.key, heard);
  if (key.cost === null) unknown.push("key unknown");
  else if (recipe.key?.max_moves != null && key.cost > recipe.key.max_moves + 1e-9) broken.push(`key move exceeds ${recipe.key.max_moves}`);
  return { key: key.name, heard, step, change, factor, broken, unknown };
}
export function journey(tracks: readonly PlanTrack[]) {
  const known = tracks.flatMap(t => t.duration && t.duration > 0 ? [t.duration] : []);
  const fallback = known.length ? known.reduce((a, b) => a + b, 0) / known.length : 300;
  let total = 0;
  const blocks = tracks.map(track => { const duration = track.duration && track.duration > 0 ? track.duration : fallback; const start = total; total += duration; return { track, start, duration }; });
  return { blocks, total, estimated: known.length !== tracks.length };
}
export const time = (seconds: number) => `${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, "0")}`;
export const signed = (n: number, digits = 1) => `${n > 0 ? "+" : ""}${n.toFixed(digits)}`;

export interface ResolvedProblems {
  count: number;
  items: string[];
  fromService: boolean;
}

/**
 * Normalize an optional `problems` field returned by the service on a plan.
 * Accepts the service's `{ count, sentences: string[] }`, `{ count, items }` (or defensively a bare `string[]`).
 */
export function normalizeServiceProblems(raw: unknown): SetPlanProblems | null {
  if (!raw) return null;
  if (Array.isArray(raw)) {
    const items = raw
      .map(entry => (typeof entry === "string" ? entry : (entry && typeof entry === "object" && typeof (entry as { message?: unknown }).message === "string" ? (entry as { message: string }).message : null)))
      .filter((s): s is string => Boolean(s));
    return { count: items.length, items };
  }
  if (typeof raw === "object") {
    const obj = raw as { count?: unknown; items?: unknown; sentences?: unknown };
    if (typeof obj.count === "number" && Number.isFinite(obj.count) && obj.count >= 0) {
      // The service names the list `sentences`.
      const list = Array.isArray(obj.sentences) ? obj.sentences : obj.items;
      const items = Array.isArray(list)
        ? list.filter((s): s is string => typeof s === "string" && s.length > 0)
        : [];
      return { count: Math.max(Math.round(obj.count), items.length), items };
    }
  }
  return null;
}

/**
 * Resolve the problem count and sentences shown in the Set view header.
 * Prefers the service's own `problems` field when available and the plan has
 * not diverged locally; falls back to client-side broken transition checks
 * for older services or local what-if reorders.
 */
export function resolvePlanProblems(
  serviceProblems: SetPlanProblems | null | undefined,
  checks: readonly { broken: readonly string[] }[],
  recipe: Recipe | null,
  preferService: boolean,
): ResolvedProblems {
  if (preferService && serviceProblems) {
    return {
      count: serviceProblems.count,
      items: serviceProblems.items,
      fromService: true,
    };
  }
  if (!recipe) return { count: 0, items: [], fromService: false };
  const items: string[] = [];
  let count = 0;
  for (let i = 0; i < checks.length; i++) {
    const broken = checks[i]!.broken;
    if (broken.length > 0) {
      count += 1;
      items.push(`Transition ${i + 1}→${i + 2}: ${broken.join("; ")}`);
    }
  }
  return { count, items, fromService: false };
}
