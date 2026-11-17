import { useCallback, useEffect, useState } from "react";
import { errorMessage } from "@/lib/errorMessage";
import { getBackend } from "@/ipc/client";
import type { Backend, RowDto } from "@/ipc/types";
import type { PlanTrack, Recipe, SetPlan, SetPlanData, SetPlanListing, TrackMeasurement } from "@/lib/setPlan";

/**
 * The Library's Set plans, read while `enabled`: the shell is on and a
 * Library is open (wbx-m4v). With none open the service cannot answer, and
 * that is not the listing's failure: the tree says "No Set plans yet" rather
 * than "Set plans unavailable" behind the no-Library dialog. A failure to
 * read an open Library is still shown.
 */
export function useSetPlans(enabled: boolean) {
  const [plans, setPlans] = useState<SetPlanListing[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [selected, select] = useState<number | null>(null);
  const refresh = useCallback(async () => {
    try {
      const backend = await getBackend();
      const result = await backend.setPlanRead("setplans.list", {}) as { set_plans: SetPlanListing[] };
      setPlans(result.set_plans); setError(null);
    } catch (e) { setError(errorMessage(e)); }
  }, []);
  useEffect(() => {
    if (!enabled) { setError(null); return; }
    let live = true;
    const stops: (() => void)[] = [];
    const visible = () => { if (!document.hidden) void refresh(); };
    void getBackend().then(backend => {
      if (!live) return;
      stops.push(backend.onSetPlanBuilt(() => { void refresh(); }), backend.onLibraryReady(() => { void refresh(); }));
      void refresh();
    }).catch(e => { if (live) setError(errorMessage(e)); });
    document.addEventListener("visibilitychange", visible);
    return () => { live = false; stops.forEach(stop => stop()); document.removeEventListener("visibilitychange", visible); };
  }, [enabled, refresh]);
  return { plans, error: enabled ? error : null, selected, select, refresh };
}

export async function measured(backend: Backend, track: PlanTrack, row?: RowDto): Promise<PlanTrack> {
  const result: PlanTrack = { ...track, ...(row ? { row, duration: row.durationSec } : { problem: "Track no longer in the Library" }) };
  try {
    const shown = await backend.setPlanRead("intensity.show", { id: track.id }) as { intensity: { value: TrackMeasurement; stale: boolean; superseded: boolean } | null; audio?: string };
    const held = shown.intensity;
    // Shown as last recorded while the service has not compared it with the audio file.
    if (shown.audio === "unchecked" && held) result.unchecked = true;
    if (held && !held.stale && !held.superseded && Number.isFinite(held.value.summary?.intensity)) {
      result.measuredMean = held.value.summary!.intensity;
    }
    const curve = held && !held.stale && !held.superseded ? held.value.curve : undefined;
    if (curve?.intensity.length && curve.intensity.every(Number.isFinite) && curve.step_seconds > 0) {
      result.curve = curve.intensity; result.curveOffset = curve.offset_seconds; result.curveStep = curve.step_seconds;
    }
  } catch (e) { result.problem = `${result.problem ? `${result.problem}; ` : ""}Intensity unavailable: ${errorMessage(e)}`; }
  return result;
}

/** The track asked about again, for one whose Intensity was not checked against the audio yet. */
export function recheck(backend: Backend, track: PlanTrack): Promise<PlanTrack> {
  const again = { ...track };
  delete again.measuredMean; delete again.curve; delete again.curveOffset; delete again.curveStep; delete again.unchecked; delete again.problem;
  return measured(backend, again, track.row);
}

/** `tracks` with the measurements of `settled` (by id), order and everything else kept. */
export function withSettled(tracks: readonly PlanTrack[], settled: ReadonlyMap<string, PlanTrack>): PlanTrack[] {
  return tracks.map(track => {
    const now = settled.get(track.id);
    if (!now) return track;
    const next = { ...track };
    delete next.measuredMean; delete next.curve; delete next.curveOffset; delete next.curveStep; delete next.unchecked; delete next.problem;
    return { ...next, ...(now.measuredMean === undefined ? {} : { measuredMean: now.measuredMean }), ...(now.curve ? { curve: now.curve, curveOffset: now.curveOffset, curveStep: now.curveStep } : {}), ...(now.problem ? { problem: now.problem } : {}) };
  });
}

export async function readSetPlan(id: number): Promise<SetPlanData> {
  const backend = await getBackend();
  const stored = await backend.setPlanRead("setplans.show", { id }) as SetPlan;
  const checked = await backend.setPlanRead("setplans.check", { recipe: stored.recipe }) as { valid: boolean; recipe: Recipe; problems: { message: string }[] };
  if (!checked.valid) throw new Error(`Recipe cannot be checked: ${checked.problems.map(p => p.message).join("; ")}`);
  const pool = await backend.setPlanRows([...new Set([...stored.pool, ...stored.plan.tracks.map(t => t.id)])]);
  // Four questions at a time; the service answers each without reading audio
  // (a track it has yet to compare with its file comes back `unchecked`).
  const tracks: PlanTrack[] = [];
  for (let i = 0; i < stored.plan.tracks.length; i += 4) {
    tracks.push(...await Promise.all(stored.plan.tracks.slice(i, i + 4).map(t => measured(backend, t, pool.find(r => r.id === t.id)))));
  }
  return { stored, recipe: checked.recipe, tracks, pool };
}
