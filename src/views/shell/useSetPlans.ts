import { useCallback, useEffect, useMemo, useState } from "react";
import { errorMessage } from "@/lib/errorMessage";
import { getBackend } from "@/ipc/client";
import type { Backend, RowDto } from "@/ipc/types";
import { planIntensityVersion, type PlanTrack, type Recipe, type SetPlan, type SetPlanData, type SetPlanListing, type TrackMeasurement } from "@/lib/setPlan";

const PLANNED_KEY = "rbl.plannedPlaylists";

interface LinkedPlaylistEntry {
  playlist_id: string;
  plan_id?: number;
  recipe?: string;
}

function loadSessionLinked(): string[] {
  try {
    const raw = sessionStorage.getItem(PLANNED_KEY);
    const parsed: unknown = raw ? JSON.parse(raw) : [];
    return Array.isArray(parsed) ? parsed.filter((x): x is string => typeof x === "string") : [];
  } catch {
    return [];
  }
}

function saveSessionLinked(ids: readonly string[]): void {
  try {
    sessionStorage.setItem(PLANNED_KEY, JSON.stringify([...new Set(ids)]));
  } catch { /* ignore storage errors */ }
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
  const [sessionLinked, setSessionLinked] = useState<string[]>(() => loadSessionLinked());
  const [error, setError] = useState<string | null>(null);
  const [selected, select] = useState<number | null>(null);
  const refresh = useCallback(async () => {
    try {
      const backend = await getBackend();
      const result = await backend.setPlanRead("setplans.list", {}) as {
        set_plans: SetPlanListing[];
        linked_playlists?: LinkedPlaylistEntry[];
      };
      setPlans(result.set_plans);
      if (Array.isArray(result.linked_playlists)) setServiceLinked(result.linked_playlists);
      setError(null);
    } catch (e) { setError(errorMessage(e)); }
  }, []);
  const recordLinkedPlaylist = useCallback((playlistId: string) => {
    setSessionLinked(prev => {
      if (prev.includes(playlistId)) return prev;
      const next = [...prev, playlistId];
      saveSessionLinked(next);
      return next;
    });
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
  const plannedPlaylistIds = useMemo(() => {
    const ids = new Set<string>(sessionLinked);
    for (const entry of serviceLinked) ids.add(entry.playlist_id);
    return ids;
  }, [sessionLinked, serviceLinked]);
  const linkedRecipes = useMemo(() => {
    const map = new Map<string, string>();
    for (const entry of serviceLinked) {
      if (entry.recipe) map.set(entry.playlist_id, entry.recipe);
    }
    return map;
  }, [serviceLinked]);
  return { plans, error: enabled ? error : null, selected, select, refresh, plannedPlaylistIds, linkedRecipes, recordLinkedPlaylist };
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
