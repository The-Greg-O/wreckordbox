import { useCallback, useEffect, useRef, useState } from "react";
import { errorMessage } from "@/lib/errorMessage";
import { getBackend } from "@/ipc/client";
import type { RowDto } from "@/ipc/types";
import {
  movedCount,
  moveTrack,
  normalizeServiceProblems,
  olderVersionNotice,
  planIntensityVersion,
  remeasureNotice,
  trackProblems,
  uncheckedTracks,
  waitingRemeasureTrackIds,
  type PlanTrack,
  type SetPlanData,
} from "@/lib/setPlan";
import { measureIntensityTracks, saveSetPlanOrder } from "@/lib/setPlanChange";
import { SetViewBody } from "./SetViewBody";
import { measured, readSetPlan, recheck, refreshSetPlan, withSettled } from "./useSetPlans";
import styles from "./SetPlanView.module.css";

const NO_TRACKS: PlanTrack[] = [];

export interface PlanDraft {
  data: SetPlanData;
  tracks: PlanTrack[];
  selected: string | null;
  undoTracks?: PlanTrack[] | null;
  unsavedLocal?: boolean;
}

export function SetPlanView({
  id,
  planName,
  planRun,
  active,
  listingError,
  onRetry,
  onLoad,
  drafts,
  loadedTrackId = null,
}: {
  id: number;
  planRun?: number | undefined;
  planName?: string | undefined;
  active: boolean;
  listingError: string | null;
  onRetry: () => Promise<void>;
  onLoad: (row: RowDto, startSeconds?: number) => Promise<void>;
  drafts: Map<number, PlanDraft>;
  loadedTrackId?: string | null;
}) {
  const [draft, setDraft] = useState<PlanDraft | null>(() => drafts.get(id) ?? null);
  const [error, setError] = useState<string | null>(null);
  const [attempt, retry] = useState(0);
  const [swap, setSwap] = useState(false);
  const [busy, setBusy] = useState(false);
  const [filter, setFilter] = useState("");
  const [measuring, setMeasuring] = useState<{ done: number; total: number } | null>(null);
  const [measureUnavailable, setMeasureUnavailable] = useState<string | null>(null);
  const busyRef = useRef(busy);
  busyRef.current = busy;
  const refreshNumber = useRef(0);
  useEffect(() => () => { refreshNumber.current++; }, [id]);

  const applyExternalRefresh = useCallback(async () => {
    const held = drafts.get(id);
    if (!held || busyRef.current) return;
    const request = refreshNumber.current;
    const publish = (data: SetPlanData) => {
      if (request !== refreshNumber.current || busyRef.current) return;
      const latest = drafts.get(id);
      if ((latest?.data.stored.run ?? 0) > (data.stored.run ?? 0)) return;
      const selected = latest?.selected && data.tracks.some(t => t.id === latest.selected) ? latest.selected : null;
      const next = { data, tracks: data.tracks, selected };
      drafts.set(id, next);
      setDraft(next);
    };
    try {
      const updated = await refreshSetPlan(id, held.data, held.tracks, publish);
      if (updated) publish(updated);
    } catch (e) {
      if (request === refreshNumber.current) setError(errorMessage(e));
    }
  }, [id, drafts]);

  useEffect(() => {
    const held = drafts.get(id);
    if (!id || busy) return;
    if (held && (planRun ?? 0) <= (held.data.stored.run ?? 0)) return;
    if (held) {
      void applyExternalRefresh();
      return;
    }
    let live = true;
    setError(null);
    void readSetPlan(id).then(data => {
      if (!live) return;
      const next: PlanDraft = { data, tracks: data.tracks, selected: null };
      drafts.set(id, next);
      setDraft(next);
    }).catch(e => { if (live) setError(errorMessage(e)); });
    return () => { live = false; };
  }, [id, drafts, attempt, planRun, busy, applyExternalRefresh]);

  // Listen directly to service set-plan events so external edits redraw right away,
  // preserving selection, scroll position, and zoom without waiting for setplans.list.
  useEffect(() => {
    if (!id) return undefined;
    let live = true;
    let stop: (() => void) | undefined;
    void getBackend().then(backend => {
      if (!live) return;
      stop = backend.onSetPlanBuilt(event => {
        if (!live || busyRef.current) return;
        if (event?.id !== undefined && event.id !== id) return;
        void applyExternalRefresh();
      });
    }).catch(() => undefined);
    return () => { live = false; stop?.(); };
  }, [id, applyExternalRefresh]);

  const tracks = draft?.tracks ?? NO_TRACKS;
  const ownVersion = draft ? planIntensityVersion(draft.data.stored) : null;
  const intensityVersion = ownVersion ?? draft?.data.methodVersion ?? 2;

  const unchecked = uncheckedTracks(tracks);
  const uncheckedKey = unchecked.map(t => t.id).join(" ");
  useEffect(() => {
    if (!uncheckedKey || !active || busy) return;
    let live = true;
    let wait = 2000;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const ask = async () => {
      if (!live) return;
      const settled = new Map<string, PlanTrack>();
      try {
        const backend = await getBackend();
        for (const track of uncheckedTracks(drafts.get(id)?.tracks ?? [])) {
          const now = await recheck(backend, track, intensityVersion);
          if (!live) return;
          if (!now.unchecked) settled.set(track.id, now);
        }
      } catch { /* asked again below */ }
      const held = drafts.get(id);
      if (!live || !held) return;
      if (settled.size) {
        const next: PlanDraft = {
          ...held,
          data: { ...held.data, tracks: withSettled(held.data.tracks, settled) },
          tracks: withSettled(held.tracks, settled),
        };
        drafts.set(id, next);
        setDraft(next);
        if (!next.tracks.some(t => t.unchecked)) return;
      }
      wait = Math.min(wait * 1.5, 15000);
      timer = setTimeout(() => { void ask(); }, wait);
    };
    timer = setTimeout(() => { void ask(); }, wait);
    return () => { live = false; clearTimeout(timer); };
  }, [uncheckedKey, active, id, drafts, intensityVersion, busy]);

  const update = useCallback((next: PlanDraft) => {
    drafts.set(id, next);
    setDraft(next);
  }, [drafts, id]);

  const selected = tracks.find(t => t.id === draft?.selected);
  const selectedAt = tracks.findIndex(t => t.id === draft?.selected);
  const moved = draft ? movedCount(draft.data.tracks, tracks) : 0;

  const commitOrder = useCallback((
    base: PlanDraft,
    nextTracks: PlanTrack[],
    nextSelected: string | null,
    undoSlot: PlanTrack[] | null,
  ) => {
    const optimistic: PlanDraft = {
      ...base,
      tracks: nextTracks,
      selected: nextSelected,
      undoTracks: undoSlot,
    };
    setBusy(true);
    update(optimistic);
    return (async () => {
      try {
        const backend = await getBackend();
        const result = await saveSetPlanOrder(backend, id, base.data, nextTracks, undoSlot === null);
        const latest = drafts.get(id);
        // Only an answer to the order still on screen is applied: the DJ may
        // have reset or moved again while the save was on its way.
        if (!latest || latest.data !== base.data || latest.tracks !== nextTracks) return;
        if (result.kind === "saved") {
          update({
            ...latest,
            data: result.data,
            tracks: result.tracks,
            unsavedLocal: false,
          });
        } else if (result.kind === "fallback") {
          update({
            ...latest,
            tracks: result.tracks,
            unsavedLocal: true,
          });
        } else {
          update(base);
          setError(`Could not save Set plan order: ${result.message}`);
        }
      } catch (e) {
        if (drafts.get(id) === optimistic) update(base);
        setError(`Could not save Set plan order: ${errorMessage(e)}`);
      } finally {
        setBusy(false);
      }
    })();
  }, [drafts, id, update]);

  const handleMove = useCallback((from: number, to: number) => {
    if (!draft || busy) return;
    const nextTracks = moveTrack(tracks, from, to);
    void commitOrder(draft, nextTracks, draft.selected, tracks);
  }, [draft, tracks, commitOrder, busy]);

  const handleUndo = useCallback(() => {
    if (!draft?.undoTracks || busy) return;
    const targetTracks = draft.undoTracks;
    const nextSel = draft.selected && targetTracks.some(t => t.id === draft.selected) ? draft.selected : null;
    if (draft.unsavedLocal) {
      update({ ...draft, tracks: targetTracks, selected: nextSel, undoTracks: null });
      return;
    }
    void commitOrder(draft, targetTracks, nextSel, null);
  }, [draft, update, commitOrder, busy]);

  const handleReset = useCallback(() => {
    if (!draft || busy) return;
    update({ ...draft, tracks: draft.data.tracks, undoTracks: tracks, unsavedLocal: false });
  }, [draft, tracks, update, busy]);

  const replace = async (row: RowDto) => {
    if (!draft || selectedAt < 0) return;
    const inPlan = tracks.findIndex(t => t.id === row.id);
    if (inPlan >= 0) {
      const next = [...tracks];
      [next[selectedAt], next[inPlan]] = [next[inPlan]!, next[selectedAt]!];
      await commitOrder(draft, next, draft.selected, tracks);
      setSwap(false);
      return;
    }
    setBusy(true);
    try {
      const backend = await getBackend();
      const standing = await backend.setPlanRead("facts.standing", { id: row.id, kind: "situation" }) as { standing: { value: string[] | string } | null };
      const value = standing.standing?.value;
      let candidate: PlanTrack = {
        id: row.id,
        title: row.title,
        key: row.key,
        bpm: row.bpmX100 ? row.bpmX100 / 100 : null,
        intensity: null,
        target_intensity: null,
        position: selectedAt + 1,
        at: selectedAt / Math.max(1, tracks.length - 1),
        situations: typeof value === "string" ? [value] : value ?? [],
        genres: [row.genre],
      };
      candidate = await measured(backend, candidate, row, intensityVersion);
      const fallback = draft.data.recipe.intensity?.missing === "energy" && row.rating > 0;
      candidate.intensity = candidate.measuredSummary ?? (fallback ? (row.rating - 1) / 4 : null);
      if (candidate.otherVersion) {
        const theirs = candidate.measurementVersion === undefined ? "another Intensity version" : `Intensity version ${candidate.measurementVersion}`;
        const why = `Measured by ${theirs}; this plan is version ${intensityVersion}, so its Measurement is not used (${fallback ? "Energy fallback instead" : "no Intensity"})`;
        candidate.problem = candidate.problem ? `${candidate.problem}; ${why}` : why;
      }
      if (drafts.get(id) !== draft) throw new Error("The order changed while the replacement was being read. Choose the swap again.");
      const next = [...tracks];
      next[selectedAt] = candidate;
      await commitOrder(draft, next, candidate.id, tracks);
      setSwap(false);
    } catch (e) {
      setError(`Could not swap track: ${errorMessage(e)}`);
    } finally {
      setBusy(false);
    }
  };

  const handleMeasure = useCallback((trackIds: string[], force = false) => {
    if (!trackIds.length || measuring) return;
    setMeasureUnavailable(null);
    void (async () => {
      try {
        const backend = await getBackend();
        const res = await measureIntensityTracks(backend, trackIds, {
          force,
          onProgress: setMeasuring,
          onBatchDone: async batchIds => {
            const held = drafts.get(id);
            if (!held) return;
            const settled = new Map<string, PlanTrack>();
            const ver = planIntensityVersion(held.data.stored) ?? held.data.methodVersion ?? 3;
            for (const tid of batchIds) {
              const target = held.tracks.find(t => t.id === tid);
              if (!target) continue;
              const now = await recheck(backend, target, ver);
              settled.set(tid, now);
            }
            const latest = drafts.get(id);
            if (!latest || !settled.size) return;
            const next: PlanDraft = {
              ...latest,
              data: { ...latest.data, tracks: withSettled(latest.data.tracks, settled) },
              tracks: withSettled(latest.tracks, settled),
            };
            drafts.set(id, next);
            setDraft(next);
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
  }, [drafts, id, measuring]);

  if (!id) {
    return (
      <section className={styles.empty}>
        <h2>Set plans</h2>
        {listingError ? (
          <>
            <p>{listingError}</p>
            <button onClick={() => { void onRetry(); }}>Retry</button>
          </>
        ) : (
          <p>Ask your assistant to build a set, or open a playlist and switch to Set.</p>
        )}
      </section>
    );
  }
  if (!draft) {
    return (
      <section className={styles.empty}>
        {error ? <><p role="alert">{error}</p><button onClick={() => retry(n => n + 1)}>Retry</button></> : <p role="status">Reading Set plan and Intensity curves…</p>}
      </section>
    );
  }

  const opening = tracks[0] ? trackProblems(tracks[0], draft.data.recipe, 0, tracks.length) : [];
  const versionNotice = olderVersionNotice(ownVersion, draft.data.methodVersion);
  const waitingNotice = remeasureNotice(tracks, draft.data.methodVersion);
  const waitingIds = waitingRemeasureTrackIds(tracks);
  const recipeFile = draft.data.stored.recipe_file?.split(/[\\/]/).at(-1) ?? "Stored Recipe";
  const planOverlapSeconds = draft.data.stored.plan.overlap_seconds ?? draft.data.recipe.overlap_seconds ?? null;
  const startClock = draft.data.stored.plan.start_clock ?? draft.data.recipe.start_clock ?? null;
  const serviceProblems = normalizeServiceProblems(draft.data.stored.plan.problems ?? draft.data.stored.problems);

  const candidates = draft.data.pool.filter(
    r => r.id !== selected?.id && `${r.title} ${r.artist}`.toLowerCase().includes(filter.toLowerCase()),
  );

  const notices = (
    <>
      {versionNotice ? <p className={styles.notice} data-testid="set-plan-version-notice">{versionNotice}</p> : null}
      {waitingNotice ? (
        <p className={styles.notice} data-testid="set-plan-remeasure-notice">
          {waitingNotice}{" "}
          <button
            type="button"
            disabled={Boolean(measuring)}
            onClick={() => handleMeasure(waitingIds, true)}
          >
            {measuring ? `Measuring (${measuring.done}/${measuring.total})…` : "Measure"}
          </button>
        </p>
      ) : null}
      {opening.length ? <p className={styles.notice}>⚠ Opening track: {opening.join("; ")}</p> : null}
      {error ? <p className={styles.notice} role="alert">{error} <button type="button" onClick={() => setError(null)}>Dismiss</button></p> : null}
    </>
  );

  const swapPanel = swap ? (
    <div className={styles.swap} role="region" aria-label="Swap track">
      <label>
        Replace {selected?.title}
        <input autoFocus value={filter} onChange={e => setFilter(e.target.value)} placeholder="Find in this Recipe’s pool" />
      </label>
      <button type="button" onClick={() => setSwap(false)}>Cancel</button>
      <div>
        {candidates.map(row => (
          <button key={row.id} type="button" disabled={busy} onClick={() => { void replace(row); }}>
            {row.title} · {row.artist} · {row.bpmX100 / 100} · {row.key}
            {tracks.some(t => t.id === row.id) ? " · exchange positions" : " · replace"}
          </button>
        ))}
        {!candidates.length ? <p>No other tracks in the Recipe’s pool match.</p> : null}
      </div>
    </div>
  ) : null;

  return (
    <SetViewBody
      title={planName ?? draft.data.stored.name}
      titleTooltip={`Recipe: ${recipeFile}`}
      tracks={tracks}
      recipe={draft.data.recipe}
      pins={draft.data.stored.plan.pins}
      storedTransitions={draft.data.stored.plan.transitions}
      planOverlapSeconds={planOverlapSeconds}
      startClock={startClock}
      serviceProblems={serviceProblems}
      intensityVersion={intensityVersion}
      selectedTrackId={draft.selected}
      onSelectTrackId={nextId => update({ ...draft, selected: nextId })}
      active={active}
      busy={busy}
      loadedTrackId={loadedTrackId}
      onLoad={onLoad}
      onMove={handleMove}
      moved={moved}
      unsavedNote={moved > 0 && draft.unsavedLocal ? "not saved" : null}
      uncheckedCount={unchecked.length}
      canUndo={Boolean(draft.undoTracks)}
      onUndo={handleUndo}
      canReset={moved > 0 && !busy}
      onReset={handleReset}
      onToggleSwap={() => { setSwap(s => !s); setFilter(""); }}
      swapPanel={swapPanel}
      notices={notices}
      emptyText="This Set plan contains no tracks."
      onPlaybackError={setError}
      onMeasureIntensity={ids => handleMeasure(ids, false)}
      measuringIntensity={measuring}
      measureUnavailable={measureUnavailable}
    />
  );
}
