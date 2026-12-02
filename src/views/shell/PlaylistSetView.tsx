import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { getBackend } from "@/ipc/client";
import type { RowDto } from "@/ipc/types";
import { errorMessage } from "@/lib/errorMessage";
import { moveTrack, type PlanTrack, type Recipe } from "@/lib/setPlan";
import { planTracksFromRows } from "@/lib/setPlanLanes";
import { PlaylistViewSwitch } from "./PlaylistViewSwitch";
import { SetViewBody } from "./SetViewBody";
import { measured } from "./useSetPlans";
import { useTargetRows } from "./useTargetRows";
import styles from "./SetPlanView.module.css";

const CURVE_BATCH = 6;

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
  recipe = null,
  linkedRecipeText,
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
  recipe?: Recipe | null;
  linkedRecipeText?: string | undefined;
  onLoad: (row: RowDto, startSeconds?: number) => Promise<void>;
  onReorder: (playlistId: string, trackIds: readonly string[]) => void;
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
  const [parsedRecipe, setParsedRecipe] = useState<Recipe | null>(null);
  const requestedRef = useRef<Set<string>>(new Set());

  useEffect(() => {
    if (!linkedRecipeText) { setParsedRecipe(null); return; }
    let live = true;
    void getBackend()
      .then(backend => backend.setPlanRead("setplans.check", { recipe: linkedRecipeText, stored: true }))
      .then(res => {
        const checked = res as { valid?: boolean; recipe?: Recipe };
        if (live && checked.valid && checked.recipe) setParsedRecipe(checked.recipe);
      })
      .catch(() => { if (live) setParsedRecipe(null); });
    return () => { live = false; };
  }, [linkedRecipeText]);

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
    if (!optimisticOrder) return rows.map(r => r.row);
    const byId = new Map<string, RowDto[]>();
    for (const item of rows) {
      const list = byId.get(item.row.id);
      if (list) list.push(item.row);
      else byId.set(item.row.id, [item.row]);
    }
    const out: RowDto[] = [];
    for (const id of optimisticOrder) {
      const next = byId.get(id)?.shift();
      if (next) out.push(next);
    }
    for (const rest of byId.values()) out.push(...rest);
    return out;
  }, [rows, optimisticOrder]);

  // Load Intensity curves progressively in small batches so playlists of hundreds of tracks stay responsive.
  const trackIdsKey = useMemo(() => orderedRows?.map(r => r.id).join(",") ?? "", [orderedRows]);
  useEffect(() => {
    if (!orderedRows?.length || !active) return;
    let live = true;
    const pending = orderedRows.filter(row => !requestedRef.current.has(row.id));
    if (!pending.length) return;

    void (async () => {
      try {
        const backend = await getBackend();
        for (let i = 0; i < pending.length && live; i += CURVE_BATCH) {
          const batch = pending.slice(i, i + CURVE_BATCH);
          for (const row of batch) requestedRef.current.add(row.id);
          const results = await Promise.all(
            batch.map(async row => {
              const base = planTracksFromRows([row])[0]!;
              const done = await measured(backend, base, row, null);
              return [row.id, done] as const;
            }),
          );
          if (!live) return;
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
  }, [trackIdsKey, orderedRows, active]);

  const tracks = useMemo<PlanTrack[]>(() => {
    if (!orderedRows) return [];
    const base = planTracksFromRows(orderedRows);
    return base.map(t => {
      const m = measurements.get(t.id);
      if (!m) return t;
      return {
        ...t,
        ...m,
        intensity: m.measuredSummary ?? null,
      };
    });
  }, [orderedRows, measurements]);

  const handleMove = useCallback((from: number, to: number) => {
    if (readOnly) {
      onEditBlocked?.();
      return;
    }
    const nextTracks = moveTrack(tracks, from, to);
    const nextIds = nextTracks.map(t => t.id);
    setOptimisticOrder(nextIds);
    onReorder(playlistId, nextIds);
  }, [readOnly, onEditBlocked, tracks, onReorder, playlistId]);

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
      recipe={recipe ?? parsedRecipe}
      storedTransitions={[]}
      intensityVersion={methodVersion}
      selectedTrackId={selectedId}
      onSelectTrackId={setSelectedId}
      active={active}
      loadedTrackId={loadedTrackId}
      onLoad={onLoad}
      onMove={handleMove}
      notices={notices}
      emptyText="This playlist contains no tracks."
      onPlaybackError={setError}
    />
  );
}
