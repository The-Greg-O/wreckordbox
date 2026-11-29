import { Fragment, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useCommands } from "@/store/useCommands";
import { usePreferencesContext } from "@/store/usePreferences";
import { playedToEnd } from "@/lib/continuousPlay";
import { errorMessage } from "@/lib/errorMessage";
import { deckControls } from "@/lib/scripting";
import { getBackend } from "@/ipc/client";
import type { DeckTick, RowDto } from "@/ipc/types";
import {
  movedCount,
  moveTrack,
  olderVersionNotice,
  planIntensityVersion,
  remeasureNotice,
  signed,
  summaryMeaning,
  time,
  trackProblems,
  transition,
  uncheckedTracks,
  type PlanTrack,
  type SetPlanData,
} from "@/lib/setPlan";
import { recipeTarget } from "@/lib/setPlanJourney";
import {
  auditionPlan,
  camelotParts,
  clampOverlap,
  classifyKeyMove,
  computeTimeline,
  defaultScaleMode,
  fitViewport,
  formatClock,
  formatClockLong,
  nextPlanTrack,
  OVERLAP_PRESETS,
  prevPlanTrack,
  revealRange,
  setTimeForDeckPosition,
  trackEnergy,
  transitionSeverity,
  viewportZoom,
  zoomAround,
  type AuditionSpec,
  type IntensityScaleMode,
  type KeyMoveKind,
  type LanesViewport,
} from "@/lib/setPlanLanes";
import { SetPlanLanes } from "./SetPlanLanes";
import { measured, readSetPlan, recheck, withSettled } from "./useSetPlans";
import styles from "./SetPlanView.module.css";

const NO_TRACKS: PlanTrack[] = [];

function keyMoveClass(kind: KeyMoveKind): string | undefined {
  switch (kind) {
    case "smooth": return styles.keyMoveSmooth;
    case "lift": return styles.keyMoveLift;
    case "wind": return styles.keyMoveWind;
    case "clash": return styles.keyMoveClash;
    default: return undefined;
  }
}

export interface PlanDraft { data: SetPlanData; tracks: PlanTrack[]; selected: string | null }

export function SetPlanView({
  id,
  active,
  listingError,
  onRetry,
  onLoad,
  drafts,
  loadedTrackId = null,
}: {
  id: number;
  active: boolean;
  listingError: string | null;
  onRetry: () => Promise<void>;
  onLoad: (row: RowDto, startSeconds?: number) => Promise<void>;
  drafts: Map<number, PlanDraft>;
  loadedTrackId?: string | null;
}) {
  const { preferences, update: updatePreferences } = usePreferencesContext();
  const overlapSeconds = preferences.view.setPlanOverlapSeconds;

  const [draft, setDraft] = useState<PlanDraft | null>(() => drafts.get(id) ?? null);
  const [error, setError] = useState<string | null>(null);
  const [attempt, retry] = useState(0);
  const [swap, setSwap] = useState(false);
  const [busy, setBusy] = useState(false);
  const [filter, setFilter] = useState("");
  const [selectedTransition, setSelectedTransition] = useState<number | null>(null);
  // The DJ's choice of Intensity scale; until one is made, the plan's version decides.
  const [chosenScale, setScaleMode] = useState<IntensityScaleMode | null>(null);
  const [viewportState, setViewportState] = useState<LanesViewport | null>(null);
  const [playInOrder, setPlayInOrder] = useState(true);
  const [deckPlaying, setDeckPlaying] = useState(false);
  const [audition, setAudition] = useState<AuditionSpec | null>(null);

  const list = useRef<HTMLDivElement>(null);
  const dragged = useRef<number | null>(null);

  // Live playhead subscription channel (zero React re-renders per frame).
  const playheadRef = useRef<number | null>(null);
  const playheadListeners = useRef(new Set<(seconds: number | null) => void>());
  const emitPlayhead = useCallback((seconds: number | null) => {
    playheadRef.current = seconds;
    for (const listener of playheadListeners.current) listener(seconds);
  }, []);
  const subscribePlayhead = useCallback((listener: (seconds: number | null) => void) => {
    playheadListeners.current.add(listener);
    return () => { playheadListeners.current.delete(listener); };
  }, []);

  useEffect(() => {
    if (!id || drafts.has(id)) return;
    let live = true;
    setError(null);
    void readSetPlan(id).then(data => {
      if (!live) return;
      const next = { data, tracks: data.tracks, selected: data.tracks[0]?.id ?? null };
      drafts.set(id, next);
      setDraft(next);
    }).catch(e => { if (live) setError(errorMessage(e)); });
    return () => { live = false; };
  }, [id, drafts, attempt]);

  const tracks = draft?.tracks ?? NO_TRACKS;
  // The method version of the plan's Intensity values; a track's current
  // Measurement is shown only when it is of this version.
  // A plan with no Intensity values of its own goes by the service's current version.
  const ownVersion = draft ? planIntensityVersion(draft.data.stored) : null;
  const intensityVersion = ownVersion ?? draft?.data.methodVersion ?? 2;
  const scaleMode = chosenScale ?? defaultScaleMode(intensityVersion);
  const storedTransitions = useMemo(() => draft?.data.stored.plan.transitions ?? [], [draft]);

  // Tracks whose Intensity the service has not compared with the audio file yet
  // (it reads in the background, one file at a time) are asked about again,
  // less and less often, while this view is the one shown.
  const unchecked = uncheckedTracks(tracks).map(t => t.id).join(" ");
  useEffect(() => {
    if (!unchecked || !active) return;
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
        const next = {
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
  }, [unchecked, active, id, drafts, intensityVersion]);

  const timeline = useMemo(
    () => computeTimeline(tracks, storedTransitions, overlapSeconds),
    [tracks, storedTransitions, overlapSeconds],
  );
  const checks = useMemo(
    () => tracks.slice(1).map((t, i) => transition(tracks[i]!, t, draft?.data.recipe ?? {}, i + 1, tracks.length)),
    [tracks, draft],
  );
  const targets = useMemo(
    () => tracks.map((_, i) => recipeTarget(draft?.data.recipe.intensity?.shape, i / Math.max(1, tracks.length - 1))),
    [tracks, draft?.data.recipe.intensity?.shape],
  );
  const broken = checks.filter(c => c.broken.length > 0).length;
  const moved = draft ? movedCount(draft.data.tracks, tracks) : 0;
  const opening = tracks[0] && draft ? trackProblems(tracks[0], draft.data.recipe, 0, tracks.length) : [];
  const selected = tracks.find(t => t.id === draft?.selected);
  const selectedAt = tracks.findIndex(t => t.id === draft?.selected);

  // Viewport stays clamped to current timeline; null means fit-all.
  const totalSec = Math.max(1, timeline.totalSec);
  const viewport = useMemo<LanesViewport>(() => {
    if (!viewportState) return fitViewport(totalSec);
    const span = Math.min(totalSec, Math.max(10, viewportState.end - viewportState.start));
    if (span >= totalSec - 0.5) return fitViewport(totalSec);
    const start = Math.max(0, Math.min(totalSec - span, viewportState.start));
    return { start, end: start + span };
  }, [viewportState, totalSec]);

  const zoom = viewportZoom(viewport, totalSec);
  const zoomedIn = zoom > 1.01;

  const setViewport = useCallback((next: LanesViewport) => {
    if (next.end - next.start >= totalSec - 0.5) setViewportState(null);
    else setViewportState(next);
  }, [totalSec]);

  const update = useCallback((next: PlanDraft) => {
    drafts.set(id, next);
    setDraft(next);
  }, [drafts, id]);

  const revealSlot = useCallback((slotIndex: number) => {
    const slot = timeline.slots[slotIndex];
    if (!slot || !zoomedIn) return;
    setViewport(revealRange(viewport, totalSec, slot.slotStart, slot.slotEnd));
  }, [timeline.slots, zoomedIn, setViewport, viewport, totalSec]);

  const choose = useCallback((track: PlanTrack, focus = false, revealInLanes = true) => {
    if (!draft) return;
    setSelectedTransition(null);
    update({ ...draft, selected: track.id });
    const row = list.current?.querySelector<HTMLElement>(`[data-plan-row="${CSS.escape(track.id)}"]`);
    row?.scrollIntoView({ block: "nearest" });
    if (focus) row?.focus({ preventScroll: true });
    if (revealInLanes) {
      const idx = tracks.findIndex(t => t.id === track.id);
      if (idx >= 0) revealSlot(idx);
    }
  }, [draft, update, tracks, revealSlot]);

  const chooseTransition = useCallback((transIdx: number) => {
    const track = tracks[transIdx];
    if (!draft || !track) return;
    setSelectedTransition(transIdx);
    update({ ...draft, selected: track.id });
    const row = list.current?.querySelector<HTMLElement>(`[data-plan-trans="${transIdx}"]`);
    row?.scrollIntoView({ block: "nearest" });
    const tr = timeline.transitions[transIdx];
    if (tr && zoomedIn) {
      setViewport(revealRange(viewport, totalSec, tr.seamTime - 30, tr.seamTime + 30));
    }
  }, [draft, tracks, update, timeline.transitions, zoomedIn, setViewport, viewport, totalSec]);

  const move = useCallback((from: number, to: number) => {
    if (!draft) return;
    setSelectedTransition(null);
    update({ ...draft, tracks: moveTrack(tracks, from, to) });
  }, [draft, tracks, update]);

  // Refs for synchronous access inside deck tick / rAF listeners.
  const tracksRef = useRef(tracks);
  tracksRef.current = tracks;
  const timelineRef = useRef(timeline);
  timelineRef.current = timeline;
  const loadedIdRef = useRef(loadedTrackId);
  loadedIdRef.current = loadedTrackId;
  const playInOrderRef = useRef(playInOrder);
  playInOrderRef.current = playInOrder;
  const auditionRef = useRef<AuditionSpec | null>(audition);
  auditionRef.current = audition;
  const prevTickRef = useRef<DeckTick | null>(null);
  const deckAnchorRef = useRef<{ localSec: number; atMs: number; rate: number; playing: boolean } | null>(null);
  const handingOverRef = useRef(false);

  const load = useCallback(async (track: PlanTrack, startSeconds?: number, keepAudition = false) => {
    if (!track.row) return;
    if (!keepAudition) {
      auditionRef.current = null;
      setAudition(null);
    }
    try {
      await onLoad(track.row, startSeconds);
    } catch (e) {
      setError(`Could not play ${track.title}: ${errorMessage(e)}`);
    }
  }, [onLoad]);

  const loadRef = useRef(load);
  loadRef.current = load;
  const chooseRef = useRef(choose);
  chooseRef.current = choose;

  const seekTrack = useCallback((track: PlanTrack, localSeconds: number) => {
    deckControls("a")?.seek?.(localSeconds);
    const slot = timelineRef.current.slots.find(s => s.track.id === track.id);
    if (slot) {
      emitPlayhead(setTimeForDeckPosition(slot, localSeconds, timelineRef.current.totalSec));
    }
  }, [emitPlayhead]);

  const playAdjacent = useCallback((dir: "prev" | "next"): boolean => {
    const anchorId = loadedTrackId && tracks.some(t => t.id === loadedTrackId)
      ? loadedTrackId
      : draft?.selected ?? null;
    const target = dir === "next" ? nextPlanTrack(tracks, anchorId) : prevPlanTrack(tracks, anchorId);
    if (!target) return false;
    choose(target, false, true);
    void load(target, 0);
    return true;
  }, [loadedTrackId, tracks, draft?.selected, choose, load]);

  const startAudition = useCallback((transIndex: number): boolean => {
    const spec = auditionPlan(tracks, timeline, transIndex);
    if (!spec) return false;
    auditionRef.current = spec;
    setAudition(spec);
    setSelectedTransition(transIndex);
    if (draft) update({ ...draft, selected: spec.outgoing.id });
    const tr = timeline.transitions[transIndex];
    if (tr && zoomedIn) {
      setViewport(revealRange(viewport, totalSec, tr.seamTime - 40, tr.seamTime + 40));
    }
    void load(spec.outgoing, spec.startOutgoingSeconds, true);
    return true;
  }, [tracks, timeline, draft, update, zoomedIn, setViewport, viewport, totalSec, load]);

  const cancelAudition = useCallback(() => {
    auditionRef.current = null;
    setAudition(null);
  }, []);

  // Subscribe to Deck A ticks for live playhead, Play-in-order advance, and Audition cutover.
  useEffect(() => {
    let live = true;
    let unlisten: (() => void) | undefined;

    const handleDeckA = (deckA: DeckTick, sampleRate: number) => {
      if (!live) return;
      const prev = prevTickRef.current;
      prevTickRef.current = deckA;
      setDeckPlaying(deckA.playing);

      const loadedId = loadedIdRef.current ?? deckControls("a")?.track() ?? null;
      const tl = timelineRef.current;
      const slot = loadedId ? tl.slots.find(s => s.track.id === loadedId) : undefined;
      if (!slot || !deckA.loaded) {
        deckAnchorRef.current = null;
        emitPlayhead(null);
        return;
      }

      const localSec = sampleRate > 0 ? deckA.frames / sampleRate : 0;
      const rate = deckA.tempo > 0 ? deckA.tempo : 1;
      deckAnchorRef.current = { localSec, atMs: performance.now(), rate, playing: deckA.playing };
      emitPlayhead(setTimeForDeckPosition(slot, localSec, tl.totalSec));

      const ended = playedToEnd(prev, deckA);

      // 1. Audition hand-over: cut from outgoing track at mix-out to incoming track at mix-in.
      const pendingAudition = auditionRef.current;
      if (pendingAudition && pendingAudition.outgoing.id === slot.track.id && !handingOverRef.current) {
        const reachedCut = deckA.playing && localSec >= pendingAudition.cutAtSeconds - 0.05;
        if (reachedCut || ended) {
          handingOverRef.current = true;
          auditionRef.current = null;
          setAudition(null);
          chooseRef.current(pendingAudition.incoming, false, true);
          void loadRef.current(pendingAudition.incoming, pendingAudition.startIncomingSeconds, true).finally(() => {
            handingOverRef.current = false;
          });
          return;
        }
      }

      // 2. Play in order: when a plan track finishes, start the next track in the plan.
      if (ended && playInOrderRef.current && !handingOverRef.current) {
        const next = nextPlanTrack(tracksRef.current, slot.track.id);
        if (next) {
          handingOverRef.current = true;
          chooseRef.current(next, false, true);
          void loadRef.current(next, 0).finally(() => {
            handingOverRef.current = false;
          });
        }
      }
    };

    void getBackend().then(async backend => {
      if (!live) return;
      unlisten = backend.onDeckTick(tick => handleDeckA(tick.a, tick.sampleRate));
      try {
        const initial = await backend.deckState();
        if (live) handleDeckA(initial.a, initial.sampleRate);
      } catch { /* deck may not be ready yet */ }
    }).catch(() => undefined);

    return () => {
      live = false;
      unlisten?.();
    };
  }, [emitPlayhead]);

  // Smooth 60fps playhead interpolation while Deck A plays a plan track.
  useEffect(() => {
    if (!deckPlaying) return;
    let raf = 0;
    const step = () => {
      raf = requestAnimationFrame(step);
      const anchor = deckAnchorRef.current;
      const loadedId = loadedIdRef.current;
      const tl = timelineRef.current;
      if (!anchor || !anchor.playing || !loadedId) return;
      const slot = tl.slots.find(s => s.track.id === loadedId);
      if (!slot) return;
      const elapsed = Math.max(0, (performance.now() - anchor.atMs) / 1000) * anchor.rate;
      const localSec = Math.min(slot.duration, anchor.localSec + elapsed);
      emitPlayhead(setTimeForDeckPosition(slot, localSec, tl.totalSec));
    };
    raf = requestAnimationFrame(step);
    return () => cancelAnimationFrame(raf);
  }, [deckPlaying, emitPlayhead]);

  // Re-sync playhead immediately when loadedTrackId or timeline changes.
  useEffect(() => {
    if (!loadedTrackId) {
      emitPlayhead(null);
      return;
    }
    const slot = timeline.slots.find(s => s.track.id === loadedTrackId);
    if (!slot) {
      emitPlayhead(null);
      return;
    }
    const localSec = deckAnchorRef.current?.localSec ?? 0;
    emitPlayhead(setTimeForDeckPosition(slot, localSec, timeline.totalSec));
  }, [loadedTrackId, timeline, emitPlayhead]);

  const setOverlap = useCallback((seconds: number) => {
    updatePreferences("view", { setPlanOverlapSeconds: clampOverlap(seconds) });
  }, [updatePreferences]);

  const zoomAnchor = useCallback(() => {
    if (selectedAt >= 0 && timeline.slots[selectedAt]) {
      const s = timeline.slots[selectedAt];
      const mid = (s.slotStart + s.slotEnd) / 2;
      if (mid >= viewport.start && mid <= viewport.end) return mid;
    }
    return (viewport.start + viewport.end) / 2;
  }, [selectedAt, timeline.slots, viewport.start, viewport.end]);

  const zoomBy = useCallback((factor: number) => {
    setViewport(zoomAround(viewport, totalSec, factor, zoomAnchor()));
  }, [setViewport, viewport, totalSec, zoomAnchor]);

  const zoomToLevel = useCallback((level: number) => {
    if (level <= 1) {
      setViewport(fitViewport(totalSec));
      return;
    }
    const currentZoom = viewportZoom(viewport, totalSec);
    setViewport(zoomAround(viewport, totalSec, level / currentZoom, zoomAnchor()));
  }, [setViewport, totalSec, viewport, zoomAnchor]);

  const replace = async (row: RowDto) => {
    if (!draft || selectedAt < 0) return;
    const inPlan = tracks.findIndex(t => t.id === row.id);
    if (inPlan >= 0) {
      const next = [...tracks];
      [next[selectedAt], next[inPlan]] = [next[inPlan]!, next[selectedAt]!];
      update({ ...draft, tracks: next });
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
      // A replacement uses its current Measurement's summary when that is of the
      // plan's method version (or the Recipe's explicit Energy fallback). One of
      // another version is not used, as if the track had none, and the row says so.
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
      update({ ...draft, tracks: next, selected: candidate.id });
      setSwap(false);
    } catch (e) {
      setError(`Could not swap track: ${errorMessage(e)}`);
    } finally {
      setBusy(false);
    }
  };

  const auditionIndex = selectedTransition !== null
    ? selectedTransition
    : selectedAt >= 0 && selectedAt < tracks.length - 1
      ? selectedAt
      : tracks.length > 1 ? 0 : -1;

  useCommands({
    setPlanMoveUp: () => { if (selectedAt <= 0) return false; move(selectedAt, selectedAt - 1); return true; },
    setPlanMoveDown: () => { if (selectedAt < 0 || selectedAt >= tracks.length - 1) return false; move(selectedAt, selectedAt + 1); return true; },
    setPlanSwap: () => { if (!selected) return false; setSwap(true); setFilter(""); return true; },
    setPlanReset: () => {
      if (!draft || !moved) return false;
      setSelectedTransition(null);
      update({ ...draft, tracks: draft.data.tracks, selected: draft.data.tracks[0]?.id ?? null });
      return true;
    },
    setPlanPrevTrack: () => playAdjacent("prev"),
    setPlanNextTrack: () => playAdjacent("next"),
    setPlanAudition: () => (auditionIndex >= 0 ? startAudition(auditionIndex) : false),
    setPlanToggleOrder: () => { setPlayInOrder(on => !on); return true; },
  }, undefined, active && draft !== null && !busy);

  if (!id) {
    return (
      <section className={styles.empty}>
        <h2>Set plans</h2>
        <p>{listingError ?? "No Set plans yet."}</p>
        {listingError ? <button onClick={() => { void onRetry(); }}>Retry</button> : null}
        <p>Build a Set plan from a Recipe to see its journey here.</p>
        <code>wreckordbox set-plan build RECIPE --all</code>
        <p>Recipes are edited as files.</p>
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

  const candidates = draft.data.pool.filter(
    r => r.id !== selected?.id && `${r.title} ${r.artist}`.toLowerCase().includes(filter.toLowerCase()),
  );

  const versionNotice = olderVersionNotice(ownVersion, draft.data.methodVersion);
  const waitingNotice = remeasureNotice(tracks, draft.data.methodVersion);

  const handleViewKeyDown = (e: React.KeyboardEvent<HTMLElement>) => {
    const target = e.target as HTMLElement | null;
    const typing = target?.tagName === "INPUT" || target?.tagName === "TEXTAREA" || target?.tagName === "SELECT";
    // Never swallow Space — Space plays and pauses the player as everywhere else.
    if (["ArrowUp", "ArrowDown", "Enter"].includes(e.key)) e.stopPropagation();
    if (typing || e.metaKey || e.ctrlKey || e.altKey) return;

    if (e.key === "+" || e.key === "=") {
      e.preventDefault();
      zoomBy(1.6);
      return;
    }
    if (e.key === "-") {
      e.preventDefault();
      zoomBy(1 / 1.6);
      return;
    }
    if (e.key === "0") {
      e.preventDefault();
      setViewport(fitViewport(totalSec));
      return;
    }
    if (e.key === "[") {
      e.preventDefault();
      setOverlap(overlapSeconds - 5);
      return;
    }
    if (e.key === "]") {
      e.preventDefault();
      setOverlap(overlapSeconds + 5);
      return;
    }

    // Keyboard navigation & playback when focus is on the lanes deck itself.
    if (target?.closest('[aria-label="Set plan lanes on one clock"]')) {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        const next = tracks[Math.min(tracks.length - 1, Math.max(0, selectedAt + 1))];
        if (next) choose(next, false, true);
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        const prev = tracks[Math.max(0, selectedAt - 1)];
        if (prev) choose(prev, false, true);
      } else if (e.key === "Enter" && selected) {
        e.preventDefault();
        void load(selected, 0);
      }
    }
  };

  return (
    <section
      className={styles.view}
      data-testid="set-plan-view"
      onKeyDown={handleViewKeyDown}
    >
      <header className={styles.header}>
        <div className={styles.headerLeft}>
          <span className={styles.eyebrow}>SET PLAN</span>
          <h2>{draft.data.stored.name}</h2>
          <span className={styles.meta}>
            <strong>{tracks.length} tracks</strong> · <strong>{formatClockLong(timeline.totalSec)}</strong>
            {timeline.savedSec > 0 ? ` (${formatClock(timeline.rawSec)} raw)` : ""}
            {timeline.estimated ? " estimated" : ""} · {draft.data.stored.recipe_file?.split(/[\\/]/).at(-1) ?? "Stored Recipe"}
            {unchecked ? ` · ${unchecked.split(" ").length} not checked against the audio yet` : ""}
          </span>
        </div>
        <div className={styles.headerRight}>
          <div className={styles.overlapCtrl} role="group" aria-label="Assumed overlap per transition">
            <span className={styles.ctrlLabel}>Overlap</span>
            <button type="button" className={styles.stepBtn} aria-label="Decrease overlap" onClick={() => setOverlap(overlapSeconds - 5)}>−</button>
            <span className={styles.overlapVal} data-testid="overlap-value">{overlapSeconds}s</span>
            <button type="button" className={styles.stepBtn} aria-label="Increase overlap" onClick={() => setOverlap(overlapSeconds + 5)}>+</button>
            {OVERLAP_PRESETS.map(sec => (
              <button
                key={sec}
                type="button"
                className={styles.presetBtn}
                aria-pressed={overlapSeconds === sec}
                onClick={() => setOverlap(sec)}
              >
                {sec}s
              </button>
            ))}
          </div>
          <div className={styles.summary} role="status">
            <strong data-broken={broken > 0 || undefined}>
              {broken ? `⚠ ${broken} transitions break the Recipe` : "No known broken-rule transitions"}
              {checks.some(c => c.unknown.length) ? " · some data unknown" : ""}
            </strong>
            <span>
              {moved} tracks moved{moved > 0 ? " · What-if · not saved" : " · As built"}
            </span>
          </div>
        </div>
      </header>

      {versionNotice ? <p className={styles.notice} data-testid="set-plan-version-notice">{versionNotice}</p> : null}
      {waitingNotice ? <p className={styles.notice} data-testid="set-plan-remeasure-notice">{waitingNotice}</p> : null}
      {opening.length ? <p className={styles.notice}>⚠ Opening track: {opening.join("; ")}</p> : null}
      {error ? <p className={styles.notice} role="alert">{error} <button type="button" onClick={() => setError(null)}>Dismiss</button></p> : null}

      {/* Playback & Zoom bar */}
      <div className={styles.controlBar}>
        <div className={styles.controlGroup} role="group" aria-label="Set plan playback">
          <button
            type="button"
            disabled={!prevPlanTrack(tracks, loadedTrackId && tracks.some(t => t.id === loadedTrackId) ? loadedTrackId : draft.selected)}
            aria-label="Previous track in plan"
            onClick={() => { playAdjacent("prev"); }}
          >
            ⏮ Prev
          </button>
          <button
            type="button"
            disabled={!nextPlanTrack(tracks, loadedTrackId && tracks.some(t => t.id === loadedTrackId) ? loadedTrackId : draft.selected)}
            aria-label="Next track in plan"
            onClick={() => { playAdjacent("next"); }}
          >
            Next ⏭
          </button>
          <button
            type="button"
            aria-pressed={playInOrder}
            data-testid="play-in-order-toggle"
            onClick={() => setPlayInOrder(on => !on)}
          >
            Play in order
          </button>
          {audition ? (
            <span className={styles.auditionActive} data-testid="audition-status">
              Auditioning #{audition.transitionIndex + 1}→#{audition.transitionIndex + 2}
              <button type="button" aria-label="Cancel audition" onClick={cancelAudition}>×</button>
            </span>
          ) : (
            <button
              type="button"
              disabled={auditionIndex < 0 || !auditionPlan(tracks, timeline, auditionIndex)}
              data-testid="audition-selected-btn"
              onClick={() => { if (auditionIndex >= 0) startAudition(auditionIndex); }}
            >
              Audition{auditionIndex >= 0 ? ` #${auditionIndex + 1}→#${auditionIndex + 2}` : ""}
            </button>
          )}
        </div>

        <div className={styles.controlGroup} role="group" aria-label="Lanes zoom">
          <button type="button" disabled={!zoomedIn} aria-label="Zoom out lanes" onClick={() => zoomBy(1 / 1.6)}>−</button>
          <span className={styles.zoomReadout} data-testid="lanes-zoom-readout">{zoomedIn ? `${zoom.toFixed(1)}×` : "Fit"}</span>
          <button type="button" aria-label="Zoom in lanes" onClick={() => zoomBy(1.6)}>+</button>
          <button type="button" aria-pressed={!zoomedIn} onClick={() => zoomToLevel(1)}>Fit</button>
          <button type="button" className={styles.zoomPreset} aria-pressed={Math.abs(zoom - 2) < 0.25} onClick={() => zoomToLevel(2)}>2x</button>
          <button type="button" className={styles.zoomPreset} aria-pressed={Math.abs(zoom - 4) < 0.4} onClick={() => zoomToLevel(4)}>4x</button>
        </div>
      </div>

      {/* Stacked 6-lane timeline */}
      <SetPlanLanes
        tracks={tracks}
        recipe={draft.data.recipe}
        timeline={timeline}
        checks={checks}
        selectedTrackId={draft.selected}
        selectedTransition={selectedTransition}
        loadedTrackId={loadedTrackId}
        playing={deckPlaying}
        playheadRef={playheadRef}
        subscribePlayhead={subscribePlayhead}
        viewport={viewport}
        onViewportChange={setViewport}
        intensityVersion={intensityVersion}
        scaleMode={scaleMode}
        onToggleScaleMode={() => setScaleMode(scaleMode === "stretched" ? "full" : "stretched")}
        onSelectTrack={(track, focus) => choose(track, focus, false)}
        onSelectTransition={chooseTransition}
        onPlayTrack={(track, startSeconds) => { void load(track, startSeconds); }}
        onSeekTrack={seekTrack}
      />

      {/* Full-width order toolbar & list */}
      <div className={styles.toolbar}>
        <span className={styles.toolbarTitle}>
          ORDER <span className={styles.dim}>· Drag rows · Alt ↑/↓ to move · Enter to play · +/−/0 zoom</span>
        </span>
        <div>
          <button type="button" disabled={selectedAt <= 0} onClick={() => move(selectedAt, selectedAt - 1)} aria-label="Move selected track up">↑</button>
          <button type="button" disabled={selectedAt < 0 || selectedAt >= tracks.length - 1} onClick={() => move(selectedAt, selectedAt + 1)} aria-label="Move selected track down">↓</button>
          <button type="button" disabled={!selected} onClick={() => { setSwap(!swap); setFilter(""); }}>Swap track…</button>
          <button
            type="button"
            disabled={!moved}
            onClick={() => {
              setSelectedTransition(null);
              update({ ...draft, tracks: draft.data.tracks, selected: draft.data.tracks[0]?.id ?? null });
            }}
          >
            Reset order
          </button>
        </div>
      </div>

      {swap ? (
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
      ) : null}

      <div className={styles.columns} aria-hidden="true">
        <span>CLOCK</span>
        <span className={styles.colRight}>#</span>
        <span>TRACK / ARTIST</span>
        <span className={styles.colRight}>BPM</span>
        <span className={styles.colCenter}>KEY</span>
        <span className={styles.colRight}>INTENSITY</span>
        <span>ENERGY</span>
        <span className={styles.colRight}>TIME</span>
        <span />
      </div>

      <div className={styles.list} ref={list} role="list" aria-label="Set plan order">
        {tracks.map((track, i) => {
          const slot = timeline.slots[i];
          const check = checks[i];
          const next = tracks[i + 1];
          const tr = timeline.transitions[i];
          const original = tr?.original;
          const moveInfo = next && check ? classifyKeyMove(track.key, check.heard || next.key) : null;
          const severity = check && moveInfo ? transitionSeverity(check, moveInfo.kind, draft.data.recipe) : "ok";
          const reason = check?.broken.length
            ? check.broken.join("; ")
            : moved
              ? "Within Recipe transition limits"
              : original?.criteria.map(c => c.reason).join(" · ") || "Within the Recipe’s transition limits";
          const energy = trackEnergy(track);
          const cam = camelotParts(track.key);
          const summary = track.measuredSummary ?? track.intensity;
          const tgt = targets[i] ?? track.target_intensity;
          const intDiff = summary != null && tgt != null ? summary - tgt : null;
          const isPlayingTrack = loadedTrackId === track.id;

          return (
            <Fragment key={track.id}>
              <div
                role="listitem"
                tabIndex={draft.selected === track.id ? 0 : -1}
                aria-current={draft.selected === track.id ? "true" : undefined}
                data-plan-row={track.id}
                data-odd={i % 2 === 1 || undefined}
                data-playing={isPlayingTrack || undefined}
                className={styles.row}
                draggable
                onDragStart={e => {
                  dragged.current = i;
                  e.dataTransfer.setData("application/x-wreckordbox-plan", String(i));
                  e.dataTransfer.effectAllowed = "move";
                }}
                onDragOver={e => {
                  if (dragged.current !== null) {
                    e.preventDefault();
                    e.dataTransfer.dropEffect = "move";
                  }
                }}
                onDrop={e => {
                  if (dragged.current !== null) {
                    e.preventDefault();
                    move(dragged.current, i);
                    dragged.current = null;
                  }
                }}
                onDragEnd={() => { dragged.current = null; }}
                onClick={() => choose(track, false, true)}
                onDoubleClick={() => { void load(track, 0); }}
                onKeyDown={e => {
                  if (e.target !== e.currentTarget) return;
                  if (e.key === "ArrowUp" || e.key === "ArrowDown") {
                    e.preventDefault();
                    const to = i + (e.key === "ArrowUp" ? -1 : 1);
                    if (e.altKey) move(i, to);
                    else if (tracks[to]) choose(tracks[to], true, true);
                  }
                  if (e.key === "Enter") {
                    e.preventDefault();
                    void load(track, 0);
                  }
                }}
              >
                <span className={styles.clock}>{slot ? formatClock(slot.slotStart) : "—"}</span>
                <span className={styles.number}>
                  {isPlayingTrack ? "▶" : String(i + 1).padStart(2, "0")}
                </span>
                <div className={styles.track}>
                  <strong>{track.title}</strong>
                  <span>
                    {track.row?.artist ?? "Track unavailable"}
                    {track.situations.length ? ` · ${track.situations.join(" / ")}` : ""}
                  </span>
                </div>
                <span className={styles.bpmCell}>{track.bpm?.toFixed(1) ?? "—"}</span>
                <span className={styles.keyCell}>{cam?.code ?? (track.key || "—")}</span>
                <span
                  className={styles.intCell}
                  title={
                    track.unchecked
                      ? "Intensity as last measured; not checked against the audio file yet"
                      : track.curve
                        ? summaryMeaning(intensityVersion)
                        : track.otherVersion
                          ? `The plan’s own Intensity version ${intensityVersion} value; this track’s current Measurement is of another version and is not mixed in`
                          : "No measured curve; run wreckordbox intensity measure"
                  }
                >
                  <span>
                    {summary?.toFixed(2) ?? "—"}
                    {track.unchecked ? " …" : !track.curve && !track.otherVersion ? " ?" : ""}
                  </span>
                  {intDiff !== null ? <span className={styles.intDelta}>{signed(intDiff, 2)}</span> : null}
                </span>
                <span className={styles.energyCell} title={energy !== null ? `Energy ${energy}/5` : "No Energy rating"}>
                  {energy !== null ? (
                    [1, 2, 3, 4, 5].map(level => (
                      <span
                        key={level}
                        className={styles.energyPip}
                        style={level <= energy ? { background: `var(--c-energy-${energy})` } : undefined}
                      />
                    ))
                  ) : (
                    <span className={styles.energyNone}>—</span>
                  )}
                </span>
                <span className={styles.durCell}>{track.duration ? time(track.duration) : "—"}</span>
                <button
                  type="button"
                  className={styles.rowPlayBtn}
                  disabled={!track.row}
                  aria-label={`Play ${track.title}`}
                  onClick={e => {
                    e.stopPropagation();
                    choose(track, false, true);
                    void load(track, 0);
                  }}
                >
                  ▷
                </button>
              </div>
              {track.problem ? <div className={styles.notice}>{track.problem}</div> : null}
              {next && check && moveInfo ? (
                <div
                  className={styles.transition}
                  data-plan-trans={i}
                  data-broken={severity === "broken" || undefined}
                  data-rough={severity === "rough" || undefined}
                  data-selected-trans={selectedTransition === i || undefined}
                  onClick={() => chooseTransition(i)}
                >
                  <span className={styles.transitionMain}>
                    <span>{severity === "broken" ? "⚠" : severity === "rough" ? "!" : "↳"}</span>
                    <b className={keyMoveClass(moveInfo.kind)}>
                      {track.key || "?"} → {check.heard || "?"} · {check.key}
                    </b>
                    <span>
                      Tempo {check.change === null ? "unknown" : `${signed((next.bpm ?? 0) * check.factor - (track.bpm ?? 0))} BPM (${signed(check.change)}%)`}
                    </span>
                    <span>Intensity {check.step === null ? "unknown" : signed(check.step, 2)}</span>
                    {original?.mix_out_seconds != null || original?.mix_in_seconds != null ? (
                      <span className={styles.mix}>
                        {[
                          original.mix_out_seconds != null ? `Mix out ${time(original.mix_out_seconds)}` : null,
                          original.mix_in_seconds != null ? `Mix in ${time(original.mix_in_seconds)}` : null,
                        ].filter(Boolean).join(" → ")}
                      </span>
                    ) : null}
                  </span>
                  <span className={styles.reason} title={reason}>
                    {reason}
                    {check.unknown.length ? ` · ${check.unknown.join("; ")}` : ""}
                  </span>
                  <button
                    type="button"
                    className={styles.auditionRowBtn}
                    disabled={!track.row || !next.row}
                    aria-label={`Audition transition ${i + 1} to ${i + 2}`}
                    onClick={e => {
                      e.stopPropagation();
                      startAudition(i);
                    }}
                  >
                    Audition
                  </button>
                </div>
              ) : null}
            </Fragment>
          );
        })}
        {!tracks.length ? <p className={styles.empty}>This Set plan contains no tracks.</p> : null}
      </div>

      <footer className={styles.footer}>
        What-if edits stay in this window · not saved.
        <span>Mix points show only when supplied by the plan. Recipes are edited as files.</span>
      </footer>
    </section>
  );
}
