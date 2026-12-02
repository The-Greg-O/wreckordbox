import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { errorMessage } from "@/lib/errorMessage";
import { getBackend } from "@/ipc/client";
import { useEventCallback } from "@/store/useEventCallback";
import type { Backend, RowDto, SetPlanBuiltEvent } from "@/ipc/types";
import { planIntensityVersion, type PlanTrack, type Recipe, type SetPlan, type SetPlanData, type SetPlanListing, type TrackMeasurement } from "@/lib/setPlan";

interface LinkedPlaylistEntry {
  playlist_id: string;
  plan_id: number;
}

/**
 * The Library's Set plans, read while `enabled`: the shell is on and a
 * Library is open (wbx-m4v). With none open the service cannot answer, and
 * that is not the listing's failure: the tree hides the group rather than
 * showing "Set plans unavailable" behind the no-Library dialog. A failure to
 * read an open Library is still shown.
 */
export function useSetPlans(enabled: boolean) {
  const [plans, setPlans] = useState<SetPlanListing[]>([]);
  const [serviceLinked, setServiceLinked] = useState<LinkedPlaylistEntry[]>([]);
  const request = useRef(0);
  const [error, setError] = useState<string | null>(null);
  const [selected, select] = useState<number | null>(null);
  const [announcement, announce] = useState<{ id: number; name: string } | null>(null);
  const announceBuild = useEventCallback((event?: SetPlanBuiltEvent) => {
    if (selected && event?.created_by_agent && event.id && event.id !== selected && event.name) {
      announce({ id: event.id, name: event.name });
    }
  });
  useEffect(() => {
    if (!announcement) return undefined;
    const timer = setTimeout(() => announce(null), 10000);
    return () => clearTimeout(timer);
  }, [announcement]);
  const refresh = useCallback(async () => {
    const current = ++request.current;
    try {
      const backend = await getBackend();
      const result = await backend.setPlanRead("setplans.list", {}) as {
        set_plans: SetPlanListing[];
        linked_playlists?: LinkedPlaylistEntry[];
      };
      if (current !== request.current) return;
      setPlans(result.set_plans);
      select(id => id && !result.set_plans.some(p => p.id === id) ? null : id);
      setServiceLinked(result.linked_playlists ?? []);
      setError(null);
    } catch (e) { if (current === request.current) setError(errorMessage(e)); }
  }, []);
  useEffect(() => {
    if (!enabled) { setError(null); return; }
    let live = true;
    const stops: (() => void)[] = [];
    const visible = () => { if (!document.hidden) void refresh(); };
    void getBackend().then(backend => {
      if (!live) return;
      stops.push(backend.onSetPlanBuilt(event => { announceBuild(event); void refresh(); }), backend.onLibraryReady(() => { void refresh(); }), backend.onLibraryChanged(() => { void refresh(); }));
      void refresh();
    }).catch(e => { if (live) setError(errorMessage(e)); });
    document.addEventListener("visibilitychange", visible);
    return () => { live = false; stops.forEach(stop => stop()); document.removeEventListener("visibilitychange", visible); };
  }, [enabled, refresh, announceBuild]);
  const plannedPlaylistIds = useMemo(() => new Set(serviceLinked.map(p => p.playlist_id)), [serviceLinked]);
  const savedPlanIds = useMemo(() => new Set(serviceLinked.map(p => p.plan_id)), [serviceLinked]);
  const savedPlaylistByPlanId = useMemo(() => {
    const map = new Map<number, string>();
    for (const entry of serviceLinked) {
      if (!map.has(entry.plan_id)) map.set(entry.plan_id, entry.playlist_id);
    }
    return map;
  }, [serviceLinked]);
  return { plans, announcement: enabled && selected && selected !== announcement?.id ? announcement : null, error: enabled ? error : null, selected, select, refresh, plannedPlaylistIds, savedPlanIds, savedPlaylistByPlanId };
}

interface IntensityShown {
  intensity: { value: TrackMeasurement; stale: boolean; superseded: boolean } | null;
  audio?: string;
  /** The method version the service measures with. */
  method_version?: number;
  /** The track's current Measurement is of an older method version and waits to be measured again. */
  needs_remeasure?: boolean;
}

/** What `measured` puts on a track, and `recheck` and `withSettled` take off again before asking anew. */
const MEASURED = ["measuredSummary", "curve", "curveOffset", "curveStep", "unchecked", "otherVersion", "measurementVersion", "needsRemeasure", "problem"] as const;
function unmeasured(track: PlanTrack): PlanTrack {
  const next = { ...track };
  for (const key of MEASURED) delete next[key];
  return next;
}

async function ask(backend: Backend, track: PlanTrack, row: RowDto | undefined, planVersion: number | null): Promise<{ track: PlanTrack; methodVersion: number | null }> {
  const result: PlanTrack = { ...track, ...(row ? { row, duration: row.durationSec } : { problem: "Track no longer in the Library" }) };
  let methodVersion: number | null = null;
  try {
    const shown = await backend.setPlanRead("intensity.show", { id: track.id }) as IntensityShown;
    if (Number.isFinite(shown.method_version)) methodVersion = shown.method_version!;
    if (shown.needs_remeasure) result.needsRemeasure = true;
    const held = shown.intensity;
    // Shown as last recorded while the service has not compared it with the audio file.
    if (shown.audio === "unchecked" && held) result.unchecked = true;
    const current = held && !held.stale && !held.superseded ? held.value : undefined;
    const version = current?.method?.version;
    if (current && version !== undefined) result.measurementVersion = version;
    // Numbers of two method versions are never mixed: a Measurement of another
    // version than the plan's leaves the plan's own value, and gives no curve.
    // A plan with no version of its own takes the service's current one.
    const wanted = planVersion ?? methodVersion;
    if (current && wanted !== null && version !== wanted) result.otherVersion = true;
    else if (current) {
      if (Number.isFinite(current.summary?.intensity)) result.measuredSummary = current.summary!.intensity;
      const curve = current.curve;
      if (curve?.intensity.length && curve.intensity.every(Number.isFinite) && curve.step_seconds > 0) {
        result.curve = curve.intensity; result.curveOffset = curve.offset_seconds; result.curveStep = curve.step_seconds;
      }
    }
  } catch (e) { result.problem = `${result.problem ? `${result.problem}; ` : ""}Intensity unavailable: ${errorMessage(e)}`; }
  return { track: result, methodVersion };
}

/**
 * `track` with its current Measurement, for a plan whose Intensity values are
 * of method version `planVersion` (null: the service's current version, for a
 * plan with no Intensity values of its own). A Measurement of another version is not
 * taken (`otherVersion`): the track keeps the value it came with.
 */
export async function measured(backend: Backend, track: PlanTrack, row: RowDto | undefined, planVersion: number | null): Promise<PlanTrack> {
  return (await ask(backend, track, row, planVersion)).track;
}

/** The track asked about again, for one whose Intensity was not checked against the audio yet. */
export function recheck(backend: Backend, track: PlanTrack, planVersion: number | null): Promise<PlanTrack> {
  return measured(backend, unmeasured(track), track.row, planVersion);
}

/** `tracks` with the measurements of `settled` (by id), order and everything else kept. */
export function withSettled(tracks: readonly PlanTrack[], settled: ReadonlyMap<string, PlanTrack>): PlanTrack[] {
  return tracks.map(track => {
    const now = settled.get(track.id);
    if (!now) return track;
    const next: Record<string, unknown> = { ...unmeasured(track) };
    for (const key of MEASURED) if (key !== "unchecked" && now[key] !== undefined) next[key] = now[key];
    return next as unknown as PlanTrack;
  });
}

export async function readSetPlan(id: number): Promise<SetPlanData> {
  const backend = await getBackend();
  const stored = await backend.setPlanRead("setplans.show", { id }) as SetPlan;
  // `stored`: the Recipe of a plan already built, read as written. Without it a
  // Recipe not marked with the current Intensity version is refused, and no
  // plan built under an older version would open.
  const checked = await backend.setPlanRead("setplans.check", { recipe: stored.recipe, stored: true }) as { valid: boolean; recipe: Recipe; problems: { message: string }[] };
  if (!checked.valid) throw new Error(`Recipe cannot be checked: ${checked.problems.map(p => p.message).join("; ")}`);
  const pool = await backend.setPlanRows([...new Set([...stored.pool, ...stored.plan.tracks.map(t => t.id)])]);
  const planVersion = planIntensityVersion(stored);
  // Four questions at a time; the service answers each without reading audio
  // (a track it has yet to compare with its file comes back `unchecked`).
  const tracks: PlanTrack[] = [];
  let methodVersion: number | null = null;
  for (let i = 0; i < stored.plan.tracks.length; i += 4) {
    const answers = await Promise.all(stored.plan.tracks.slice(i, i + 4).map(t => ask(backend, t, pool.find(r => r.id === t.id), planVersion)));
    for (const answer of answers) { tracks.push(answer.track); methodVersion ??= answer.methodVersion; }
  }
  return { stored, recipe: checked.recipe, tracks, pool, methodVersion };
}

/**
 * Fast incremental refresh for an already-open Set plan after an external edit:
 * calls `setplans.show` directly, reuses the parsed Recipe when unchanged, and
 * reuses already-loaded rows and Intensity curves so the view redraws in one
 * roundtrip instead of re-reading every track's curve.
 */
export async function refreshSetPlan(
  id: number,
  held: SetPlanData,
  heldTracks: readonly PlanTrack[],
  onOrder: (data: SetPlanData) => void,
): Promise<SetPlanData | null> {
  const backend = await getBackend();
  const stored = await backend.setPlanRead("setplans.show", { id }) as SetPlan;
  const sameRun = stored.run !== undefined && stored.run === held.stored.run;
  const sameName = stored.name === held.stored.name;
  const sameOrder = stored.plan.tracks.length === held.stored.plan.tracks.length
    && stored.plan.tracks.every((t, i) => t.id === held.stored.plan.tracks[i]?.id);
  const sameProblems = JSON.stringify(stored.plan.problems ?? stored.problems ?? null)
    === JSON.stringify(held.stored.plan.problems ?? held.stored.problems ?? null);
  if (sameRun && sameName && sameOrder && sameProblems) return null;

  let recipe = held.recipe;
  if (stored.recipe !== held.stored.recipe) {
    const checked = await backend.setPlanRead("setplans.check", { recipe: stored.recipe, stored: true }) as {
      valid: boolean; recipe: Recipe; problems: { message: string }[];
    };
    if (!checked.valid) throw new Error(`Recipe cannot be checked: ${checked.problems.map(p => p.message).join("; ")}`);
    recipe = checked.recipe;
  }

  const poolById = new Map(held.pool.map(r => [r.id, r]));
  const neededIds = [...new Set([...stored.pool, ...stored.plan.tracks.map(t => t.id)])];
  const missingRowIds = neededIds.filter(tid => !poolById.has(tid));
  if (missingRowIds.length > 0) {
    const fetchedRows = await backend.setPlanRows(missingRowIds);
    for (const r of fetchedRows) poolById.set(r.id, r);
  }
  const pool = neededIds.flatMap(tid => {
    const r = poolById.get(tid);
    return r ? [r] : [];
  });

  const planVersion = planIntensityVersion(stored);
  const prevVersion = planIntensityVersion(held.stored);
  const prevById = new Map(heldTracks.map(t => [t.id, t]));
  const toFetch: { index: number; track: PlanTrack; row: RowDto | undefined }[] = [];
  const tracks: PlanTrack[] = stored.plan.tracks.map((t, index) => {
    const prev = prevById.get(t.id);
    const row = poolById.get(t.id) ?? prev?.row;
    if (prev && prevVersion === planVersion && !prev.unchecked && !prev.problem
      && (prev.curve?.length || prev.otherVersion || prev.measuredSummary !== undefined)) {
      return {
        ...t,
        ...(row ? { row, duration: row.durationSec } : {}),
        ...(prev.measuredSummary !== undefined ? { measuredSummary: prev.measuredSummary } : {}),
        ...(prev.curve !== undefined ? { curve: prev.curve } : {}),
        ...(prev.curveOffset !== undefined ? { curveOffset: prev.curveOffset } : {}),
        ...(prev.curveStep !== undefined ? { curveStep: prev.curveStep } : {}),
        ...(prev.otherVersion !== undefined ? { otherVersion: prev.otherVersion } : {}),
        ...(prev.measurementVersion !== undefined ? { measurementVersion: prev.measurementVersion } : {}),
        ...(prev.needsRemeasure !== undefined ? { needsRemeasure: prev.needsRemeasure } : {}),
      };
    }
    toFetch.push({ index, track: t, row });
    return { ...t, ...(row ? { row, duration: row.durationSec } : {}) };
  });

  // Publish the revision before fetching audio measurements for newly joined tracks.
  // Keep the intermediate array immutable while each batch completes.
  if (toFetch.length) onOrder({ stored, recipe, tracks: [...tracks], pool, methodVersion: held.methodVersion });
  let methodVersion = held.methodVersion;
  for (let i = 0; i < toFetch.length; i += 4) {
    const batch = toFetch.slice(i, i + 4);
    const answers = await Promise.all(batch.map(item => ask(backend, item.track, item.row, planVersion)));
    for (let j = 0; j < batch.length; j++) {
      tracks[batch[j]!.index] = answers[j]!.track;
      methodVersion ??= answers[j]!.methodVersion;
    }
  }
  return { stored, recipe, tracks, pool, methodVersion };
}
