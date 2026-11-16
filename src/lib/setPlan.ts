import type { RowDto } from "@/ipc/types";
import { toCamelot, transposeKey } from "./camelot";

export interface Recipe {
  intensity?: { max_step?: number; shape?: { at: number; intensity: number }[]; missing?: string };
  tempo?: { max_change?: number; fold?: boolean; min_bpm?: number; max_bpm?: number };
  key?: { max_moves?: number; key_lock?: boolean; max_detune?: number };
  situations?: { place: { situation: string; from: number; to: number; require: boolean }[] };
}
export interface PlanTrack {
  id: string; title: string; position: number; at: number; bpm: number | null; key: string;
  intensity: number | null; target_intensity: number | null; situations: string[]; genres: string[];
  measuredMean?: number;
  /** The Intensity shown has not been compared with the audio file yet (slow or silent disk). */
  unchecked?: boolean;
  row?: RowDto; duration?: number; curve?: number[]; curveOffset?: number; curveStep?: number; problem?: string;
}
export interface PlanTransition {
  from_track: string; to_track: string; criteria: { criterion: string; reason: string; score: number }[];
  mix_out_seconds?: number; mix_in_seconds?: number;
}
export interface SetPlan {
  id: number; name: string; recipe: string; recipe_file: string | null; pool: string[];
  plan: { tracks: PlanTrack[]; transitions: PlanTransition[] };
}
export interface SetPlanListing { id: number; name: string; tracks: number }
export interface SetPlanData { stored: SetPlan; recipe: Recipe; tracks: PlanTrack[]; pool: RowDto[] }
export interface TrackMeasurement { curve?: { intensity: number[]; offset_seconds: number; step_seconds: number }; summary?: { intensity: number } }

export function moveTrack<T>(tracks: readonly T[], from: number, to: number): T[] {
  const next = [...tracks];
  if (from < 0 || from >= next.length || to < 0 || to >= next.length) return next;
  const [item] = next.splice(from, 1);
  next.splice(to, 0, item!);
  return next;
}
/** The tracks whose Intensity has not been compared with the audio file yet. */
export const uncheckedTracks = (tracks: readonly PlanTrack[]) => tracks.filter(track => track.unchecked);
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
/** Pool eligibility and required Situations also apply to a locally swapped track. */
export function trackProblems(track: PlanTrack, recipe: Recipe, index: number, length: number): string[] {
  const problems: string[] = [];
  if (recipe.intensity && recipe.intensity.missing !== "allow" && track.intensity === null) problems.push("Recipe requires Intensity or its Energy fallback");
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
  const step = a.intensity === null || b.intensity === null ? null : b.intensity - a.intensity;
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
