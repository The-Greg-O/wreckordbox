import type { Backend, SetPlanChangeCommand } from "@/ipc/types";
import { errorMessage } from "./errorMessage";
import type { PlanTrack, SetPlan, SetPlanData } from "./setPlan";

export const NOT_AVAILABLE_MESSAGE = "Not available in this build";

/**
 * True when an error means the running service or shell does not implement this
 * Set plan write command yet (e.g. an older backend build).
 */
export function isUnsupportedSetPlanCommand(error: unknown): boolean {
  if (error && typeof error === "object") {
    const detail = (error as { detail?: unknown }).detail;
    if (detail === "unknown_command") return true;
  }
  const msg = errorMessage(error);
  return /unknown[_ ]command|not implemented|not available in this build|command .* not found|is not a function/i.test(msg);
}

/**
 * Merge an updated `SetPlan` returned by `setplans.edit` with the already-loaded
 * `RowDto`s and Intensity measurements from `previousTracks` and `current.pool`,
 * so curves and track metadata stay intact without re-fetching.
 */
export function reconcileSavedPlan(
  current: SetPlanData,
  previousTracks: readonly PlanTrack[],
  updated: SetPlan,
): { data: SetPlanData; tracks: PlanTrack[] } {
  const prevById = new Map(previousTracks.map(t => [t.id, t]));
  const poolById = new Map(current.pool.map(r => [r.id, r]));

  const tracks: PlanTrack[] = updated.plan.tracks.map(t => {
    const prev = prevById.get(t.id);
    if (prev) {
      return {
        ...prev,
        ...t,
        // Keep hydrated row and Measurement fields from the current session.
        ...(prev.row !== undefined ? { row: prev.row } : {}),
        ...(prev.duration !== undefined ? { duration: prev.duration } : {}),
        ...(prev.measuredSummary !== undefined ? { measuredSummary: prev.measuredSummary } : {}),
        ...(prev.curve !== undefined ? { curve: prev.curve } : {}),
        ...(prev.curveOffset !== undefined ? { curveOffset: prev.curveOffset } : {}),
        ...(prev.curveStep !== undefined ? { curveStep: prev.curveStep } : {}),
        ...(prev.unchecked !== undefined ? { unchecked: prev.unchecked } : {}),
        ...(prev.otherVersion !== undefined ? { otherVersion: prev.otherVersion } : {}),
        ...(prev.measurementVersion !== undefined ? { measurementVersion: prev.measurementVersion } : {}),
        ...(prev.needsRemeasure !== undefined ? { needsRemeasure: prev.needsRemeasure } : {}),
        ...(prev.problem !== undefined ? { problem: prev.problem } : {}),
      };
    }
    const row = poolById.get(t.id);
    return row ? { ...t, row, duration: row.durationSec } : { ...t };
  });

  return {
    data: { ...current, stored: updated, tracks },
    tracks,
  };
}

export type SaveOrderResult =
  | { kind: "saved"; data: SetPlanData; tracks: PlanTrack[] }
  | { kind: "fallback"; tracks: PlanTrack[] }
  | { kind: "error"; message: string };

/**
 * Persist a reordered Set plan via `setPlanChange("setplans.edit", { id, order })`
 * when supported; fall back cleanly to local what-if edits when the backend
 * does not offer `setplans.edit` yet.
 */
export async function saveSetPlanOrder(
  backend: Pick<Backend, "setPlanChange">,
  id: number,
  currentData: SetPlanData,
  nextTracks: readonly PlanTrack[],
  undo = false,
): Promise<SaveOrderResult> {
  if (typeof backend.setPlanChange !== "function") {
    return { kind: "fallback", tracks: [...nextTracks] };
  }
  try {
    const updated = await backend.setPlanChange("setplans.edit", {
      id,
      expected_run: currentData.stored.run,
      source: { kind: "dj", name: "dj" },
      ...(undo ? { undo: true } : { order: nextTracks.map(t => t.id) }),
    }) as SetPlan;
    const merged = reconcileSavedPlan(currentData, nextTracks, updated);
    return { kind: "saved", data: merged.data, tracks: merged.tracks };
  } catch (err) {
    if (isUnsupportedSetPlanCommand(err)) {
      return { kind: "fallback", tracks: [...nextTracks] };
    }
    return { kind: "error", message: errorMessage(err) };
  }
}

export type SetPlanChangeResult<T = unknown> =
  | { ok: true; value: T }
  | { ok: false; unsupported: boolean; message: string };

/**
 * Call a Set plan mutation command, translating missing/unimplemented service
 * commands into a clean "Not available in this build" result.
 */
export async function runSetPlanChange<T = unknown>(
  backend: Pick<Backend, "setPlanChange">,
  command: SetPlanChangeCommand,
  args: Record<string, unknown>,
): Promise<SetPlanChangeResult<T>> {
  if (typeof backend.setPlanChange !== "function") {
    return { ok: false, unsupported: true, message: NOT_AVAILABLE_MESSAGE };
  }
  try {
    const omitSource = command === "setplans.to_playlist" || command === "intensity.measure";
    const value = await backend.setPlanChange(command, omitSource
      ? args : { ...args, source: { kind: "dj", name: "dj" } }) as T;
    return { ok: true, value };
  } catch (err) {
    if (isUnsupportedSetPlanCommand(err)) {
      return { ok: false, unsupported: true, message: NOT_AVAILABLE_MESSAGE };
    }
    return { ok: false, unsupported: false, message: errorMessage(err) };
  }
}

/**
 * Measure Intensity for the named tracks in small batches so the view can
 * report progress and redraw curves as soon as they finish.
 */
export async function measureIntensityTracks(
  backend: Pick<Backend, "setPlanChange">,
  trackIds: readonly string[],
  options?: {
    force?: boolean;
    batchSize?: number;
    onProgress?: (progress: { done: number; total: number }) => void;
    onBatchDone?: (batchIds: readonly string[]) => Promise<void> | void;
  },
): Promise<SetPlanChangeResult<void>> {
  const unique = [...new Set(trackIds)];
  if (unique.length === 0) return { ok: true, value: undefined };
  const batchSize = Math.max(1, options?.batchSize ?? 4);
  let done = 0;
  options?.onProgress?.({ done: 0, total: unique.length });
  for (let i = 0; i < unique.length; i += batchSize) {
    const batch = unique.slice(i, i + batchSize);
    const res = await runSetPlanChange(backend, "intensity.measure", {
      ids: batch,
      ...(options?.force ? { force: true } : {}),
    });
    if (!res.ok) return res;
    done += batch.length;
    await options?.onBatchDone?.(batch);
    options?.onProgress?.({ done, total: unique.length });
  }
  return { ok: true, value: undefined };
}
