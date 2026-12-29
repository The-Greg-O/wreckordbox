import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { getBackend } from "@/ipc/client";
import type { RowDto } from "@/ipc/types";
import { errorMessage } from "@/lib/errorMessage";
import { moveTrack, normalizeServiceProblems, type PlanTrack, type Recipe, type SetPlan } from "@/lib/setPlan";
import { measureIntensityTracks } from "@/lib/setPlanChange";
import { planTracksFromRows } from "@/lib/setPlanLanes";
import { PlaylistViewSwitch } from "./PlaylistViewSwitch";
import { SetViewBody } from "./SetViewBody";
import { measured } from "./useSetPlans";
import { useTargetRows } from "./useTargetRows";
import styles from "./SetPlanView.module.css";

const CURVE_BATCH = 6;

interface PlaylistSetData {
  criteria: Recipe;
  recipe: string | null;
  plan: SetPlan["plan"];
}

interface MeasuredCacheEntry {
  measuredSummary?: number;
  curve?: number[];
  curveOffset?: number;
  curveStep?: number;
  unchecked?: boolean;
  otherVersion?: boolean;
  measurementVersion?: number;
  needsRemeasure?: boolean;
}

export function PlaylistSetView({
  playlistId,
  playlistName,
  active,
  readOnly,
  loadedTrackId = null,
  onLoad,
  onReorder,
  onEditBlocked,
  onSwitchToList,
  onPlanFromPlaylist,
}: {
  playlistId: string;
  playlistName: string;
  active: boolean;
  readOnly: boolean;
  loadedTrackId?: string | null;
  onLoad: (row: RowDto, startSeconds?: number) => Promise<void>;
  onReorder: (playlistId: string, entryIds: readonly string[]) => Promise<boolean>;
  onEditBlocked?: (() => void) | undefined;
  onSwitchToList: () => void;
  onPlanFromPlaylist?: (() => void) | undefined;
}) {
  const { rows, failed, retry } = useTargetRows(playlistId);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [optimisticOrder, setOptimisticOrder] = useState<readonly string[] | null>(null);
  const [measurements, setMeasurements] = useState<Map<string, MeasuredCacheEntry>>(() => new Map());
  const [methodVersion, setMethodVersion] = useState<number>(3);
  const [view, setView] = useState<PlaylistSetData | null>(null);
  const [measuring, setMeasuring] = useState<{ done: number; total: number } | null>(null);
  const [measureUnavailable, setMeasureUnavailable] = useState<string | null>(null);
  const requestedRef = useRef<Set<string>>(new Set());

  useEffect(() => {
    if (!rows) return;
    let live = true;
    void getBackend()
      .then(backend => backend.setPlanRead("setplans.playlist", { playlist: playlistId }))
      .then(result => { if (live) setView(result as PlaylistSetData); })
      .catch(e => { if (live) setError(errorMessage(e)); });
    return () => { live = false; };
  }, [playlistId, rows]);

  // Reset per-playlist UI state when switching playlists.
  useEffect(() => {
    setSelectedId(null);
    setError(null);
    setOptimisticOrder(null);
  }, [playlistId]);

  // Clear optimistic order once the backend's rows settle.
  useEffect(() => {
    setOptimisticOrder(null);
  }, [rows]);

  const orderedRows = useMemo(() => {
    if (!rows) return null;
    if (!optimisticOrder) return rows.map(item => item.row);
    const byEntry = new Map(rows.map(item => [item.entryId, item.row]));
    return optimisticOrder.flatMap(id => byEntry.get(id) ?? []);
  }, [rows, optimisticOrder]);

  // Load Intensity curves progressively in small batches so playlists of hundreds of tracks stay responsive.
  const planVersion = view?.plan.intensity_version ?? view?.criteria.intensity?.version ?? null;
  useEffect(() => {
    requestedRef.current.clear();
    setMeasurements(new Map());
  }, [planVersion]);
  useEffect(() => {
    if (!orderedRows?.length || !active || !view) return;
    let live = true;
    const pending = orderedRows.filter(row => !requestedRef.current.has(row.id));
    if (!pending.length) return;

    void (async () => {
      try {
        const backend = await getBackend();
        for (let i = 0; i < pending.length && live; i += CURVE_BATCH) {
          const batch = pending.slice(i, i + CURVE_BATCH);

          const results = await Promise.all(
            batch.map(async row => {
              const base = planTracksFromRows([row])[0]!;
              const done = await measured(backend, base, row, planVersion);
              return [row.id, done] as const;
            }),
          );
          if (!live) return;
          for (const row of batch) requestedRef.current.add(row.id);
          setMeasurements(prev => {
            const next = new Map(prev);
            for (const [id, done] of results) {
              const entry: MeasuredCacheEntry = {};
              if (done.measuredSummary !== undefined) entry.measuredSummary = done.measuredSummary;
              if (done.curve !== undefined) entry.curve = done.curve;
              if (done.curveOffset !== undefined) entry.curveOffset = done.curveOffset;
              if (done.curveStep !== undefined) entry.curveStep = done.curveStep;
              if (done.unchecked !== undefined) entry.unchecked = done.unchecked;
              if (done.otherVersion !== undefined) entry.otherVersion = done.otherVersion;
              if (done.measurementVersion !== undefined) entry.measurementVersion = done.measurementVersion;
              if (done.needsRemeasure !== undefined) entry.needsRemeasure = done.needsRemeasure;
              next.set(id, entry);
            }
            return next;
          });
          const seenVer = results.find(([, d]) => d.measurementVersion !== undefined)?.[1].measurementVersion;
          if (seenVer !== undefined) setMethodVersion(seenVer);
          // Yield a frame between batches so scrolling and playback stay smooth on large playlists.
          await new Promise(resolve => requestAnimationFrame(resolve));
        }
      } catch (e) {
        if (live) setError(errorMessage(e));
      }
    })();

    return () => { live = false; };
  }, [orderedRows, active, planVersion, view]);

  const tracks = useMemo<PlanTrack[]>(() => {
    if (!orderedRows) return [];
    const base = planTracksFromRows(orderedRows);
    const scored = new Map(view?.plan.tracks.map(t => [t.id, t]));
    return base.map(t => {
      const placed = scored.get(t.id);
      const measurement = measurements.get(t.id);
      return {
        ...t, ...placed, ...measurement,
        intensity: measurement?.measuredSummary ?? placed?.intensity ?? null,
      };
    });
  }, [orderedRows, measurements, view]);

  const handleMeasure = useCallback((trackIds: string[]) => {
    if (!trackIds.length || measuring) return;
    setMeasureUnavailable(null);
    void (async () => {
      try {
        const backend = await getBackend();
        const res = await measureIntensityTracks(backend, trackIds, {
          onProgress: setMeasuring,
          onBatchDone: async batchIds => {
            if (!orderedRows) return;
            const rowById = new Map(orderedRows.map(r => [r.id, r]));
            const updates: [string, PlanTrack][] = [];
            for (const tid of batchIds) {
              const row = rowById.get(tid);
              if (!row) continue;
              const base = planTracksFromRows([row])[0]!;
              const done = await measured(backend, base, row, planVersion);
              updates.push([tid, done]);
            }
            if (!updates.length) return;
            setMeasurements(prev => {
              const next = new Map(prev);
              for (const [tid, done] of updates) {
                const entry: MeasuredCacheEntry = {};
                if (done.measuredSummary !== undefined) entry.measuredSummary = done.measuredSummary;
                if (done.curve !== undefined) entry.curve = done.curve;
                if (done.curveOffset !== undefined) entry.curveOffset = done.curveOffset;
                if (done.curveStep !== undefined) entry.curveStep = done.curveStep;
                if (done.unchecked !== undefined) entry.unchecked = done.unchecked;
                if (done.otherVersion !== undefined) entry.otherVersion = done.otherVersion;
                if (done.measurementVersion !== undefined) entry.measurementVersion = done.measurementVersion;
                if (done.needsRemeasure !== undefined) entry.needsRemeasure = done.needsRemeasure;
                next.set(tid, entry);
              }
              return next;
            });
          },
        });
        if (!res.ok) {
          if (res.unsupported) setMeasureUnavailable("Intensity measurement is not available in this build.");
          else setError(`Could not measure Intensity: ${res.message}`);
        }
      } catch (e) {
        setError(`Could not measure Intensity: ${errorMessage(e)}`);
      } finally {
        setMeasuring(null);
      }
    })();
  }, [measuring, orderedRows, planVersion]);

  const handleMove = useCallback((from: number, to: number) => {
    if (readOnly) {
      onEditBlocked?.();
      return;
    }
    if (!rows || failed || optimisticOrder) return;
    const nextIds = moveTrack(rows, from, to).map(item => item.entryId);
    setOptimisticOrder(nextIds);
    void onReorder(playlistId, nextIds).then(saved => { if (!saved) setOptimisticOrder(null); });
  }, [readOnly, onEditBlocked, rows, failed, optimisticOrder, onReorder, playlistId]);

  if (orderedRows === null) {
    return (
      <section className={styles.empty} data-testid="set-plan-view">
        {failed ? (
          <>
            <p role="alert">{failed}</p>
            <button type="button" onClick={retry}>Retry</button>
          </>
        ) : (
          <p role="status">Reading playlist…</p>
        )}
      </section>
    );
  }

  const notices = (
    <>
      {failed ? <p className={styles.notice} role="alert">{failed} <button type="button" onClick={retry}>Retry</button></p> : null}
      {error ? <p className={styles.notice} role="alert">{error} <button type="button" onClick={() => setError(null)}>Dismiss</button></p> : null}
    </>
  );

  return (
    <SetViewBody
      title={playlistName}
      headerLeading={<PlaylistViewSwitch mode="set" onChange={mode => { if (mode === "list") onSwitchToList(); }} />}
      headerActions={onPlanFromPlaylist ? (
        <button
          type="button"
          data-testid="plan-from-playlist-btn"
          title="Create a draft Set plan from this playlist"
          onClick={onPlanFromPlaylist}
        >
          Plan from playlist
        </button>
      ) : undefined}
      tracks={tracks}
      recipe={view?.recipe ? view.criteria : null}
      pins={view?.plan.pins}
      storedTransitions={view?.plan.transitions ?? []}
      planOverlapSeconds={view?.plan.overlap_seconds ?? view?.criteria.overlap_seconds ?? null}
      startClock={view?.plan.start_clock ?? view?.criteria.start_clock ?? null}
      serviceProblems={normalizeServiceProblems(view?.plan.problems)}
      intensityVersion={planVersion ?? methodVersion}
      selectedTrackId={selectedId}
      onSelectTrackId={setSelectedId}
      active={active}
      loadedTrackId={loadedTrackId}
      onLoad={onLoad}
      onMove={handleMove}
      notices={notices}
      emptyText="This playlist contains no tracks."
      onPlaybackError={setError}
      onMeasureIntensity={handleMeasure}
      measuringIntensity={measuring}
      measureUnavailable={measureUnavailable}
    />
  );
}
