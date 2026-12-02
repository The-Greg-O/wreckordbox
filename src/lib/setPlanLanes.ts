/**
 * Pure timeline, zoom/pan, hit-testing, scale, key-move and playback math
 * for the Set plan lanes view. Kept DOM-free so every calculation is tested
 * directly and stays smooth on 150-track, four-hour sets.
 */
import type { RowDto } from "@/ipc/types";
import { toCamelot } from "./camelot";
import { keyMove, type PlanTrack, type PlanTransition, type Recipe, type transition } from "./setPlan";

/** Build ordered Set-view tracks directly from Library rows (a playlist without a Recipe). */
export function planTracksFromRows(rows: readonly RowDto[]): PlanTrack[] {
  const denom = Math.max(1, rows.length - 1);
  return rows.map((row, i) => ({
    id: row.id,
    title: row.title,
    position: i + 1,
    at: i / denom,
    bpm: row.bpmX100 > 0 ? row.bpmX100 / 100 : null,
    key: row.key,
    intensity: null,
    target_intensity: null,
    situations: [],
    genres: row.genre ? [row.genre] : [],
    row,
    duration: row.durationSec,
  }));
}

export const OVERLAP_BOUNDS = { min: 0, max: 180, default: 30 } as const;
export const OVERLAP_PRESETS = [0, 15, 30, 45, 60] as const;
export const DEFAULT_AUDITION_LEAD_SECONDS = 30;
export const MIN_VIEWPORT_SPAN_SECONDS = 60;

export type KeyMoveKind = "same" | "smooth" | "lift" | "wind" | "clash" | "unknown";
export type TransitionSeverity = "ok" | "rough" | "broken";
export type IntensityScaleMode = "stretched" | "full";
export type TransitionCheck = ReturnType<typeof transition>;

export interface KeyMoveInfo {
  kind: KeyMoveKind;
  badge: string;
  label: string;
  name: string;
  cost: number | null;
}

export interface TimelineSlot {
  index: number;
  track: PlanTrack;
  duration: number;
  /** Where local time 0:00 of this track sits on the set clock. */
  trackStart: number;
  /** Where the end of this track's audio sits on the set clock. */
  trackEnd: number;
  /** Contiguous non-overlapping display & hit-test start on the set clock. */
  slotStart: number;
  /** Contiguous non-overlapping display & hit-test end on the set clock. */
  slotEnd: number;
}

export interface TimelineTransition {
  index: number;
  fromIndex: number;
  toIndex: number;
  /** Seam on the set clock where the outgoing slot hands over to the incoming slot. */
  seamTime: number;
  overlapStart: number;
  overlapEnd: number;
  overlapSeconds: number;
  /** Local seconds on the outgoing track where the mix-out / overlap begins. */
  mixOut: number;
  /** Local seconds on the incoming track where the mix-in enters. */
  mixIn: number;
  hasExplicitMix: boolean;
  original?: PlanTransition | undefined;
}

export interface PlanTimeline {
  slots: TimelineSlot[];
  transitions: TimelineTransition[];
  totalSec: number;
  rawSec: number;
  savedSec: number;
  estimated: boolean;
  hasExplicitMix: boolean;
}

export interface LanesViewport {
  start: number;
  end: number;
}

export interface ClockTick {
  time: number;
  major: boolean;
  label: string;
}

export interface AuditionSpec {
  transitionIndex: number;
  outgoing: PlanTrack;
  incoming: PlanTrack;
  startOutgoingSeconds: number;
  cutAtSeconds: number;
  startIncomingSeconds: number;
}

function clamp(value: number, low: number, high: number): number {
  return Math.min(high, Math.max(low, value));
}

export function clampOverlap(seconds: number): number {
  if (!Number.isFinite(seconds)) return OVERLAP_BOUNDS.default;
  return Math.round(clamp(seconds, OVERLAP_BOUNDS.min, OVERLAP_BOUNDS.max));
}

export function formatClock(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const r = s % 60;
  if (h > 0) return `${h}:${String(m).padStart(2, "0")}:${String(r).padStart(2, "0")}`;
  return `${m}:${String(r).padStart(2, "0")}`;
}

export function formatClockLong(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const r = s % 60;
  if (h > 0) return `${h}h ${String(m).padStart(2, "0")}m ${String(r).padStart(2, "0")}s`;
  if (m > 0) return `${m}m ${String(r).padStart(2, "0")}s`;
  return `${r}s`;
}

/** Parse an `HH:MM` (00:00–23:59) start clock into minutes since midnight, matching `clock.rs::wall_minutes`. */
export function parseStartClock(startClock: string | null | undefined): number | null {
  if (!startClock) return null;
  const match = /^(\d{2}):(\d{2})$/.exec(startClock.trim());
  if (!match) return null;
  const h = Number(match[1]);
  const m = Number(match[2]);
  if (h > 23 || m > 59) return null;
  return h * 60 + m;
}

/** Format elapsed seconds offset from a `start_clock` as `"7:00 pm"`, matching `clock.rs::wall_time`. */
export function formatWallClock(startClock: string | null | undefined, elapsedSeconds: number): string | null {
  const baseMinutes = parseStartClock(startClock);
  if (baseMinutes === null) return null;
  const elapsedMin = Math.floor(Math.max(0, elapsedSeconds) / 60);
  const totalMinutes = (baseMinutes + elapsedMin) % 1440;
  const h24 = Math.floor(totalMinutes / 60);
  const m = totalMinutes % 60;
  const h12 = (h24 + 11) % 12 + 1;
  return `${h12}:${String(m).padStart(2, "0")} ${h24 < 12 ? "am" : "pm"}`;
}

/**
 * Strip a trailing `(Extended Mix)` or `(Original Mix)` from lane labels so
 * short track blocks show the real title before truncating. Full titles stay
 * in tooltips and the order list.
 */
export function laneTrackLabel(title: string): string {
  const stripped = title.replace(/\s*\((?:Extended|Original)\s+Mix\)\s*$/i, "").trim();
  return stripped.length > 0 ? stripped : title;
}

export function classifyKeyMove(from: string, to: string): KeyMoveInfo {
  const move = keyMove(from, to);
  if (move.cost === null) {
    return { kind: "unknown", badge: "?", label: "key unknown", name: move.name, cost: null };
  }
  switch (move.name) {
    case "same":
      return { kind: "same", badge: "=", label: "same key", name: move.name, cost: move.cost };
    case "+1":
      return { kind: "smooth", badge: "+1", label: "+1 fifth up", name: move.name, cost: move.cost };
    case "−1":
      return { kind: "smooth", badge: "−1", label: "−1 fifth down", name: move.name, cost: move.cost };
    case "relative":
      return { kind: "smooth", badge: "rel", label: "relative major/minor", name: move.name, cost: move.cost };
    case "consonant diagonal":
      return { kind: "smooth", badge: "diag", label: "consonant diagonal", name: move.name, cost: move.cost };
    case "parallel":
      return { kind: "smooth", badge: "par", label: "parallel major/minor", name: move.name, cost: move.cost };
    case "boost":
      return { kind: "lift", badge: "+2↑", label: "+2 energy lift", name: move.name, cost: move.cost };
    case "−2 · wind-down":
      return { kind: "wind", badge: "−2↓", label: "−2 wind-down", name: move.name, cost: move.cost };
    default: {
      const step = /([+−-]\d+)/.exec(move.name)?.[1];
      const badge = step ?? (move.name.includes("tritone") ? "tri" : move.name.includes("diagonal") ? "diag" : "clash");
      return { kind: "clash", badge, label: move.name, name: move.name, cost: move.cost };
    }
  }
}

export function transitionSeverity(
  check: TransitionCheck,
  moveKind: KeyMoveKind,
  recipe: Recipe | null,
): TransitionSeverity {
  if (recipe !== null && check.broken.length > 0) return "broken";
  const maxTempo = recipe?.tempo?.max_change ?? 4;
  const maxStep = recipe?.intensity?.max_step ?? 0.3;
  const roughTempo = check.change !== null && Math.abs(check.change) >= Math.min(2.5, maxTempo * 0.75);
  const roughStep = check.step !== null && Math.abs(check.step) >= Math.min(0.18, maxStep * 0.75);
  if (moveKind === "clash" || roughTempo || roughStep) return "rough";
  return "ok";
}

export interface ComputeTimelineOptions {
  /** Prefer per-track `start_seconds` returned by the service so the window and service clocks can never disagree. */
  useServiceStarts?: boolean;
}

/**
 * Honest running-time layout on one shared clock.
 *
 * When `options.useServiceStarts` is true and every track carries finite,
 * non-decreasing `start_seconds`, those figures anchor each track directly.
 * Otherwise, where a stored transition carries `mix_out_seconds` or
 * `mix_in_seconds` for the adjacent pair, those anchor the hand-over directly;
 * every other transition uses the DJ's assumed overlap (capped at 45% of the
 * shorter neighbour so short tracks never invert).
 */
export function computeTimeline(
  tracks: readonly PlanTrack[],
  storedTransitions: readonly PlanTransition[],
  overlapSeconds: number,
  options?: ComputeTimelineOptions,
): PlanTimeline {
  const n = tracks.length;
  if (n === 0) {
    return { slots: [], transitions: [], totalSec: 0, rawSec: 0, savedSec: 0, estimated: false, hasExplicitMix: false };
  }
  const assumed = clampOverlap(overlapSeconds);
  const known = tracks.flatMap(t => (t.duration && t.duration > 0 ? [t.duration] : []));
  const fallback = known.length ? known.reduce((a, b) => a + b, 0) / known.length : 300;
  const estimated = known.length !== n;
  const durations = tracks.map(t => (t.duration && t.duration > 0 ? t.duration : fallback));
  const rawSec = durations.reduce((a, b) => a + b, 0);

  const trackStarts = new Array<number>(n);
  const trackEnds = new Array<number>(n);
  const transitions: TimelineTransition[] = [];
  let anyExplicitMix = false;

  const canUseServiceStarts = Boolean(options?.useServiceStarts)
    && tracks.every((t, idx) =>
      typeof t.start_seconds === "number"
      && Number.isFinite(t.start_seconds)
      && t.start_seconds >= 0
      && (idx === 0 || t.start_seconds >= tracks[idx - 1]!.start_seconds!),
    );

  if (canUseServiceStarts) {
    for (let i = 0; i < n; i++) {
      const start = tracks[i]!.start_seconds!;
      trackStarts[i] = start;
      trackEnds[i] = start + durations[i]!;
    }
    for (let i = 0; i < n - 1; i++) {
      const a = tracks[i]!;
      const b = tracks[i + 1]!;
      const durA = durations[i]!;
      const durB = durations[i + 1]!;
      const original = storedTransitions.find(t => t.from_track === a.id && t.to_track === b.id);
      const hasExplicit = original?.mix_out_seconds != null || original?.mix_in_seconds != null;
      if (hasExplicit) anyExplicitMix = true;
      const prevSeam = i > 0 ? transitions[i - 1]!.seamTime : 0;
      const overlapStart = Math.max(trackStarts[i]!, trackStarts[i + 1]!);
      const overlapEnd = Math.min(trackEnds[i]!, trackEnds[i + 1]!);
      const overlapDur = Math.max(0, overlapEnd - overlapStart);
      const defaultMixOut = Math.max(0, durA - overlapDur);
      const mixOut = original?.mix_out_seconds != null ? clamp(original.mix_out_seconds, 0, durA) : defaultMixOut;
      const mixIn = original?.mix_in_seconds != null ? clamp(original.mix_in_seconds, 0, durB) : 0;
      const rawSeam = hasExplicit ? trackStarts[i]! + mixOut : overlapStart + overlapDur / 2;
      const seamTime = Math.max(prevSeam + Math.min(1, durA), rawSeam);
      transitions.push({
        index: i,
        fromIndex: i,
        toIndex: i + 1,
        seamTime,
        overlapStart,
        overlapEnd,
        overlapSeconds: overlapDur,
        mixOut,
        mixIn,
        hasExplicitMix: hasExplicit,
        original,
      });
    }
  } else {
    trackStarts[0] = 0;
    trackEnds[0] = durations[0]!;

    for (let i = 0; i < n - 1; i++) {
      const a = tracks[i]!;
      const b = tracks[i + 1]!;
      const durA = durations[i]!;
      const durB = durations[i + 1]!;
      const original = storedTransitions.find(t => t.from_track === a.id && t.to_track === b.id);
      const hasExplicit = original?.mix_out_seconds != null || original?.mix_in_seconds != null;
      const prevSeam = i > 0 ? transitions[i - 1]!.seamTime : 0;

      if (hasExplicit) {
        anyExplicitMix = true;
        const defaultMixOut = Math.max(0, durA - Math.min(assumed, Math.floor(durA * 0.45)));
        const mixOut = original?.mix_out_seconds != null ? clamp(original.mix_out_seconds, 0, durA) : defaultMixOut;
        const mixIn = original?.mix_in_seconds != null ? clamp(original.mix_in_seconds, 0, durB) : 0;
        const rawSeam = trackStarts[i]! + mixOut;
        const seamTime = Math.max(prevSeam + Math.min(1, durA), rawSeam);
        const nextStart = seamTime - mixIn;
        trackStarts[i + 1] = nextStart;
        trackEnds[i + 1] = nextStart + durB;
        const overlapStart = Math.max(trackStarts[i]!, Math.min(seamTime, nextStart));
        const overlapEnd = Math.min(trackEnds[i]!, trackEnds[i + 1]!);
        const overlapDur = Math.max(0, overlapEnd - overlapStart);
        transitions.push({
          index: i,
          fromIndex: i,
          toIndex: i + 1,
          seamTime,
          overlapStart,
          overlapEnd,
          overlapSeconds: overlapDur,
          mixOut,
          mixIn,
          hasExplicitMix: true,
          original,
        });
      } else {
        const ov = Math.min(assumed, Math.floor(durA * 0.45), Math.floor(durB * 0.45));
        const nextStart = trackEnds[i]! - ov;
        const seamTime = Math.max(prevSeam + Math.min(1, durA), nextStart + ov / 2);
        trackStarts[i + 1] = nextStart;
        trackEnds[i + 1] = nextStart + durB;
        transitions.push({
          index: i,
          fromIndex: i,
          toIndex: i + 1,
          seamTime,
          overlapStart: nextStart,
          overlapEnd: trackEnds[i]!,
          overlapSeconds: ov,
          mixOut: Math.max(0, durA - ov),
          mixIn: 0,
          hasExplicitMix: false,
          original,
        });
      }
    }
  }

  const lastEnd = trackEnds[n - 1]!;
  const totalSec = Math.max(1, lastEnd);
  const slots: TimelineSlot[] = tracks.map((track, i) => ({
    index: i,
    track,
    duration: durations[i]!,
    trackStart: trackStarts[i]!,
    trackEnd: trackEnds[i]!,
    slotStart: i === 0 ? 0 : transitions[i - 1]!.seamTime,
    slotEnd: i < n - 1 ? transitions[i]!.seamTime : totalSec,
  }));

  return {
    slots,
    transitions,
    totalSec,
    rawSec,
    savedSec: Math.max(0, rawSec - totalSec),
    estimated,
    hasExplicitMix: anyExplicitMix,
  };
}

export function fitViewport(totalSec: number): LanesViewport {
  return { start: 0, end: Math.max(1, totalSec) };
}

export function viewportZoom(viewport: LanesViewport, totalSec: number): number {
  const span = Math.max(1e-6, viewport.end - viewport.start);
  return Math.max(1, Math.max(1, totalSec) / span);
}

export function zoomAround(
  viewport: LanesViewport,
  totalSec: number,
  factor: number,
  anchorTime: number,
  minSpanSeconds = MIN_VIEWPORT_SPAN_SECONDS,
): LanesViewport {
  const total = Math.max(1, totalSec);
  const curSpan = Math.max(1e-6, viewport.end - viewport.start);
  const minSpan = Math.min(total, Math.max(10, minSpanSeconds));
  const nextSpan = clamp(curSpan / Math.max(0.05, factor), minSpan, total);
  if (nextSpan >= total - 1e-6) return { start: 0, end: total };
  const frac = clamp((anchorTime - viewport.start) / curSpan, 0, 1);
  let start = anchorTime - frac * nextSpan;
  let end = start + nextSpan;
  if (start < 0) {
    start = 0;
    end = nextSpan;
  } else if (end > total) {
    end = total;
    start = total - nextSpan;
  }
  return { start, end };
}

export function panBy(viewport: LanesViewport, totalSec: number, deltaSeconds: number): LanesViewport {
  const total = Math.max(1, totalSec);
  const span = Math.min(total, Math.max(1e-6, viewport.end - viewport.start));
  if (span >= total - 1e-6) return { start: 0, end: total };
  const start = clamp(viewport.start + deltaSeconds, 0, total - span);
  return { start, end: start + span };
}

export function revealRange(
  viewport: LanesViewport,
  totalSec: number,
  rangeStart: number,
  rangeEnd: number,
): LanesViewport {
  const total = Math.max(1, totalSec);
  const span = Math.min(total, Math.max(1e-6, viewport.end - viewport.start));
  if (span >= total - 1e-6) return { start: 0, end: total };
  const margin = Math.min(span * 0.08, 30);
  if (rangeStart >= viewport.start + margin && rangeEnd <= viewport.end - margin) return viewport;
  const center = (rangeStart + rangeEnd) / 2;
  const start = clamp(center - span / 2, 0, total - span);
  return { start, end: start + span };
}

export function timeToX(t: number, viewport: LanesViewport, plotLeft: number, plotWidth: number): number {
  const span = Math.max(1e-6, viewport.end - viewport.start);
  return plotLeft + ((t - viewport.start) / span) * Math.max(1, plotWidth);
}

export function xToTime(x: number, viewport: LanesViewport, plotLeft: number, plotWidth: number): number {
  const span = Math.max(1e-6, viewport.end - viewport.start);
  const frac = clamp((x - plotLeft) / Math.max(1, plotWidth), 0, 1);
  return viewport.start + frac * span;
}

const MAJOR_INTERVALS = [15, 30, 60, 120, 300, 600, 900, 1800, 3600] as const;

export function clockTicks(
  viewportStart: number,
  viewportEnd: number,
  plotWidth: number,
  startClock?: string | null,
): ClockTick[] {
  const hasWall = parseStartClock(startClock) !== null;
  const span = Math.max(1, viewportEnd - viewportStart);
  const targetMajorCount = Math.max(3, Math.floor(Math.max(100, plotWidth) / (hasWall ? 104 : 88)));
  const rawStep = span / targetMajorCount;
  const majorStep = MAJOR_INTERVALS.find(step => step >= rawStep) ?? MAJOR_INTERVALS[MAJOR_INTERVALS.length - 1]!;
  const minorStep = majorStep >= 600 ? majorStep / 2 : majorStep >= 60 ? majorStep / 2 : majorStep;

  const first = Math.ceil(viewportStart / minorStep) * minorStep;
  const ticks: ClockTick[] = [];
  for (let t = first; t <= viewportEnd + 1e-6; t += minorStep) {
    const rounded = Math.round(t);
    const major = rounded % majorStep === 0;
    const label = major ? (hasWall ? (formatWallClock(startClock, rounded) ?? formatClock(rounded)) : formatClock(rounded)) : "";
    ticks.push({ time: rounded, major, label });
  }
  return ticks;
}

export function trackIndexAtTime(timeline: PlanTimeline, t: number): number {
  const slots = timeline.slots;
  if (slots.length === 0) return -1;
  if (t <= slots[0]!.slotEnd) return 0;
  let low = 0;
  let high = slots.length - 1;
  while (low < high) {
    const mid = (low + high) >> 1;
    if (t <= slots[mid]!.slotEnd) high = mid;
    else low = mid + 1;
  }
  return low;
}

export function sampleIntensityAt(slot: TimelineSlot, t: number): number | null {
  const curve = slot.track.curve;
  if (!curve?.length) return null;
  const step = slot.track.curveStep ?? 1;
  const offset = slot.track.curveOffset ?? 0;
  const local = t - slot.trackStart - offset;
  const f = local / step;
  const k0 = clamp(Math.floor(f), 0, curve.length - 1);
  const k1 = clamp(k0 + 1, 0, curve.length - 1);
  const frac = clamp(f - k0, 0, 1);
  return curve[k0]! * (1 - frac) + curve[k1]! * frac;
}

export function nearestTransitionAtX(
  timeline: PlanTimeline,
  viewport: LanesViewport,
  x: number,
  plotLeft: number,
  plotWidth: number,
  maxPx = 10,
): number | null {
  let best: number | null = null;
  let bestDist = maxPx;
  for (const tr of timeline.transitions) {
    if (tr.seamTime < viewport.start - 1 || tr.seamTime > viewport.end + 1) continue;
    const tx = timeToX(tr.seamTime, viewport, plotLeft, plotWidth);
    const d = Math.abs(tx - x);
    if (d < bestDist) {
      bestDist = d;
      best = tr.index;
    }
  }
  return best;
}

/**
 * Downsamples a track's Intensity curve inside the visible viewport slice so
 * rendering stays O(pixels) even on 150-track, 4-hour sets, preserving local
 * peaks and breakdowns inside every pixel bucket.
 */
export function downsampleTrackCurve(
  slot: TimelineSlot,
  viewport: LanesViewport,
  plotLeft: number,
  plotWidth: number,
): [number, number][] {
  const curve = slot.track.curve;
  if (!curve?.length) return [];
  const visStart = Math.max(slot.slotStart, viewport.start);
  const visEnd = Math.min(slot.slotEnd, viewport.end);
  if (visEnd <= visStart) return [];

  const step = slot.track.curveStep ?? 1;
  const offset = slot.track.curveOffset ?? 0;
  const startVal = sampleIntensityAt(slot, visStart);
  const endVal = sampleIntensityAt(slot, visEnd);
  if (startVal === null || endVal === null) return [];

  const firstIdx = Math.max(0, Math.ceil((visStart - slot.trackStart - offset) / step));
  const lastIdx = Math.min(curve.length - 1, Math.floor((visEnd - slot.trackStart - offset) / step));
  const pxSpan = Math.max(1, timeToX(visEnd, viewport, plotLeft, plotWidth) - timeToX(visStart, viewport, plotLeft, plotWidth));
  const maxBuckets = Math.max(2, Math.floor(pxSpan / 2));

  const out: [number, number][] = [[visStart, startVal]];
  const count = lastIdx - firstIdx + 1;
  if (count <= 0) {
    out.push([visEnd, endVal]);
    return out;
  }

  if (count <= maxBuckets * 2) {
    for (let k = firstIdx; k <= lastIdx; k++) {
      const t = slot.trackStart + offset + k * step;
      if (t > visStart && t < visEnd) out.push([t, curve[k]!]);
    }
  } else {
    const bucketSize = count / maxBuckets;
    for (let b = 0; b < maxBuckets; b++) {
      const bStart = firstIdx + Math.floor(b * bucketSize);
      const bEnd = Math.min(lastIdx, firstIdx + Math.floor((b + 1) * bucketSize) - 1);
      if (bEnd < bStart) continue;
      let minIdx = bStart;
      let maxIdx = bStart;
      for (let k = bStart + 1; k <= bEnd; k++) {
        if (curve[k]! < curve[minIdx]!) minIdx = k;
        if (curve[k]! > curve[maxIdx]!) maxIdx = k;
      }
      const pair = minIdx <= maxIdx ? [minIdx, maxIdx] : [maxIdx, minIdx];
      for (const k of pair) {
        const t = slot.trackStart + offset + k * step;
        if (t > visStart && t < visEnd) {
          const prev = out[out.length - 1];
          if (!prev || Math.abs(prev[0] - t) > 1e-6) out.push([t, curve[k]!]);
        }
      }
    }
  }
  out.push([visEnd, endVal]);
  return out;
}

/**
 * The Intensity lane's scale as a plan opens: the whole 0 to 1 for version 3
 * values, which spread over it; stretched to the plan's band for version 2
 * values, which were compressed. The DJ can switch either way.
 */
export function defaultScaleMode(intensityVersion: number): IntensityScaleMode {
  return intensityVersion >= 3 ? "full" : "stretched";
}

export function intensityRange(
  tracks: readonly PlanTrack[],
  targets: readonly (number | null)[],
  mode: IntensityScaleMode,
): { low: number; high: number; ticks: number[]; clippedBelow: boolean } {
  if (mode === "full") {
    return { low: 0, high: 1, ticks: [1, 0.5, 0], clippedBelow: false };
  }
  const values: number[] = [];
  for (const t of tracks) {
    const m = t.measuredSummary ?? t.intensity;
    if (m != null && Number.isFinite(m)) values.push(m);
  }
  for (const target of targets) {
    if (target != null && Number.isFinite(target)) values.push(target);
  }
  if (!values.length) {
    return { low: 0, high: 1, ticks: [1, 0.5, 0], clippedBelow: false };
  }
  const minVal = Math.min(...values);
  const maxVal = Math.max(...values);
  // Pad slightly below the summaries and targets so breakdown dips remain
  // legible while a narrow band is spread across the lane. Version 2 values
  // were that narrow (a house Library sat at about 0.65–0.87), which is why a
  // version 2 plan opens stretched; version 3 values use the whole scale.
  let low = Math.max(0, Math.floor((minVal - 0.1) * 20) / 20);
  let high = Math.min(1, Math.ceil((maxVal + 0.06) * 20) / 20);
  if (high - low < 0.2) {
    const mid = (low + high) / 2;
    low = Math.max(0, Math.floor((mid - 0.1) * 20) / 20);
    high = Math.min(1, Math.ceil((low + 0.2) * 20) / 20);
    if (high - low < 0.2) low = Math.max(0, Number((high - 0.2).toFixed(2)));
  }
  const mid = Number(((high + low) / 2).toFixed(2));
  const ticks = [Number(high.toFixed(2)), mid, Number(low.toFixed(2))];
  return { low, high, ticks, clippedBelow: low > 0 };
}

export function bpmRange(tracks: readonly PlanTrack[]): { low: number; high: number; ticks: number[] } {
  const bpms = tracks.flatMap(t => (t.bpm && t.bpm > 0 ? [t.bpm] : []));
  if (!bpms.length) return { low: 115, high: 135, ticks: [130, 125, 120] };
  const minB = Math.min(...bpms);
  const maxB = Math.max(...bpms);
  const span = Math.max(4, maxB - minB);
  let step = span <= 8 ? 2 : span <= 20 ? 4 : span <= 40 ? 10 : 20;
  const pad = Math.max(2, step * 0.6);
  const low = Math.max(40, Math.floor(minB - pad));
  const high = Math.ceil(maxB + pad);
  const buildTicks = (s: number) => {
    const first = Math.ceil(low / s) * s;
    const out: number[] = [];
    for (let b = first; b <= high - 0.5; b += s) out.push(b);
    return out;
  };
  let ticks = buildTicks(step);
  while (ticks.length > 3) {
    step *= 2;
    ticks = buildTicks(step);
  }
  return { low, high, ticks };
}

/** DJ's own 1..5 Energy rating from the track's Library row; null when unrated. */
export function trackEnergy(track: PlanTrack): number | null {
  const rating = track.row?.rating;
  if (typeof rating === "number" && Number.isInteger(rating) && rating >= 1 && rating <= 5) {
    return rating;
  }
  return null;
}

/** Camelot pitch number (1..12) and mode (`A` minor, `B` major), or null. */
export function camelotParts(key: string): { code: string; num: number; major: boolean } | null {
  const code = toCamelot(key);
  if (!code) return null;
  const num = Number(code.slice(0, -1));
  if (!Number.isInteger(num) || num < 1 || num > 12) return null;
  return { code, num, major: code.endsWith("B") };
}

export function nextPlanTrack(tracks: readonly PlanTrack[], currentTrackId: string | null): PlanTrack | null {
  if (!tracks.length) return null;
  const startAt = currentTrackId === null ? 0 : tracks.findIndex(t => t.id === currentTrackId) + 1;
  for (let i = Math.max(0, startAt); i < tracks.length; i++) {
    if (tracks[i]!.row) return tracks[i]!;
  }
  return null;
}

export function prevPlanTrack(tracks: readonly PlanTrack[], currentTrackId: string | null): PlanTrack | null {
  if (!tracks.length) return null;
  const idx = currentTrackId === null ? -1 : tracks.findIndex(t => t.id === currentTrackId);
  if (idx <= 0) return null;
  for (let i = idx - 1; i >= 0; i--) {
    if (tracks[i]!.row) return tracks[i]!;
  }
  return null;
}

export function auditionPlan(
  tracks: readonly PlanTrack[],
  timeline: PlanTimeline,
  transitionIndex: number,
  leadSeconds = DEFAULT_AUDITION_LEAD_SECONDS,
): AuditionSpec | null {
  if (transitionIndex < 0 || transitionIndex >= tracks.length - 1) return null;
  const outgoing = tracks[transitionIndex];
  const incoming = tracks[transitionIndex + 1];
  const tr = timeline.transitions[transitionIndex];
  if (!outgoing?.row || !incoming?.row || !tr) return null;
  const cutAtSeconds = tr.mixOut;
  const startOutgoingSeconds = Math.max(0, cutAtSeconds - Math.max(0, leadSeconds));
  const startIncomingSeconds = tr.mixIn;
  return {
    transitionIndex,
    outgoing,
    incoming,
    startOutgoingSeconds,
    cutAtSeconds,
    startIncomingSeconds,
  };
}

export function setTimeForDeckPosition(slot: TimelineSlot, localSeconds: number, totalSec: number): number {
  return clamp(slot.trackStart + Math.max(0, localSeconds), 0, Math.max(1, totalSec));
}

export function deckPositionForSetTime(slot: TimelineSlot, setTime: number): number {
  return clamp(setTime - slot.trackStart, 0, slot.duration);
}
