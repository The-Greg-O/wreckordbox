import { Fragment, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { AudioLines, CircleHelp, ListOrdered, Pin, RotateCcw, SkipBack, SkipForward, Undo2 } from "lucide-react";
import { useCommands } from "@/store/useCommands";
import { usePreferencesContext } from "@/store/usePreferences";
import { playedToEnd } from "@/lib/continuousPlay";
import { errorMessage } from "@/lib/errorMessage";
import { deckControls } from "@/lib/scripting";
import { getBackend } from "@/ipc/client";
import {
  SET_VIEW_COLUMNS, clampSetViewWidth, defaultSetViewColumns, dropTarget, loadSetViewColumns, saveSetViewColumns,
  narrowSetViewGridTemplate, setViewGridTemplate, shownSetViewColumns, toggleSetViewColumn,
  type SetViewColumn, type SetViewColumnPrefs,
} from "@/lib/setViewColumns";
import type { DeckTick, RowDto } from "@/ipc/types";
import {
  resolvePlanProblems,
  signed,
  time,
  transition,
  type PlanTrack,
  type PlanTransition,
  type Recipe,
  type SetPlanProblems,
  type SetPlan,
} from "@/lib/setPlan";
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
  formatWallClock,
  nextPlanTrack,
  parseStartClock,
  prevPlanTrack,
  revealRange,
  setTimeForDeckPosition,
  trackEnergy,
  transitionSeverity,
  viewportZoom,
  zoomAround,
  type AuditionSpec,
  type IntensityScaleMode,
  type LanesViewport,
} from "@/lib/setPlanLanes";
import { SetPlanLanes } from "./SetPlanLanes";
import styles from "./SetPlanView.module.css";

const VIRTUALIZE_THRESHOLD = 60;
const SHORTCUTS_TIP = "Drag rows or Alt+↑/↓ to move · Enter to play · Space play/pause · +/−/0 zoom · [/] overlap";

export interface SetViewBodyProps {
  title: string;
  titleTooltip?: string | undefined;
  headerLeading?: ReactNode;
  headerActions?: ReactNode;
  pins?: SetPlan["plan"]["pins"];
  tracks: readonly PlanTrack[];
  recipe: Recipe | null;
  storedTransitions: readonly PlanTransition[];
  planOverlapSeconds?: number | null | undefined;
  startClock?: string | null | undefined;
  serviceProblems?: SetPlanProblems | null | undefined;
  intensityVersion: number;
  selectedTrackId: string | null;
  onSelectTrackId: (id: string | null) => void;
  active: boolean;
  busy?: boolean;
  loadedTrackId: string | null;
  onLoad: (row: RowDto, startSeconds?: number) => Promise<void>;
  onMove: (from: number, to: number) => void;
  moved?: number;
  unsavedNote?: string | null;
  uncheckedCount?: number;
  canUndo?: boolean;
  onUndo?: () => void;
  canReset?: boolean;
  onReset?: () => void;
  onToggleSwap?: () => void;
  swapPanel?: ReactNode;
  notices?: ReactNode;
  emptyText?: string;
  onPlaybackError?: (message: string) => void;
  onMeasureIntensity?: ((trackIds: string[]) => void) | undefined;
  measuringIntensity?: { done: number; total: number } | null | undefined;
  measureUnavailable?: string | null | undefined;
}

/** A drag picture of nothing: the row in hand is drawn by the list itself. */
const EMPTY_DRAG_IMAGE: HTMLImageElement = (() => {
  const image = new Image();
  image.src = "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7";
  return image;
})();

export function SetViewBody({
  title,
  titleTooltip,
  headerLeading,
  headerActions,
  pins,
  tracks,
  recipe,
  storedTransitions,
  planOverlapSeconds = null,
  startClock = null,
  serviceProblems = null,
  intensityVersion,
  selectedTrackId,
  onSelectTrackId,
  active,
  busy = false,
  loadedTrackId,
  onLoad,
  onMove,
  moved = 0,
  unsavedNote = null,
  uncheckedCount = 0,
  canUndo = false,
  onUndo,
  canReset = false,
  onReset,
  onToggleSwap,
  swapPanel,
  notices,
  emptyText = "No tracks.",
  onPlaybackError,
  onMeasureIntensity,
  measuringIntensity = null,
  measureUnavailable = null,
}: SetViewBodyProps) {
  const { preferences, update: updatePreferences } = usePreferencesContext();
  const planOverlap = planOverlapSeconds != null && Number.isFinite(planOverlapSeconds)
    ? clampOverlap(planOverlapSeconds)
    : null;
  const [whatIfOverlap, setWhatIfOverlap] = useState<number | null>(null);
  const overlapSeconds = planOverlap !== null
    ? (whatIfOverlap ?? planOverlap)
    : preferences.view.setPlanOverlapSeconds;
  const overlapDiffers = planOverlap !== null && whatIfOverlap !== null && whatIfOverlap !== planOverlap;
  const effectiveStartClock = parseStartClock(startClock) !== null ? startClock : null;

  const [selectedTransition, setSelectedTransition] = useState<number | null>(null);
  const [chosenScale, setScaleMode] = useState<IntensityScaleMode | null>(null);
  const [viewportState, setViewportState] = useState<{ start: number; zoom: number } | null>(null);
  const [playInOrder, setPlayInOrder] = useState(true);
  const [deckPlaying, setDeckPlaying] = useState(false);
  const [audition, setAudition] = useState<AuditionSpec | null>(null);
  const [problemsOpen, setProblemsOpen] = useState(false);
  const problemsRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!problemsOpen) return undefined;
    const onPointerDown = (event: PointerEvent) => {
      if (problemsRef.current?.contains(event.target as Node | null)) return;
      setProblemsOpen(false);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setProblemsOpen(false);
    };
    document.addEventListener("pointerdown", onPointerDown, true);
    window.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [problemsOpen]);

  const list = useRef<HTMLDivElement>(null);
  const listOffset = useRef(0);
  useLayoutEffect(() => {
    if (list.current && !list.current.scrollTop && listOffset.current) list.current.scrollTop = listOffset.current;
  }, [tracks]);
  const dragged = useRef<number | null>(null);
  /** The gap a dragged row would land in: the row under the pointer and which side of it. */
  const [dropAt, setDropAt] = useState<{ index: number; after: boolean } | null>(null);
  const [draggingIndex, setDraggingIndex] = useState<number | null>(null);
  /** The row in hand: a copy of the row at its own size that follows the pointer. */
  const inHand = useRef<{ node: HTMLElement; follow: (e: DragEvent) => void } | null>(null);
  const putDownRow = useCallback(() => {
    const held = inHand.current;
    if (held) {
      document.removeEventListener("dragover", held.follow, true);
      held.node.remove();
      inHand.current = null;
    }
    setDraggingIndex(null);
  }, []);
  useEffect(() => putDownRow, [putDownRow]);
  const pickUpRow = (e: React.DragEvent<HTMLElement>) => {
    const row = e.currentTarget;
    const box = row.getBoundingClientRect();
    // The engine's own drag picture is drawn larger than the row on some
    // displays, so it is replaced by nothing and the copy is ours.
    e.dataTransfer.setDragImage(EMPTY_DRAG_IMAGE, 0, 0);
    const grab = e.clientY - box.top;
    // Changing the page inside the drag's first event makes the engine drop
    // the drag, so the copy is made a moment later.
    const begin = () => {
      if (dragged.current === null) return;
      const node = row.cloneNode(true) as HTMLElement;
      node.removeAttribute("data-plan-row");
      node.removeAttribute("data-drop");
      node.removeAttribute("data-dragging");
      node.removeAttribute("draggable");
      node.setAttribute("data-in-hand", "");
      node.setAttribute("aria-hidden", "true");
      Object.assign(node.style, {
        position: "fixed",
        transform: "none",
        left: `${box.left}px`,
        top: `${box.top}px`,
        width: `${box.width}px`,
        height: `${box.height}px`,
      });
      document.body.appendChild(node);
      const follow = (ev: DragEvent) => {
        if (ev.clientX === 0 && ev.clientY === 0) return;
        node.style.top = `${ev.clientY - grab}px`;
      };
      document.addEventListener("dragover", follow, true);
      inHand.current = { node, follow };
      setDraggingIndex(dragged.current);
    };
    window.setTimeout(begin, 0);
  };
  const [columnPrefs, setColumnPrefs] = useState<SetViewColumnPrefs>(loadSetViewColumns);
  const [columnMenu, setColumnMenu] = useState<{ x: number; y: number } | null>(null);
  const listColumns = useMemo(() => shownSetViewColumns(columnPrefs), [columnPrefs]);
  const changeColumns = useCallback((next: SetViewColumnPrefs) => {
    setColumnPrefs(next);
    saveSetViewColumns(next);
  }, []);
  useEffect(() => {
    if (!columnMenu) return undefined;
    const close = (e: Event) => {
      if (e instanceof KeyboardEvent && e.key !== "Escape") return;
      if (e instanceof MouseEvent && (e.target as Element | null)?.closest?.("[data-set-column-menu]")) return;
      setColumnMenu(null);
    };
    window.addEventListener("mousedown", close, true);
    window.addEventListener("keydown", close);
    window.addEventListener("resize", close);
    return () => {
      window.removeEventListener("mousedown", close, true);
      window.removeEventListener("keydown", close);
      window.removeEventListener("resize", close);
    };
  }, [columnMenu]);
  const resizeColumn = (column: SetViewColumn, e: React.PointerEvent) => {
    e.preventDefault();
    e.stopPropagation();
    const startX = e.clientX;
    const startWidth = column.width;
    let latest = columnPrefs;
    const onMove = (ev: PointerEvent) => {
      // The columns sit right of the title, which takes the slack: dragging
      // a column's left edge leftwards widens it.
      latest = { ...columnPrefs, widths: { ...columnPrefs.widths, [column.key]: clampSetViewWidth(startWidth - (ev.clientX - startX)) } };
      setColumnPrefs(latest);
    };
    const onUp = () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      saveSetViewColumns(latest);
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
  };

  const pinTimes = useMemo(() => new Map(pins?.map(pin => [pin.track, pin.asked ?? ""])), [pins]);
  const scaleMode = chosenScale ?? defaultScaleMode(intensityVersion);

  // Live playhead subscription channel (zero React re-renders per frame).
  const playheadRef = useRef<number | null>(null);
  const playheadListeners = useRef(new Set<(seconds: number | null) => void>());
  const emitPlayhead = useCallback((seconds: number | null) => {
    playheadRef.current = seconds;
    for (const listener of playheadListeners.current) listener(seconds);
  }, []);

  const pendingJumpRef = useRef<{ id: string; sec: number; until: number } | null>(null);
  const timelineRef = useRef<ReturnType<typeof computeTimeline>>(computeTimeline([], [], overlapSeconds));

  const showPlayhead = useCallback((slot: { track: PlanTrack } | undefined, localSec: number, tl: typeof timelineRef.current): boolean => {
    const pending = pendingJumpRef.current;
    if (pending) {
      if (performance.now() > pending.until) pendingJumpRef.current = null;
      else if (slot && slot.track.id === pending.id && Math.abs(localSec - pending.sec) < 2) pendingJumpRef.current = null;
      else {
        const target = tl.slots.find(s => s.track.id === pending.id);
        if (target) emitPlayhead(setTimeForDeckPosition(target, pending.sec, tl.totalSec));
        return false;
      }
    }
    const own = slot ? tl.slots.find(s => s.track.id === slot.track.id) : undefined;
    emitPlayhead(own ? setTimeForDeckPosition(own, localSec, tl.totalSec) : null);
    return true;
  }, [emitPlayhead]);

  const subscribePlayhead = useCallback((listener: (seconds: number | null) => void) => {
    playheadListeners.current.add(listener);
    return () => { playheadListeners.current.delete(listener); };
  }, []);

  const useServiceStarts = !overlapDiffers && moved === 0;
  const timeline = useMemo(
    () => computeTimeline(tracks, storedTransitions, overlapSeconds, { useServiceStarts }),
    [tracks, storedTransitions, overlapSeconds, useServiceStarts],
  );
  const effectiveRecipe = useMemo<Recipe>(() => recipe ?? {}, [recipe]);
  const checks = useMemo(
    () => tracks.slice(1).map((t, i) => transition(tracks[i]!, t, effectiveRecipe, i + 1, tracks.length)),
    [tracks, effectiveRecipe],
  );
  const resolvedProblems = useMemo(
    () => resolvePlanProblems(serviceProblems, checks, recipe, moved === 0),
    [serviceProblems, checks, recipe, moved],
  );
  const broken = resolvedProblems.count;
  const selected = tracks.find(t => t.id === selectedTrackId);
  const selectedAt = tracks.findIndex(t => t.id === selectedTrackId);

  const totalSec = Math.max(1, timeline.totalSec);
  const viewport = useMemo<LanesViewport>(() => {
    if (!viewportState) return fitViewport(totalSec);
    const span = Math.min(totalSec, Math.max(10, totalSec / viewportState.zoom));
    if (span >= totalSec - 0.5) return fitViewport(totalSec);
    const start = Math.max(0, Math.min(totalSec - span, viewportState.start));
    return { start, end: start + span };
  }, [viewportState, totalSec]);

  const zoom = viewportZoom(viewport, totalSec);
  const zoomedIn = zoom > 1.01;

  const setViewport = useCallback((next: LanesViewport) => {
    if (next.end - next.start >= totalSec - 0.5) setViewportState(null);
    else setViewportState({ start: next.start, zoom: viewportZoom(next, totalSec) });
  }, [totalSec]);

  const revealSlot = useCallback((slotIndex: number) => {
    const slot = timeline.slots[slotIndex];
    if (!slot || !zoomedIn) return;
    setViewport(revealRange(viewport, totalSec, slot.slotStart, slot.slotEnd));
  }, [timeline.slots, zoomedIn, setViewport, viewport, totalSec]);

  const virtualize = tracks.length > VIRTUALIZE_THRESHOLD;
  const rowVirtualizer = useVirtualizer({
    enabled: virtualize,
    count: tracks.length,
    getScrollElement: () => list.current,
    estimateSize: () => 25,
    overscan: 20,
  });

  const scrollToTrack = useCallback((track: PlanTrack, index: number, focus: boolean) => {
    if (virtualize && index >= 0) {
      rowVirtualizer.scrollToIndex(index, { align: "auto" });
      if (focus) {
        requestAnimationFrame(() => {
          list.current?.querySelector<HTMLElement>(`[data-plan-row="${CSS.escape(track.id)}"]`)?.focus({ preventScroll: true });
        });
      }
      return;
    }
    const row = list.current?.querySelector<HTMLElement>(`[data-plan-row="${CSS.escape(track.id)}"]`);
    row?.scrollIntoView({ block: "nearest" });
    if (focus) row?.focus({ preventScroll: true });
  }, [virtualize, rowVirtualizer]);

  const choose = useCallback((track: PlanTrack, focus = false, revealInLanes = true) => {
    setSelectedTransition(null);
    onSelectTrackId(track.id);
    const idx = tracks.findIndex(t => t.id === track.id);
    scrollToTrack(track, idx, focus);
    if (revealInLanes && idx >= 0) revealSlot(idx);
  }, [onSelectTrackId, tracks, scrollToTrack, revealSlot]);

  const chooseTransition = useCallback((transIdx: number) => {
    const track = tracks[transIdx];
    if (!track) return;
    setSelectedTransition(transIdx);
    onSelectTrackId(track.id);
    scrollToTrack(track, transIdx, false);
    const tr = timeline.transitions[transIdx];
    if (tr && zoomedIn) {
      setViewport(revealRange(viewport, totalSec, tr.seamTime - 30, tr.seamTime + 30));
    }
  }, [tracks, onSelectTrackId, scrollToTrack, timeline.transitions, zoomedIn, setViewport, viewport, totalSec]);

  const move = useCallback((from: number, to: number) => {
    if (from === to || from < 0 || from >= tracks.length || to < 0 || to >= tracks.length) return;
    setSelectedTransition(null);
    onMove(from, to);
  }, [tracks.length, onMove]);

  // Refs for synchronous access inside deck tick / rAF listeners.
  const tracksRef = useRef(tracks);
  tracksRef.current = tracks;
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
    if (startSeconds !== undefined) {
      pendingJumpRef.current = { id: track.id, sec: startSeconds, until: performance.now() + 30_000 };
      const target = timelineRef.current.slots.find(slot => slot.track.id === track.id);
      if (target) emitPlayhead(setTimeForDeckPosition(target, startSeconds, timelineRef.current.totalSec));
    }
    try {
      await onLoad(track.row, startSeconds);
    } catch (e) {
      if (pendingJumpRef.current?.id === track.id) pendingJumpRef.current = null;
      onPlaybackError?.(`Could not play ${track.title}: ${errorMessage(e)}`);
    }
  }, [onLoad, emitPlayhead, onPlaybackError]);

  const loadRef = useRef(load);
  loadRef.current = load;
  const chooseRef = useRef(choose);
  chooseRef.current = choose;

  const seekTrack = useCallback((track: PlanTrack, localSeconds: number) => {
    pendingJumpRef.current = { id: track.id, sec: localSeconds, until: performance.now() + 1500 };
    deckControls("a")?.seek?.(localSeconds);
    const slot = timelineRef.current.slots.find(s => s.track.id === track.id);
    if (slot) {
      emitPlayhead(setTimeForDeckPosition(slot, localSeconds, timelineRef.current.totalSec));
    }
  }, [emitPlayhead]);

  const playAdjacent = useCallback((dir: "prev" | "next"): boolean => {
    const anchorId = loadedTrackId && tracks.some(t => t.id === loadedTrackId)
      ? loadedTrackId
      : selectedTrackId;
    const target = dir === "next" ? nextPlanTrack(tracks, anchorId) : prevPlanTrack(tracks, anchorId);
    if (!target) return false;
    choose(target, false, true);
    void load(target, 0);
    return true;
  }, [loadedTrackId, tracks, selectedTrackId, choose, load]);

  const startAudition = useCallback((transIndex: number): boolean => {
    const spec = auditionPlan(tracks, timeline, transIndex);
    if (!spec) return false;
    auditionRef.current = spec;
    setAudition(spec);
    setSelectedTransition(transIndex);
    onSelectTrackId(spec.outgoing.id);
    const tr = timeline.transitions[transIndex];
    if (tr && zoomedIn) {
      setViewport(revealRange(viewport, totalSec, tr.seamTime - 40, tr.seamTime + 40));
    }
    void load(spec.outgoing, spec.startOutgoingSeconds, true);
    return true;
  }, [tracks, timeline, onSelectTrackId, zoomedIn, setViewport, viewport, totalSec, load]);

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
        showPlayhead(undefined, 0, tl);
        return;
      }

      const localSec = sampleRate > 0 ? deckA.frames / sampleRate : 0;
      const rate = deckA.tempo > 0 ? deckA.tempo : 1;
      deckAnchorRef.current = { localSec, atMs: performance.now(), rate, playing: deckA.playing };
      if (!showPlayhead(slot, localSec, tl)) return;

      const ended = playedToEnd(prev, deckA);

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
  }, [showPlayhead]);

  // Smooth 60fps playhead interpolation while Deck A plays a track.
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
      showPlayhead(slot, localSec, tl);
    };
    raf = requestAnimationFrame(step);
    return () => cancelAnimationFrame(raf);
  }, [deckPlaying, showPlayhead]);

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
    showPlayhead(slot, deckAnchorRef.current?.localSec ?? 0, timeline);
  }, [loadedTrackId, timeline, emitPlayhead, showPlayhead]);

  const setOverlap = useCallback((seconds: number) => {
    const clamped = clampOverlap(seconds);
    if (planOverlap !== null) {
      setWhatIfOverlap(clamped === planOverlap ? null : clamped);
    } else {
      updatePreferences("view", { setPlanOverlapSeconds: clamped });
    }
  }, [planOverlap, updatePreferences]);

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

  const auditionIndex = selectedTransition !== null
    ? selectedTransition
    : selectedAt >= 0 && selectedAt < tracks.length - 1
      ? selectedAt
      : tracks.length > 1 ? 0 : -1;

  useCommands({
    setPlanMoveUp: () => { if (selectedAt <= 0) return false; move(selectedAt, selectedAt - 1); return true; },
    setPlanMoveDown: () => { if (selectedAt < 0 || selectedAt >= tracks.length - 1) return false; move(selectedAt, selectedAt + 1); return true; },
    ...(onToggleSwap ? { setPlanSwap: () => { if (!selected) return false; onToggleSwap(); return true; } } : {}),
    ...(onReset ? { setPlanReset: () => { if (!canReset) return false; setSelectedTransition(null); onReset(); return true; } } : {}),
    setPlanPrevTrack: () => playAdjacent("prev"),
    setPlanNextTrack: () => playAdjacent("next"),
    setPlanAudition: () => (auditionIndex >= 0 ? startAudition(auditionIndex) : false),
    setPlanToggleOrder: () => { setPlayInOrder(on => !on); return true; },
  }, undefined, active && !busy);

  const handleViewKeyDown = (e: React.KeyboardEvent<HTMLElement>) => {
    const target = e.target as HTMLElement | null;
    const typing = target?.tagName === "INPUT" || target?.tagName === "TEXTAREA" || target?.tagName === "SELECT";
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

  const gridVars = {
    "--set-cols": setViewGridTemplate(listColumns, Boolean(effectiveStartClock)),
    "--set-cols-narrow": narrowSetViewGridTemplate(listColumns, Boolean(effectiveStartClock)),
  } as React.CSSProperties;

  const renderTrackRow = (track: PlanTrack, i: number, style?: React.CSSProperties) => {
    const slot = timeline.slots[i];
    const check = checks[i];
    const next = tracks[i + 1];
    const tr = timeline.transitions[i];
    const original = tr?.original;
    const moveInfo = next && check ? classifyKeyMove(track.key, check.heard || next.key) : null;
    const severity = check && moveInfo ? transitionSeverity(check, moveInfo.kind, recipe) : "ok";
    const reason = recipe
      ? check?.broken.length
        ? check.broken.join("; ")
        : moved
          ? "Within Recipe transition limits"
          : original?.criteria.map(c => c.reason).join(" · ") || "Within the Recipe’s transition limits"
      : null;
    const energy = trackEnergy(track);
    const cam = camelotParts(track.key);
    const transitionNote = next && check ? [
      `${track.key || "?"} → ${check.heard || "?"} · ${check.key}`,
      `Tempo ${check.change === null ? "unknown" : `${signed((next.bpm ?? 0) * check.factor - (track.bpm ?? 0))} BPM (${signed(check.change)}%)`}`,
      check.step !== null ? `Intensity ${signed(check.step, 2)}` : null,
      original?.mix_out_seconds != null ? `Mix out ${time(original.mix_out_seconds)}` : null,
      original?.mix_in_seconds != null ? `Mix in ${time(original.mix_in_seconds)}` : null,
      reason,
      ...(recipe ? check.unknown : []),
    ].filter(Boolean).join(" · ") : undefined;
    const isPlayingTrack = loadedTrackId === track.id;
    const isSelected = selectedTrackId === track.id;
    const isTabStop = isSelected || (selectedTrackId === null && i === 0);

    return (
      <Fragment key={`${track.id}-${i}`}>
        <div
          role="listitem"
          tabIndex={isTabStop ? 0 : -1}
          aria-current={isSelected ? "true" : undefined}
          data-index={i}
          ref={virtualize ? rowVirtualizer.measureElement : undefined}
          data-plan-row={track.id}
          data-odd={i % 2 === 1 || undefined}
          data-playing={isPlayingTrack || undefined}
          className={styles.row}
          style={{ ...style, ...gridVars }}
          draggable
          data-drop={dropAt?.index === i ? (dropAt.after ? "after" : "before") : undefined}
          data-dragging={draggingIndex === i || undefined}
          onDragStart={e => {
            dragged.current = i;
            e.dataTransfer.setData("application/x-wreckordbox-plan", String(i));
            e.dataTransfer.effectAllowed = "move";
            pickUpRow(e);
          }}
          onDragOver={e => {
            if (dragged.current === null) return;
            e.preventDefault();
            e.dataTransfer.dropEffect = "move";
            const box = e.currentTarget.getBoundingClientRect();
            const after = e.clientY > box.top + box.height / 2;
            const lands = dropTarget(dragged.current, i, after) !== null;
            setDropAt(now => {
              if (!lands) return now === null ? now : null;
              return now?.index === i && now.after === after ? now : { index: i, after };
            });
          }}
          onDrop={e => {
            if (dragged.current === null) return;
            e.preventDefault();
            const box = e.currentTarget.getBoundingClientRect();
            const to = dropTarget(dragged.current, i, e.clientY > box.top + box.height / 2);
            if (to !== null) move(dragged.current, to);
            dragged.current = null;
            setDropAt(null);
            putDownRow();
          }}
          onDragEnd={() => { dragged.current = null; setDropAt(null); putDownRow(); }}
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
          {(() => {
            const startSec = slot ? slot.trackStart : null;
            const runningLabel = startSec !== null ? formatClock(startSec) : "—";
            const wallLabel = effectiveStartClock && startSec !== null
              ? ((useServiceStarts && track.wall_clock) || formatWallClock(effectiveStartClock, startSec))
              : null;
            const primaryClock = wallLabel ?? runningLabel;
            const clockTip = wallLabel
              ? [`Running time ${runningLabel}`, track.section].filter(Boolean).join(" · ")
              : [track.wall_clock, track.section].filter(Boolean).join(" · ") || undefined;
            return (
              <span className={styles.clock} data-clock-cell="" title={clockTip}>{primaryClock}</span>
            );
          })()}
          <span className={styles.number}>
            {isPlayingTrack ? "▶" : String(i + 1).padStart(2, "0")}
          </span>
          <div className={styles.track}>
            {track.section && tracks[i - 1]?.section !== track.section && <small data-section-start>{track.section}</small>}
            {pinTimes.has(track.id) && (
              <span data-pin aria-label={`Pinned to ${pinTimes.get(track.id)}`}>
                <Pin size={11} />
                <span role="tooltip">Pinned to {pinTimes.get(track.id)}</span>
              </span>
            )}
            <strong title={track.title}>{track.title}</strong>
            {!track.row ? <span>Track unavailable</span> : null}
          </div>
          {listColumns.map(column => {
            switch (column.key) {
              case "artist":
                return <span key="artist" data-wide="" className={styles.textCell} data-col="artist" title={track.row?.artist}>{track.row?.artist ?? ""}</span>;
              case "bpm":
                return <span key="bpm" className={styles.bpmCell}>{track.bpm?.toFixed(1) ?? "—"}</span>;
              case "key":
                return <span key="key" className={styles.keyCell}>{cam?.code ?? (track.key || "—")}</span>;
              case "energy":
                return (
                  <span key="energy" data-wide="" className={styles.energyCell} title={energy !== null ? `Energy ${energy}/5` : "No Energy rating"}>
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
                );
              case "time":
                return <span key="time" data-wide="" className={styles.numCell}>{track.row?.durationSec ? time(track.row.durationSec) : "—"}</span>;
              case "intensity":
                return <span key="intensity" data-wide="" className={styles.numCell}>{track.intensity != null ? track.intensity.toFixed(2) : "—"}</span>;
              case "genre":
                return <span key="genre" data-wide="" className={styles.textCell} title={track.row?.genre}>{track.row?.genre ?? ""}</span>;
              case "label":
                return <span key="label" data-wide="" className={styles.textCell} title={track.row?.label}>{track.row?.label ?? ""}</span>;
              case "album":
                return <span key="album" data-wide="" className={styles.textCell} title={track.row?.album}>{track.row?.album ?? ""}</span>;
              case "comment":
                return <span key="comment" data-wide="" className={styles.textCell} title={track.row?.comment}>{track.row?.comment ?? ""}</span>;
              case "added":
                return <span key="added" data-wide="" className={styles.numCell}>{track.row?.dateAdded?.slice(0, 10) ?? ""}</span>;
            }
          })}
          {next && check && moveInfo ? (
            <button
              type="button"
              className={styles.auditionRowBtn}
              data-plan-trans={i}
              data-broken={severity === "broken" || undefined}
              data-rough={severity === "rough" || undefined}
              disabled={!track.row || !next.row}
              aria-label={`Audition transition ${i + 1} to ${i + 2}`}
              title={transitionNote}
              onClick={e => {
                e.stopPropagation();
                startAudition(i);
              }}
            >
              Aud.
            </button>
          ) : <span />}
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
        {!virtualize && track.problem ? <div className={styles.notice}>{track.problem}</div> : null}
      </Fragment>
    );
  };

  const anchorId = loadedTrackId && tracks.some(t => t.id === loadedTrackId) ? loadedTrackId : selectedTrackId;
  const hasPrev = Boolean(prevPlanTrack(tracks, anchorId));
  const hasNext = Boolean(nextPlanTrack(tracks, anchorId));
  const hasStatus = broken > 0 || moved > 0 || Boolean(unsavedNote) || uncheckedCount > 0;

  return (
    <section
      className={styles.view}
      data-testid="set-plan-view"
      onKeyDown={handleViewKeyDown}
    >
      {/* Single compact header line */}
      <header className={styles.header}>
        <div className={styles.headerLeft}>
          {headerLeading}
          <h2 title={titleTooltip}>{title}</h2>
          <span className={styles.meta}>
            <strong>{tracks.length}</strong> {tracks.length === 1 ? "track" : "tracks"} · <strong>{formatClockLong(timeline.totalSec)}</strong>
            {timeline.estimated ? " est." : ""}
          </span>
          <div className={styles.summary} role="status" data-empty={!hasStatus || undefined}>
            {broken > 0 ? (
              <div className={styles.problemsWrap} ref={problemsRef}>
                <button
                  type="button"
                  className={styles.problemsBtn}
                  data-testid="set-plan-problems-btn"
                  data-broken="true"
                  aria-expanded={problemsOpen}
                  title={resolvedProblems.items.length > 0 ? resolvedProblems.items.join("\n") : undefined}
                  onClick={() => setProblemsOpen(open => !open)}
                >
                  ⚠ {resolvedProblems.fromService
                    ? `${broken} ${broken === 1 ? "problem" : "problems"}`
                    : `${broken} ${broken === 1 ? "transition breaks" : "transitions break"} the Recipe`}
                </button>
                {problemsOpen && resolvedProblems.items.length > 0 ? (
                  <div
                    className={styles.problemsPopover}
                    role="region"
                    aria-label="Set plan problems"
                    data-testid="set-plan-problems-popover"
                  >
                    <ul>
                      {resolvedProblems.items.map((item, idx) => (
                        <li key={idx}>{item}</li>
                      ))}
                    </ul>
                  </div>
                ) : null}
              </div>
            ) : null}
            {moved > 0 ? <span>{moved} moved</span> : null}
            {unsavedNote ? <span data-unsaved="true">{unsavedNote}</span> : null}
            {uncheckedCount > 0 ? (
              <span title={`${uncheckedCount} not checked against the audio yet`}>
                {uncheckedCount} unchecked
              </span>
            ) : null}
          </div>
        </div>

        <div className={styles.headerRight}>
          <div
            className={styles.overlapCtrl}
            data-what-if={overlapDiffers || undefined}
            role="group"
            aria-label="Assumed overlap per transition"
            title={overlapDiffers && planOverlap !== null
              ? `What-if overlap (plan uses ${planOverlap}s; [ / ])`
              : "Assumed overlap per transition ([ / ])"}
          >
            <button type="button" className={styles.stepBtn} aria-label="Decrease overlap" onClick={() => setOverlap(overlapSeconds - 5)}>−</button>
            <span className={styles.overlapVal} data-testid="overlap-value">{overlapSeconds}s</span>
            <button type="button" className={styles.stepBtn} aria-label="Increase overlap" onClick={() => setOverlap(overlapSeconds + 5)}>+</button>
            {overlapDiffers && planOverlap !== null ? (
              <button
                type="button"
                className={styles.overlapResetBtn}
                data-testid="overlap-reset-btn"
                aria-label={`Return to plan overlap (${planOverlap}s)`}
                title={`Differs from plan (${planOverlap}s) — click to return`}
                onClick={() => setWhatIfOverlap(null)}
              >
                <RotateCcw size={10} aria-hidden="true" /> {planOverlap}s
              </button>
            ) : null}
          </div>

          <div className={styles.controlGroup} role="group" aria-label="Set plan playback">
            <button
              type="button"
              className={styles.iconBtn}
              disabled={!hasPrev}
              aria-label="Previous track in plan"
              title="Previous track"
              onClick={() => { playAdjacent("prev"); }}
            >
              <SkipBack size={13} aria-hidden="true" />
            </button>
            <button
              type="button"
              className={styles.iconBtn}
              disabled={!hasNext}
              aria-label="Next track in plan"
              title="Next track"
              onClick={() => { playAdjacent("next"); }}
            >
              <SkipForward size={13} aria-hidden="true" />
            </button>
            <button
              type="button"
              className={styles.iconBtn}
              aria-pressed={playInOrder}
              aria-label="Play in order"
              title="Play in order"
              data-testid="play-in-order-toggle"
              onClick={() => setPlayInOrder(on => !on)}
            >
              <ListOrdered size={13} aria-hidden="true" />
            </button>
            {audition ? (
              <span className={styles.auditionActive} data-testid="audition-status" title={`Auditioning #${audition.transitionIndex + 1}→#${audition.transitionIndex + 2}`}>
                #{audition.transitionIndex + 1}→#{audition.transitionIndex + 2}
                <button type="button" aria-label="Cancel audition" onClick={cancelAudition}>×</button>
              </span>
            ) : (
              <button
                type="button"
                className={styles.iconBtn}
                disabled={auditionIndex < 0 || !auditionPlan(tracks, timeline, auditionIndex)}
                aria-label="Audition transition"
                title={auditionIndex >= 0 ? `Audition #${auditionIndex + 1}→#${auditionIndex + 2}` : "Audition transition"}
                data-testid="audition-selected-btn"
                onClick={() => { if (auditionIndex >= 0) startAudition(auditionIndex); }}
              >
                <AudioLines size={13} aria-hidden="true" />
              </button>
            )}
          </div>

          <div className={styles.controlGroup} role="group" aria-label="Lanes zoom">
            <button type="button" className={styles.stepBtn} disabled={!zoomedIn} aria-label="Zoom out lanes" title="Zoom out (−)" onClick={() => zoomBy(1 / 1.6)}>−</button>
            <button
              type="button"
              className={styles.zoomFitBtn}
              data-testid="lanes-zoom-readout"
              aria-label="Fit lanes to window"
              aria-pressed={!zoomedIn}
              title="Fit to window (0)"
              onClick={() => zoomToLevel(1)}
            >
              {zoomedIn ? `${zoom.toFixed(1)}×` : "Fit"}
            </button>
            <button type="button" className={styles.stepBtn} aria-label="Zoom in lanes" title="Zoom in (+)" onClick={() => zoomBy(1.6)}>+</button>
          </div>

          {headerActions}
        </div>
      </header>

      {notices}

      {/* Stacked 6-lane timeline */}
      <SetPlanLanes
        pinTimes={pinTimes}
        tracks={tracks}
        recipe={recipe}
        timeline={timeline}
        startClock={effectiveStartClock}
        checks={checks}
        selectedTrackId={selectedTrackId}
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
        onMeasureMissing={onMeasureIntensity}
        measuringIntensity={measuringIntensity}
        measureUnavailable={measureUnavailable}
      />

      {/* Quiet order action bar */}
      <div className={styles.toolbar}>
        <div className={styles.toolbarLeft}>
          <button
            type="button"
            className={styles.helpBtn}
            aria-label="Keyboard shortcuts"
            title={SHORTCUTS_TIP}
          >
            <CircleHelp size={12} aria-hidden="true" />
          </button>
        </div>
        <div className={styles.toolbarRight}>
          <button type="button" disabled={selectedAt <= 0} onClick={() => move(selectedAt, selectedAt - 1)} aria-label="Move selected track up" title="Move up (Alt+↑)">↑</button>
          <button type="button" disabled={selectedAt < 0 || selectedAt >= tracks.length - 1} onClick={() => move(selectedAt, selectedAt + 1)} aria-label="Move selected track down" title="Move down (Alt+↓)">↓</button>
          {onToggleSwap ? (
            <button type="button" disabled={!selected} onClick={onToggleSwap}>Swap…</button>
          ) : null}
          {canUndo && onUndo ? (
            <button type="button" className={styles.iconLabelBtn} onClick={onUndo} aria-label="Undo last reorder" title="Undo last reorder">
              <Undo2 size={12} aria-hidden="true" /> Undo
            </button>
          ) : null}
          {canReset && onReset ? (
            <button
              type="button"
              onClick={() => {
                setSelectedTransition(null);
                onReset();
              }}
            >
              Reset order
            </button>
          ) : null}
        </div>
      </div>

      {swapPanel}

      <div
        className={styles.columns}
        style={gridVars}
        data-testid="set-view-columns"
        title="Right-click to choose columns"
        onContextMenu={e => {
          e.preventDefault();
          setColumnMenu({ x: e.clientX, y: e.clientY });
        }}
      >
        <span>CLOCK</span>
        <span className={styles.colRight}>#</span>
        <span>TRACK</span>
        {listColumns.map(column => (
          <span
            key={column.key}
            data-col={column.key}
            data-wide={column.key === "bpm" || column.key === "key" ? undefined : ""}
            className={column.align === "right" ? styles.colRight : column.align === "center" ? styles.colCenter : styles.colHead}
          >
            <span
              className={styles.colResize}
              role="separator"
              aria-orientation="vertical"
              aria-label={`Resize ${column.label}`}
              onPointerDown={e => resizeColumn(column, e)}
              onDoubleClick={() => {
                const widths = { ...columnPrefs.widths };
                delete widths[column.key];
                changeColumns({ ...columnPrefs, widths });
              }}
            />
            {column.label.toUpperCase()}
          </span>
        ))}
        <span />
        <span />
      </div>
      {columnMenu ? (
        <div
          className={styles.columnMenu}
          data-set-column-menu=""
          role="menu"
          aria-label="Columns"
          style={{ left: Math.max(8, Math.min(columnMenu.x, window.innerWidth - 198)), top: Math.max(8, Math.min(columnMenu.y, window.innerHeight - (SET_VIEW_COLUMNS.length + 1) * 22 - 24)) }}
        >
          {SET_VIEW_COLUMNS.map(column => (
            <button
              key={column.key}
              type="button"
              role="menuitemcheckbox"
              aria-checked={columnPrefs.shown.includes(column.key)}
              onClick={() => changeColumns(toggleSetViewColumn(columnPrefs, column.key))}
            >
              <span aria-hidden="true">{columnPrefs.shown.includes(column.key) ? "✓" : ""}</span>
              {column.label}
            </button>
          ))}
          <hr />
          <button type="button" role="menuitem" onClick={() => { changeColumns(defaultSetViewColumns()); setColumnMenu(null); }}>
            <span aria-hidden="true" />
            Reset columns
          </button>
        </div>
      ) : null}

      <div className={styles.list} data-wall-clock={effectiveStartClock ? "true" : undefined} ref={list} onScroll={e => { listOffset.current = e.currentTarget.scrollTop; }} role="list" aria-label="Set plan order">
        {virtualize ? (
          <div style={{ height: rowVirtualizer.getTotalSize(), position: "relative", width: "100%" }}>
            {rowVirtualizer.getVirtualItems().map(vItem => {
              const track = tracks[vItem.index];
              if (!track) return null;
              return renderTrackRow(track, vItem.index, {
                position: "absolute",
                top: 0,
                left: 0,
                width: "100%",
                transform: `translateY(${vItem.start}px)`,
              });
            })}
          </div>
        ) : (
          tracks.map((track, i) => renderTrackRow(track, i))
        )}
        {!tracks.length ? <p className={styles.empty}>{emptyText}</p> : null}
      </div>
    </section>
  );
}
