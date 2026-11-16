import { useCallback, useEffect, useState } from "react";
import { errorMessage } from "@/lib/errorMessage";
import { getBackend } from "@/ipc/client";
import type { Backend, RowDto } from "@/ipc/types";
import type { PlanTrack, Recipe, SetPlan, SetPlanData, SetPlanListing, TrackMeasurement } from "@/lib/setPlan";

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
    if (!enabled) return;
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
  return { plans, error, selected, select, refresh };
}

export async function measured(backend: Backend, track: PlanTrack, row?: RowDto): Promise<PlanTrack> {
  const result: PlanTrack = { ...track, ...(row ? { row, duration: row.durationSec } : { problem: "Track no longer in the Library" }) };
  try {
    const shown = await backend.setPlanRead("intensity.show", { id: track.id }) as { intensity: { value: TrackMeasurement; stale: boolean; superseded: boolean } | null };
    const held = shown.intensity;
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

export async function readSetPlan(id: number): Promise<SetPlanData> {
  const backend = await getBackend();
  const stored = await backend.setPlanRead("setplans.show", { id }) as SetPlan;
  const checked = await backend.setPlanRead("setplans.check", { recipe: stored.recipe }) as { valid: boolean; recipe: Recipe; problems: { message: string }[] };
  if (!checked.valid) throw new Error(`Recipe cannot be checked: ${checked.problems.map(p => p.message).join("; ")}`);
  const pool = await backend.setPlanRows([...new Set([...stored.pool, ...stored.plan.tracks.map(t => t.id)])]);
  // Keep at most four fingerprint reads in flight; no measuring or writing.
  const tracks: PlanTrack[] = [];
  for (let i = 0; i < stored.plan.tracks.length; i += 4) {
    tracks.push(...await Promise.all(stored.plan.tracks.slice(i, i + 4).map(t => measured(backend, t, pool.find(r => r.id === t.id)))));
  }
  return { stored, recipe: checked.recipe, tracks, pool };
}
