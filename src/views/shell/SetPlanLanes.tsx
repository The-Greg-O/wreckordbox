import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { ChevronsUpDown } from "lucide-react";
import type { PlanTrack, Recipe } from "@/lib/setPlan";
import { missingCurveTrackIds, signed, summaryName } from "@/lib/setPlan";
import { recipeTarget } from "@/lib/setPlanJourney";
import {
  bpmRange,
  camelotParts,
  classifyKeyMove,
  clockTicks,
  deckPositionForSetTime,
  downsampleTrackCurve,
  formatClock,
  formatWallClock,
  intensityRange,
  laneTrackLabel,
  nearestTransitionAtX,
  panBy,
  parseStartClock,
  sampleIntensityAt,
  timeToX,
  trackEnergy,
  trackIndexAtTime,
  transitionSeverity,
  viewportZoom,
  xToTime,
  zoomAround,
  type IntensityScaleMode,
  type KeyMoveKind,
  type LanesViewport,
  type PlanTimeline,
  type TransitionCheck,
  type TransitionSeverity,
} from "@/lib/setPlanLanes";
import { JOURNEY_HEIGHT } from "@/lib/shellDimensions";
import { usePreferencesContext } from "@/store/usePreferences";
import { ResizeHandle } from "@/views/shared/ResizeHandle";
import styles from "./SetPlanLanes.module.css";

const PAD_L = 32;
const PAD_R = 8;

export interface SetPlanLanesProps {
  pinTimes?: ReadonlyMap<string, string>;
  tracks: readonly PlanTrack[];
  recipe: Recipe | null;
  timeline: PlanTimeline;
  startClock?: string | null | undefined;
  checks: readonly TransitionCheck[];
  selectedTrackId: string | null;
  selectedTransition: number | null;
  loadedTrackId: string | null;
  playing: boolean;
  /** Mutable ref holding the live set-clock playhead seconds (or null), updated without re-rendering lanes. */
  playheadRef: React.RefObject<number | null>;
  /** Subscribe to live playhead updates on every animation frame / deck tick. */
  subscribePlayhead: (listener: (setSeconds: number | null) => void) => () => void;
  viewport: LanesViewport;
  onViewportChange: (next: LanesViewport) => void;
  /** The method version of the plan's Intensity values: it names the per-track summary (mean under 2, hardest under 3). */
  intensityVersion: number;
  scaleMode: IntensityScaleMode;
  onToggleScaleMode: () => void;
  onSelectTrack: (track: PlanTrack, focus?: boolean) => void;
  onSelectTransition: (transitionIndex: number) => void;
  onPlayTrack: (track: PlanTrack, startSeconds?: number) => void;
  onSeekTrack: (track: PlanTrack, localSeconds: number) => void;
  onMeasureMissing?: ((trackIds: string[]) => void) | undefined;
  measuringIntensity?: { done: number; total: number } | null | undefined;
  measureUnavailable?: string | null | undefined;
}

interface PlacedBox {
  l: number;
  r: number;
  y: number;
}

function moveColor(kind: KeyMoveKind): string {
  switch (kind) {
    case "smooth": return "var(--lane-key-match)";
    case "lift": return "var(--lane-key-lift)";
    case "wind": return "var(--lane-key-wind)";
    case "clash": return "var(--lane-key-clash)";
    default: return "var(--role-text-dim)";
  }
}

function energyColor(level: number): string {
  return `var(--c-energy-${Math.min(5, Math.max(1, level))})`;
}

function ellipsize(text: string, maxChars: number): string {
  if (maxChars <= 1) return "";
  if (text.length <= maxChars) return text;
  return `${text.slice(0, Math.max(1, maxChars - 1))}…`;
}

export function SetPlanLanes({
  pinTimes,
  tracks,
  recipe,
  timeline,
  startClock = null,
  checks,
  selectedTrackId,
  selectedTransition,
  loadedTrackId,
  playing,
  playheadRef,
  subscribePlayhead,
  viewport,
  onViewportChange,
  intensityVersion,
  scaleMode,
  onToggleScaleMode,
  onSelectTrack,
  onSelectTransition,
  onPlayTrack,
  onSeekTrack,
  onMeasureMissing,
  measuringIntensity = null,
  measureUnavailable = null,
}: SetPlanLanesProps) {
  const uid = useId().replace(/:/g, "");
  const { preferences, update } = usePreferencesContext();
  const journeyHeight = preferences.view.setPlanJourneyHeight;
  const intHeight = Math.max(82, Math.min(220, Math.round(journeyHeight * 0.42)));

  const deckRef = useRef<HTMLDivElement>(null);
  const rulerPlotRef = useRef<HTMLDivElement>(null);
  const crosshairLineRef = useRef<HTMLDivElement>(null);
  const crosshairClockRef = useRef<HTMLDivElement>(null);
  const playheadLineRef = useRef<HTMLDivElement>(null);
  const overviewPlayheadRef = useRef<SVGLineElement>(null);

  const [plotWidth, setPlotWidth] = useState(960);
  const [hoverTime, setHoverTime] = useState<number | null>(null);
  const [panning, setPanning] = useState(false);

  const dragRef = useRef<{
    pointerId: number;
    startX: number;
    startViewport: LanesViewport;
    moved: boolean;
  } | null>(null);

  const ovDragRef = useRef<{
    pointerId: number;
    mode: "move" | "jump";
    startX: number;
    startViewport: LanesViewport;
  } | null>(null);

  useEffect(() => {
    const el = rulerPlotRef.current;
    if (!el) return;
    const measure = () => {
      const w = Math.round(el.getBoundingClientRect().width);
      if (w > 40) setPlotWidth(w);
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const innerW = Math.max(40, plotWidth - PAD_L - PAD_R);
  const totalSec = Math.max(1, timeline.totalSec);
  const zoom = viewportZoom(viewport, totalSec);
  const zoomedIn = zoom > 1.01;

  const toX = useCallback(
    (t: number) => timeToX(t, viewport, PAD_L, innerW),
    [viewport, innerW],
  );
  const toT = useCallback(
    (x: number) => xToTime(x, viewport, PAD_L, innerW),
    [viewport, innerW],
  );

  // Drive the playhead overlay at 60fps directly via DOM transforms without React re-renders.
  const positionPlayhead = useCallback((setSec: number | null) => {
    const line = playheadLineRef.current;
    const ovLine = overviewPlayheadRef.current;
    if (setSec === null || !tracks.length) {
      if (line) line.style.display = "none";
      if (ovLine) ovLine.style.display = "none";
      return;
    }
    if (line) {
      if (setSec >= viewport.start && setSec <= viewport.end) {
        line.style.display = "block";
        line.style.left = `${toX(setSec).toFixed(1)}px`;
      } else {
        line.style.display = "none";
      }
    }
    if (ovLine) {
      const ox = PAD_L + (setSec / totalSec) * innerW;
      ovLine.style.display = "block";
      ovLine.setAttribute("x1", ox.toFixed(1));
      ovLine.setAttribute("x2", ox.toFixed(1));
    }
  }, [tracks.length, viewport.start, viewport.end, toX, totalSec, innerW]);

  useEffect(() => {
    positionPlayhead(playheadRef.current);
    return subscribePlayhead(positionPlayhead);
  }, [positionPlayhead, playheadRef, subscribePlayhead]);

  const targets = useMemo(
    () => (recipe ? tracks.map((_, i) => recipeTarget(recipe.intensity?.shape, i / Math.max(1, tracks.length - 1))) : tracks.map(() => null)),
    [tracks, recipe],
  );

  const transitionMeta = useMemo(() => timeline.transitions.map((tr, i) => {
    const a = tracks[tr.fromIndex]!;
    const b = tracks[tr.toIndex]!;
    const check = checks[i]!;
    const move = classifyKeyMove(a.key, check.heard || b.key);
    const severity: TransitionSeverity = transitionSeverity(check, move.kind, recipe);
    const bpmDelta = a.bpm && b.bpm ? b.bpm * check.factor - a.bpm : null;
    return { tr, check, move, severity, bpmDelta };
  }), [timeline.transitions, tracks, checks, recipe]);

  const flaggedTransitions = useMemo(
    () => transitionMeta.filter(m => m.severity !== "ok"),
    [transitionMeta],
  );

  const intScale = useMemo(
    () => intensityRange(tracks, targets, scaleMode),
    [tracks, targets, scaleMode],
  );
  const bpmScale = useMemo(() => bpmRange(tracks), [tracks]);
  const hasWallClock = parseStartClock(startClock) !== null;
  const formatPrimaryTime = useCallback(
    (seconds: number) => (hasWallClock ? (formatWallClock(startClock, seconds) ?? formatClock(seconds)) : formatClock(seconds)),
    [hasWallClock, startClock],
  );
  const ticks = useMemo(
    () => clockTicks(viewport.start, viewport.end, innerW, startClock),
    [viewport.start, viewport.end, innerW, startClock],
  );

  const selectedIdx = tracks.findIndex(t => t.id === selectedTrackId);
  const playingIdx = loadedTrackId ? tracks.findIndex(t => t.id === loadedTrackId) : -1;

  // Visible slots culled to current viewport for O(visible) rendering on 150-track sets.
  const visibleSlots = useMemo(
    () => timeline.slots.filter(s => s.slotEnd >= viewport.start && s.slotStart <= viewport.end),
    [timeline.slots, viewport.start, viewport.end],
  );

  const sections = useMemo(() => {
    const spans: { name: string; start: number; end: number }[] = [];
    for (const slot of timeline.slots) {
      const name = slot.track.section;
      if (!name) continue;
      const previous = spans.at(-1);
      if (previous?.name === name && timeline.slots[slot.index - 1]?.track.section === name) previous.end = slot.slotEnd;
      else spans.push({ name, start: slot.slotStart, end: slot.slotEnd });
    }
    return spans;
  }, [timeline.slots]);

  // Build combined Intensity SVG path strings (zero DOM nodes per curve sample!).
  const intensityGeometry = useMemo(() => {
    const padT = 9;
    const padB = 9;
    const h = Math.max(24, intHeight - padT - padB);
    const yOf = (v: number) => {
      const clamped = Math.min(intScale.high, Math.max(intScale.low, v));
      return padT + (1 - (clamped - intScale.low) / Math.max(1e-6, intScale.high - intScale.low)) * h;
    };
    const baseY = yOf(intScale.low);

    let allCurveD = "";
    let allAreaD = "";
    let selCurveD = "";
    const missingLines: { id: string; x1: number; x2: number }[] = [];
    const meanBars: { id: string; x1: number; x2: number; y: number; selected: boolean }[] = [];
    const deviations: { id: string; x: number; w: number; y: number; h: number; hot: boolean }[] = [];

    for (const slot of visibleSlots) {
      const x1 = Math.max(PAD_L, toX(slot.slotStart));
      const x2 = Math.min(PAD_L + innerW, toX(slot.slotEnd));
      const mean = slot.track.measuredSummary ?? slot.track.intensity;
      const target = targets[slot.index] ?? slot.track.target_intensity;
      if (mean != null && target != null && Math.abs(mean - target) >= 0.04 && x2 > x1 + 1) {
        const yM = yOf(mean);
        const yT = yOf(target);
        deviations.push({
          id: slot.track.id,
          x: x1,
          w: x2 - x1,
          y: Math.min(yM, yT),
          h: Math.abs(yM - yT),
          hot: mean > target,
        });
      }

      const pts = downsampleTrackCurve(slot, viewport, PAD_L, innerW);
      if (pts.length >= 2) {
        let seg = "";
        for (let k = 0; k < pts.length; k++) {
          const px = toX(pts[k]![0]).toFixed(1);
          const py = yOf(pts[k]![1]).toFixed(1);
          seg += k === 0 ? `M${px},${py}` : `L${px},${py}`;
        }
        allCurveD += seg;
        const firstX = toX(pts[0]![0]).toFixed(1);
        const lastX = toX(pts[pts.length - 1]![0]).toFixed(1);
        allAreaD += `${seg}L${lastX},${baseY.toFixed(1)}L${firstX},${baseY.toFixed(1)}Z`;
        if (slot.index === selectedIdx) selCurveD = seg;
      } else if (!slot.track.curve?.length && !slot.track.otherVersion && x2 > x1 + 2) {
        missingLines.push({ id: slot.track.id, x1: x1 + 2, x2: x2 - 2 });
      }

      if (mean != null && x2 > x1 + 4) {
        meanBars.push({
          id: slot.track.id,
          x1: x1 + 2,
          x2: x2 - 2,
          y: yOf(mean),
          selected: slot.index === selectedIdx,
        });
      }
    }

    // Recipe target curve across visible window (include one neighbour on each side for clean clipping).
    let targetD = "";
    if (recipe) {
      const firstVis = visibleSlots[0]?.index ?? 0;
      const lastVis = visibleSlots[visibleSlots.length - 1]?.index ?? tracks.length - 1;
      const tFrom = Math.max(0, firstVis - 1);
      const tTo = Math.min(tracks.length - 1, lastVis + 1);
      const tgtPts: [number, number][] = [];
      for (let i = tFrom; i <= tTo; i++) {
        const tVal = targets[i] ?? tracks[i]?.target_intensity;
        const slot = timeline.slots[i];
        if (tVal == null || !slot) continue;
        if (i === 0) tgtPts.push([toX(0), yOf(tVal)]);
        tgtPts.push([toX((slot.slotStart + slot.slotEnd) / 2), yOf(tVal)]);
        if (i === tracks.length - 1) tgtPts.push([toX(timeline.totalSec), yOf(tVal)]);
      }
      for (let k = 0; k < tgtPts.length; k++) {
        targetD += `${k === 0 ? "M" : "L"}${tgtPts[k]![0].toFixed(1)},${tgtPts[k]![1].toFixed(1)}`;
      }
    }

    return { yOf, baseY, allCurveD, allAreaD, selCurveD, missingLines, meanBars, deviations, targetD };
  }, [intHeight, intScale, visibleSlots, toX, innerW, targets, viewport, selectedIdx, tracks, timeline.slots, timeline.totalSec, recipe]);

  // Stepped BPM geometry + collision-avoiding step/plateau labels.
  const bpmHeight = 56;
  const bpmGeometry = useMemo(() => {
    const padT = 11;
    const padB = 10;
    const h = bpmHeight - padT - padB;
    const yOf = (b: number) => {
      const clamped = Math.min(bpmScale.high, Math.max(bpmScale.low, b));
      return padT + (1 - (clamped - bpmScale.low) / Math.max(1, bpmScale.high - bpmScale.low)) * h;
    };
    const baseY = yOf(bpmScale.low);

    let lineD = "";
    let areaD = "";
    let prevX: number | null = null;
    let firstX: number | null = null;
    for (const slot of visibleSlots) {
      const bpm = slot.track.bpm;
      if (!bpm || bpm <= 0) {
        prevX = null;
        continue;
      }
      const x1 = Math.max(PAD_L, toX(slot.slotStart));
      const x2 = Math.min(PAD_L + innerW, toX(slot.slotEnd));
      const y = yOf(bpm);
      if (prevX === null) {
        lineD += `M${x1.toFixed(1)},${y.toFixed(1)}L${x2.toFixed(1)},${y.toFixed(1)}`;
        firstX = x1;
      } else {
        lineD += `L${x1.toFixed(1)},${y.toFixed(1)}L${x2.toFixed(1)},${y.toFixed(1)}`;
      }
      prevX = x2;
    }
    if (lineD && firstX !== null && prevX !== null) {
      areaD = `${lineD}L${prevX.toFixed(1)},${baseY.toFixed(1)}L${firstX.toFixed(1)},${baseY.toFixed(1)}Z`;
    }

    const placed: PlacedBox[] = [];
    const stepLabels: {
      id: number; x: number; y1: number; y2: number; lx: number; ly: number;
      anchor: "start" | "middle" | "end"; text: string; color: string; pill: boolean; estW: number;
    }[] = [];

    const visibleSteps = transitionMeta
      .filter(m => m.tr.seamTime >= viewport.start && m.tr.seamTime <= viewport.end && m.bpmDelta !== null && Math.abs(m.bpmDelta) >= 0.05)
      .sort((a, b) => Math.abs(b.check.change ?? 0) - Math.abs(a.check.change ?? 0));

    for (const m of visibleSteps) {
      const aBpm = tracks[m.tr.fromIndex]?.bpm;
      const bBpm = tracks[m.tr.toIndex]?.bpm;
      if (!aBpm || !bBpm) continue;
      const tx = toX(m.tr.seamTime);
      const y1 = yOf(aBpm);
      const y2 = yOf(bBpm);
      const pct = m.check.change ?? 0;
      const absPct = Math.abs(pct);
      const col = m.severity === "broken" || absPct >= 3 ? "var(--lane-alarm)" : (absPct >= 1.5 ? "var(--lane-warn)" : "var(--lane-bpm)");
      const delta = m.bpmDelta!;
      const roundedDelta = Math.abs(delta - Math.round(delta)) < 0.05 ? `${delta > 0 ? "+" : ""}${Math.round(delta)}` : signed(delta, 1);
      const text = absPct >= 2 ? `${roundedDelta} (${signed(pct, 1)}%)` : roundedDelta;
      const estW = text.length * 5.6 + 8;

      let anchor: "start" | "middle" | "end";
      let lx: number;
      let ly: number;
      if (absPct >= 3) {
        anchor = tx - estW > PAD_L + 4 ? "end" : "start";
        lx = anchor === "end" ? tx - 5 : tx + 5;
        // The pill sits beside the seam, clear of the plateau it leaves:
        // under that line for a drop, over it for a rise.
        ly = delta < 0 ? Math.min(bpmHeight - 4, y1 + 13) : Math.max(11, y1 - 5);
      } else if (delta > 0) {
        anchor = tx + estW / 2 > PAD_L + innerW ? "end" : "middle";
        lx = anchor === "end" ? tx - 3 : tx;
        ly = Math.max(10, Math.min(y1, y2) - 4);
      } else {
        anchor = tx + estW / 2 > PAD_L + innerW ? "end" : "middle";
        lx = anchor === "end" ? tx - 3 : tx;
        ly = Math.min(bpmHeight - 3, Math.max(y1, y2) + 10);
      }
      const boxL = anchor === "end" ? lx - estW : anchor === "start" ? lx : lx - estW / 2;
      const boxR = boxL + estW;
      const collides = placed.some(p => !(boxR + 4 < p.l || boxL - 4 > p.r) && Math.abs(ly - p.y) < 15);
      if (!collides || absPct >= 3) {
        placed.push({ l: boxL - 3, r: boxR + 3, y: ly });
        stepLabels.push({ id: m.tr.index, x: tx, y1, y2, lx, ly, anchor, text, color: col, pill: absPct >= 2, estW });
      }
    }

    const plateauLabels: { id: string; x: number; y: number; text: string }[] = [];
    let pStart = 0;
    while (pStart < visibleSlots.length) {
      const b0 = visibleSlots[pStart]!.track.bpm;
      let pEnd = pStart + 1;
      while (pEnd < visibleSlots.length && visibleSlots[pEnd]!.track.bpm === b0) pEnd++;
      if (b0 && b0 > 0) {
        const x1 = Math.max(PAD_L, toX(visibleSlots[pStart]!.slotStart));
        const x2 = Math.min(PAD_L + innerW, toX(visibleSlots[pEnd - 1]!.slotEnd));
        if (x2 - x1 >= 38) {
          const cx = (x1 + x2) / 2;
          const y = yOf(b0);
          const below = Math.min(bpmHeight - 4, y + 11);
          const above = Math.max(10, y - 5);
          // Try the roomier side of the line first, then the other one.
          const sides = y < padT + 14 ? [below, above] : [above, below];
          const ly = sides.find(c => !placed.some(p => !(cx + 15 < p.l || cx - 15 > p.r) && Math.abs(c - p.y) < 11));
          if (ly !== undefined) {
            placed.push({ l: cx - 15, r: cx + 15, y: ly });
            plateauLabels.push({ id: visibleSlots[pStart]!.track.id, x: cx, y: ly, text: b0.toFixed(0) });
          }
        }
      }
      pStart = pEnd;
    }

    return { yOf, lineD, areaD, stepLabels, plateauLabels };
  }, [bpmScale, visibleSlots, toX, innerW, transitionMeta, viewport.start, viewport.end, tracks]);

  // Overview silhouette across the whole set (only computed when zoomed in).
  const overviewPath = useMemo(() => {
    if (!zoomedIn || !timeline.slots.length) return "";
    const h = 20;
    const fullVp = { start: 0, end: totalSec };
    let d = "";
    for (const slot of timeline.slots) {
      const m = slot.track.measuredSummary ?? slot.track.intensity;
      if (m == null) continue;
      const x1 = timeToX(slot.slotStart, fullVp, PAD_L, innerW);
      const x2 = timeToX(slot.slotEnd, fullVp, PAD_L, innerW);
      const norm = (Math.min(intScale.high, Math.max(intScale.low, m)) - intScale.low) / Math.max(1e-6, intScale.high - intScale.low);
      const y = h - 2 - norm * (h - 5);
      d += d === "" ? `M${x1.toFixed(1)},${y.toFixed(1)}L${x2.toFixed(1)},${y.toFixed(1)}` : `L${x1.toFixed(1)},${y.toFixed(1)}L${x2.toFixed(1)},${y.toFixed(1)}`;
    }
    return d;
  }, [zoomedIn, timeline.slots, totalSec, innerW, intScale]);

  // Collision-filtered key-move badges.
  const keyMoveItems = useMemo(() => {
    const prio: Record<KeyMoveKind, number> = { clash: 5, lift: 4, wind: 4, smooth: 2, same: 1, unknown: 1 };
    const vis = transitionMeta.filter(m => m.tr.seamTime >= viewport.start && m.tr.seamTime <= viewport.end);
    const ordered = [...vis].sort((a, b) => prio[b.move.kind] - prio[a.move.kind]);
    const placed: { l: number; r: number }[] = [];
    return ordered.map(m => {
      const x = toX(m.tr.seamTime);
      const bw = Math.max(15, m.move.badge.length * 5.6 + 6);
      const l = x - bw / 2;
      const r = x + bw / 2;
      const isSel = selectedTransition === m.tr.index;
      const collides = placed.some(p => !(r + 1.5 < p.l || l - 1.5 > p.r));
      const dotOnly = collides && m.move.kind !== "clash" && !isSel;
      if (!dotOnly) placed.push({ l, r });
      return { m, x, bw, l, isSel, dotOnly };
    });
  }, [transitionMeta, viewport.start, viewport.end, toX, selectedTransition]);

  // Shared vertical gridlines + selection + broken/rough lines helper.
  const renderSharedGuides = (h: number, showSeams: boolean) => (
    <g>
      <rect x={0} y={0} width={PAD_L - 1} height={h} className={styles.gutterBg} />
      <line x1={PAD_L - 1} y1={0} x2={PAD_L - 1} y2={h} className={styles.gutterBorder} />
      {selectedIdx >= 0 && timeline.slots[selectedIdx] ? (() => {
        const s = timeline.slots[selectedIdx];
        if (!s || s.slotEnd < viewport.start || s.slotStart > viewport.end) return null;
        const x1 = Math.max(PAD_L, toX(s.slotStart));
        const x2 = Math.min(PAD_L + innerW, toX(s.slotEnd));
        return <rect x={x1} y={0} width={Math.max(1, x2 - x1)} height={h} className={styles.selBand} />;
      })() : null}
      {playingIdx >= 0 && playingIdx !== selectedIdx && timeline.slots[playingIdx] ? (() => {
        const s = timeline.slots[playingIdx];
        if (!s || s.slotEnd < viewport.start || s.slotStart > viewport.end) return null;
        const x1 = Math.max(PAD_L, toX(s.slotStart));
        const x2 = Math.min(PAD_L + innerW, toX(s.slotEnd));
        return <rect x={x1} y={0} width={Math.max(1, x2 - x1)} height={h} className={styles.playingBand} />;
      })() : null}
      {ticks.filter(t => t.major).map(t => (
        <line key={t.time} x1={toX(t.time)} y1={0} x2={toX(t.time)} y2={h} className={styles.gridLine} />
      ))}
      {showSeams ? timeline.transitions.map(tr => {
        if (tr.seamTime < viewport.start || tr.seamTime > viewport.end) return null;
        const x = toX(tr.seamTime);
        return <line key={tr.index} x1={x} y1={0} x2={x} y2={h} className={styles.seamLine} />;
      }) : null}
      {flaggedTransitions.map(m => {
        if (m.tr.seamTime < viewport.start || m.tr.seamTime > viewport.end) return null;
        const x = toX(m.tr.seamTime);
        return (
          <line
            key={`flag-${m.tr.index}`}
            x1={x}
            y1={0}
            x2={x}
            y2={h}
            className={m.severity === "broken" ? styles.brokenLine : styles.roughLine}
          />
        );
      })}
      {selectedTransition !== null && timeline.transitions[selectedTransition] ? (() => {
        const tr = timeline.transitions[selectedTransition];
        if (!tr || tr.seamTime < viewport.start || tr.seamTime > viewport.end) return null;
        const x = toX(tr.seamTime);
        return <line x1={x} y1={0} x2={x} y2={h} className={styles.selTransLine} />;
      })() : null}
    </g>
  );

  // Pointer interactions: crosshair, wheel zoom/pan, drag pan, click plays the track under the pointer from that place.
  const updateCrosshair = useCallback((clientX: number, rect: DOMRect, pinTime?: string) => {
    const x = Math.max(PAD_L, Math.min(rect.width - PAD_R, clientX - rect.left));
    const t = toT(x);
    setHoverTime(t);
    if (crosshairLineRef.current) {
      crosshairLineRef.current.style.display = "block";
      crosshairLineRef.current.style.left = `${x.toFixed(1)}px`;
    }
    const clock = crosshairClockRef.current;
    if (clock) {
      const now = formatPrimaryTime(t);
      clock.textContent = pinTime ? `${now} · Pinned to ${pinTime}` : now;
      clock.style.display = "block";
      const halfWidth = pinTime ? clock.offsetWidth / 2 : 22;
      const clampedX = Math.max(PAD_L + halfWidth, Math.min(rect.width - PAD_R - halfWidth, x));
      clock.style.left = `${clampedX.toFixed(1)}px`;
    }
  }, [toT, formatPrimaryTime]);

  const hideCrosshair = useCallback(() => {
    setHoverTime(null);
    if (crosshairLineRef.current) crosshairLineRef.current.style.display = "none";
    if (crosshairClockRef.current) crosshairClockRef.current.style.display = "none";
  }, []);

  const handleWheel = useCallback((e: React.WheelEvent<HTMLDivElement>) => {
    const plot = (e.target as HTMLElement).closest<HTMLElement>("[data-lane-plot]");
    if (!plot) return;
    const rect = plot.getBoundingClientRect();
    const x = Math.max(PAD_L, Math.min(rect.width - PAD_R, e.clientX - rect.left));
    if (e.ctrlKey || e.metaKey) {
      e.preventDefault();
      const anchor = toT(x);
      const factor = Math.exp(-e.deltaY * 0.0045);
      onViewportChange(zoomAround(viewport, totalSec, factor, anchor));
      return;
    }
    if (zoomedIn) {
      const deltaPx = Math.abs(e.deltaX) > 0.5 ? e.deltaX : e.shiftKey ? e.deltaY : 0;
      if (Math.abs(deltaPx) > 0.5) {
        e.preventDefault();
        const span = viewport.end - viewport.start;
        onViewportChange(panBy(viewport, totalSec, (deltaPx / innerW) * span));
      }
    }
  }, [innerW, onViewportChange, toT, totalSec, viewport, zoomedIn]);

  const handlePointerDown = useCallback((e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    const plot = (e.target as HTMLElement).closest<HTMLElement>("[data-lane-plot]");
    if (!plot) return;
    dragRef.current = { pointerId: e.pointerId, startX: e.clientX, startViewport: viewport, moved: false };
    if (zoomedIn) plot.setPointerCapture(e.pointerId);
  }, [viewport, zoomedIn]);

  const handlePointerMove = useCallback((e: React.PointerEvent<HTMLDivElement>) => {
    const plot = (e.target as HTMLElement).closest<HTMLElement>("[data-lane-plot]");
    if (dragRef.current && dragRef.current.pointerId === e.pointerId && zoomedIn) {
      const dx = e.clientX - dragRef.current.startX;
      if (Math.abs(dx) > 4) {
        dragRef.current.moved = true;
        setPanning(true);
      }
      if (dragRef.current.moved) {
        const span = dragRef.current.startViewport.end - dragRef.current.startViewport.start;
        onViewportChange(panBy(dragRef.current.startViewport, totalSec, -(dx / innerW) * span));
      }
    }
    if (plot) {
      const id = (e.target as Element).closest("[data-lane-track]")?.getAttribute("data-lane-track");
      updateCrosshair(e.clientX, plot.getBoundingClientRect(), id ? pinTimes?.get(id) : undefined);
    } else {
      hideCrosshair();
    }
  }, [zoomedIn, innerW, totalSec, onViewportChange, updateCrosshair, hideCrosshair, pinTimes]);

  const handlePointerUp = useCallback((e: React.PointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current;
    dragRef.current = null;
    setPanning(false);
    if (!drag || drag.moved) return;

    const plot = (e.target as HTMLElement).closest<HTMLElement>("[data-lane-plot]");
    if (!plot) return;
    const rect = plot.getBoundingClientRect();
    const x = e.clientX - rect.left;
    if (x < PAD_L) return;

    const laneId = plot.dataset.lanePlot;
    const nearTr = nearestTransitionAtX(timeline, viewport, x, PAD_L, innerW, 10);
    if (nearTr !== null && (laneId === "ruler" || laneId === "key")) {
      onSelectTransition(nearTr);
      return;
    }

    const t = toT(x);
    const idx = trackIndexAtTime(timeline, t);
    const slot = timeline.slots[idx];
    if (!slot) return;
    onSelectTrack(slot.track);
    // A click is a place in the set: the track under it plays from there,
    // whether or not it is the one loaded, so the DJ can skip around the plan.
    const at = deckPositionForSetTime(slot, t);
    if (loadedTrackId === slot.track.id) onSeekTrack(slot.track, at);
    else if (slot.track.row) onPlayTrack(slot.track, at);
  }, [timeline, viewport, innerW, toT, onSelectTransition, onSelectTrack, loadedTrackId, onSeekTrack, onPlayTrack]);

  // Overview lens dragging / clicking.
  const handleOverviewPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    const x = e.clientX - rect.left;
    const fullVp = { start: 0, end: totalSec };
    const lx1 = timeToX(viewport.start, fullVp, PAD_L, innerW);
    const lx2 = timeToX(viewport.end, fullVp, PAD_L, innerW);
    const span = viewport.end - viewport.start;
    e.currentTarget.setPointerCapture(e.pointerId);
    if (x >= lx1 && x <= lx2) {
      ovDragRef.current = { pointerId: e.pointerId, mode: "move", startX: e.clientX, startViewport: viewport };
    } else {
      const targetT = xToTime(x, fullVp, PAD_L, innerW);
      const start = Math.max(0, Math.min(totalSec - span, targetT - span / 2));
      const jumped = { start, end: start + span };
      onViewportChange(jumped);
      ovDragRef.current = { pointerId: e.pointerId, mode: "jump", startX: e.clientX, startViewport: jumped };
    }
  };

  const handleOverviewPointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const drag = ovDragRef.current;
    if (!drag || drag.pointerId !== e.pointerId) return;
    const dx = e.clientX - drag.startX;
    onViewportChange(panBy(drag.startViewport, totalSec, (dx / innerW) * totalSec));
  };

  const handleOverviewPointerUp = () => {
    ovDragRef.current = null;
  };

  // Telemetry & lane rail active track (cursor wins over selection; empty when neither).
  const hasActive = hoverTime !== null || selectedIdx >= 0;
  const activeIdx = hoverTime !== null
    ? trackIndexAtTime(timeline, hoverTime)
    : selectedIdx;
  const activeSlot = activeIdx >= 0 ? timeline.slots[activeIdx] : undefined;
  const activeTrack = activeSlot?.track;
  const activeClock = hoverTime !== null ? hoverTime : (activeSlot?.trackStart ?? 0);
  const activeLocal = activeSlot ? deckPositionForSetTime(activeSlot, activeClock) : 0;
  const liveInt = activeSlot
    ? (hoverTime !== null ? sampleIntensityAt(activeSlot, hoverTime) : null) ?? activeTrack?.measuredSummary ?? activeTrack?.intensity ?? null
    : null;
  const activeTarget = recipe && activeIdx >= 0 ? (targets[activeIdx] ?? activeTrack?.target_intensity ?? null) : null;
  const activeInMeta = activeIdx > 0 ? transitionMeta[activeIdx - 1] : undefined;
  const activeEnergy = activeTrack ? trackEnergy(activeTrack) : null;
  const activeCamelot = activeTrack ? camelotParts(activeTrack.key) : null;

  // A track measured by another method version than the plan's has no curve here, but it is not unmeasured.
  const missingCurveIds = useMemo(() => missingCurveTrackIds(tracks), [tracks]);
  const missingCurveCount = missingCurveIds.length;
  // The per-track summary by its true name: the mean under version 2, the track at its hardest under version 3.
  const summaryLabel = (track: PlanTrack | undefined) => track?.measuredSummary != null
    ? `${summaryName(intensityVersion)} ${track.measuredSummary.toFixed(2)}`
    : track?.otherVersion && track.intensity != null
      ? `${summaryName(intensityVersion)} ${track.intensity.toFixed(2)} as built`
      : "no curve";
  const missingEnergyCount = tracks.reduce((n, t) => n + Number(trackEnergy(t) === null), 0);
  const minBpmSeen = tracks.reduce<number | null>((acc, t) => (t.bpm ? (acc === null ? t.bpm : Math.min(acc, t.bpm)) : acc), null);
  const maxBpmSeen = tracks.reduce<number | null>((acc, t) => (t.bpm ? (acc === null ? t.bpm : Math.max(acc, t.bpm)) : acc), null);

  const bpmDeltaTip = activeInMeta
    ? activeInMeta.bpmDelta === null
      ? "tempo unknown"
      : Math.abs(activeInMeta.bpmDelta) < 0.05
        ? "steady (0.0%)"
        : `${signed(activeInMeta.bpmDelta, 1)} (${signed(activeInMeta.check.change ?? 0, 1)}%)`
    : "opening tempo";
  const bpmGutterTip = [
    minBpmSeen != null && maxBpmSeen != null ? `${Math.round(minBpmSeen)}–${Math.round(maxBpmSeen)} BPM` : null,
    hasActive ? bpmDeltaTip : null,
  ].filter(Boolean).join(" · ");
  const intGutterTip = [
    hasActive ? summaryLabel(activeTrack) : null,
    activeTarget != null ? `target ${activeTarget.toFixed(2)}` : null,
    `Solid: curve · Bar: ${summaryName(intensityVersion)}${recipe ? " · Dashed: target" : ""}`,
  ].filter(Boolean).join(" · ");
  const keyGutterTip = hasActive
    ? (activeInMeta ? activeInMeta.move.label : "opening key")
    : "Camelot key and transition moves";
  const energyGutterTip = missingEnergyCount > 0 ? `${missingEnergyCount} unrated` : "Energy (1–5)";
  const clockGutterTip = `${tracks.length} tracks · ${formatClock(timeline.totalSec)}${timeline.estimated ? " est." : ""}`;

  const rulerHeight = 26;
  const tracksHeight = 28;
  const keyHeight = 44;
  const energyHeight = 28;
  const keyRibbonH = Math.round(keyHeight * 0.56);
  const keyMoveH = keyHeight - keyRibbonH;

  return (
    <div className={styles.root} data-testid="set-plan-lanes">
      {/* Live telemetry strip: one short line, values only; blank when nothing is hovered or selected */}
      <div className={styles.telemetry} data-testid="lanes-telemetry" data-empty={!hasActive || undefined}>
        {hasActive && activeTrack && activeSlot ? (
          <>
            <span className={styles.telemItem} title={hasWallClock ? `Running time ${formatClock(activeClock)}` : undefined}>
              <span className={styles.telemVal}>{formatPrimaryTime(activeClock)}</span>
              <span className={styles.telemSub}>({formatClock(activeLocal)}/{formatClock(activeSlot.duration)})</span>
            </span>
            <span className={styles.telemTrack} title={`${activeTrack.title}${activeTrack.row?.artist ? ` — ${activeTrack.row.artist}` : ""}`}>
              #{activeIdx + 1} {activeTrack.title}
              {activeTrack.row?.artist ? <span className={styles.telemArtist}> — {activeTrack.row.artist}</span> : null}
            </span>
            {activeTrack.otherVersion ? (
              <span className={styles.telemSub} title={summaryLabel(activeTrack)}>
                {summaryLabel(activeTrack)}
              </span>
            ) : activeTarget != null ? (
              <span className={`${styles.telemSub} ${styles.telemHideNarrow}`} title={`Target ${activeTarget.toFixed(2)}`}>
                → {activeTarget.toFixed(2)}
              </span>
            ) : null}
            {activeInMeta ? (
              <span
                className={`${styles.telemVal} ${styles.telemHideNarrow}`}
                style={{ color: moveColor(activeInMeta.move.kind) }}
                title={activeInMeta.move.label}
              >
                {activeInMeta.move.badge}
              </span>
            ) : null}
          </>
        ) : null}
      </div>

      {/* Overview strip (only shown when zoomed in) */}
      {zoomedIn ? (
        <div className={styles.overviewRow} data-testid="lanes-overview">
          <div className={styles.overviewHead}>
            <span>OVERVIEW</span>
            <span>{zoom.toFixed(1)}×</span>
          </div>
          <div
            className={styles.overviewPlot}
            role="slider"
            aria-label="Zoomed window in full set"
            aria-valuemin={0}
            aria-valuemax={Math.round(totalSec)}
            aria-valuenow={Math.round(viewport.start)}
            onPointerDown={handleOverviewPointerDown}
            onPointerMove={handleOverviewPointerMove}
            onPointerUp={handleOverviewPointerUp}
          >
            <svg viewBox={`0 0 ${plotWidth} 22`} preserveAspectRatio="none" aria-hidden="true">
              <rect x={0} y={0} width={PAD_L - 1} height={22} className={styles.gutterBg} />
              <line x1={PAD_L - 1} y1={0} x2={PAD_L - 1} y2={22} className={styles.gutterBorder} />
              {overviewPath ? <path d={overviewPath} className={styles.ovCurve} /> : null}
              {flaggedTransitions.map(m => {
                const ox = PAD_L + (m.tr.seamTime / totalSec) * innerW;
                return (
                  <line
                    key={m.tr.index}
                    x1={ox}
                    y1={1}
                    x2={ox}
                    y2={21}
                    stroke={m.severity === "broken" ? "var(--lane-alarm)" : "var(--lane-warn)"}
                    strokeWidth={1.2}
                  />
                );
              })}
              {(() => {
                const lx1 = PAD_L + (viewport.start / totalSec) * innerW;
                const lx2 = PAD_L + (viewport.end / totalSec) * innerW;
                return (
                  <>
                    <rect x={PAD_L} y={0} width={Math.max(0, lx1 - PAD_L)} height={22} className={styles.ovShade} />
                    <rect x={lx2} y={0} width={Math.max(0, PAD_L + innerW - lx2)} height={22} className={styles.ovShade} />
                    <rect x={lx1} y={1} width={Math.max(6, lx2 - lx1)} height={20} rx={2} className={styles.ovLens} />
                  </>
                );
              })()}
              <line
                ref={overviewPlayheadRef}
                x1={0}
                y1={0}
                x2={0}
                y2={22}
                stroke="var(--role-accent)"
                strokeWidth={2}
                style={{ display: "none" }}
              />
            </svg>
          </div>
        </div>
      ) : null}

      {/* Stacked 6-lane instrument deck */}
      <div
        ref={deckRef}
        className={styles.deck}
        tabIndex={0}
        role="region"
        aria-label="Set plan lanes on one clock"
        onWheel={handleWheel}
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={handlePointerUp}
        onPointerLeave={hideCrosshair}
      >
        {/* Lane 1: Clock ruler & rough/broken transition flags */}
        <div className={`${styles.laneRow} ${styles.laneRuler}`}>
          <div className={styles.laneHead} title={clockGutterTip}>
            <div className={styles.laneHeadTop}>
              <span className={styles.laneName}>CLOCK</span>
            </div>
          </div>
          <div ref={rulerPlotRef} className={styles.lanePlot} data-lane-plot="ruler" data-panning={panning || undefined}>
            <svg viewBox={`0 0 ${plotWidth} ${rulerHeight}`} preserveAspectRatio="none" aria-hidden="true">
              <rect x={0} y={0} width={PAD_L - 1} height={rulerHeight} className={styles.gutterBg} />
              <line x1={PAD_L - 1} y1={0} x2={PAD_L - 1} y2={rulerHeight} className={styles.gutterBorder} />
              {flaggedTransitions.length > 0 ? (
                <text x={PAD_L - 5} y={rulerHeight - 3} textAnchor="end" className={styles.axisLabelAlarm}>!</text>
              ) : null}
              <line x1={PAD_L} y1={16} x2={plotWidth} y2={16} className={styles.seamLine} />
              {ticks.map(t => {
                const x = toX(t.time);
                return (
                  <g key={t.time}>
                    <line x1={x} y1={t.major ? 11 : 13} x2={x} y2={16} className={t.major ? styles.tickMajor : styles.tickMinor} />
                    {t.major && (viewport.end < totalSec - 1 || toX(totalSec) - x > 9 + 7 * (formatPrimaryTime(totalSec).length + t.label.length / 2)) ? (
                      <text x={x === PAD_L ? x + 2 : x} y={10} textAnchor={x <= PAD_L + 4 ? "start" : "middle"} className={styles.tickLabel}>
                        {t.label}
                      </text>
                    ) : null}
                  </g>
                );
              })}
              {viewport.end >= totalSec - 1 ? (() => {
                const ex = toX(totalSec);
                return (
                  <g>
                    <line x1={ex} y1={9} x2={ex} y2={rulerHeight} className={styles.endClockLine} />
                    <text x={ex - 3} y={10} textAnchor="end" className={styles.endClockLabel}>
                      {formatPrimaryTime(totalSec)}
                    </text>
                  </g>
                );
              })() : null}
              {flaggedTransitions.map(m => {
                if (m.tr.seamTime < viewport.start || m.tr.seamTime > viewport.end) return null;
                const x = toX(m.tr.seamTime);
                const isSel = selectedTransition === m.tr.index;
                const r = isSel ? 5 : 4;
                const col = m.severity === "broken" ? "var(--lane-alarm)" : "var(--lane-warn)";
                return (
                  <polygon
                    key={m.tr.index}
                    points={`${x - r},18 ${x + r},18 ${x},${rulerHeight - 2}`}
                    fill={col}
                    stroke={isSel ? "var(--role-text-bright)" : "var(--role-ground)"}
                    strokeWidth={isSel ? 1.2 : 0.7}
                  />
                );
              })}
            </svg>
          </div>
        </div>

        {sections.length > 0 && <div className={styles.laneRow} style={{ height: 15 }}>
          <div className={styles.laneHead} />
          <div className={styles.lanePlot}>
            <svg viewBox={`0 0 ${plotWidth} 15`} preserveAspectRatio="none" aria-label="Sections">
              {sections.filter(s => s.end > viewport.start && s.start < viewport.end).map(s => {
                const x = Math.max(PAD_L, toX(s.start));
                const end = Math.min(PAD_L + innerW, toX(s.end));
                return <g key={s.start} data-section-band>
                  <title>{s.name}</title>
                  <path d={`M${x},14v-12h${Math.max(0, end - x - 1)}`} className={styles.gutterBorder} fill="none" />
                  <text x={x + 4} y={12} className={styles.tickLabel}>{ellipsize(s.name, Math.floor((end - x - 5) / 6))}</text>
                </g>;
              })}
            </svg>
          </div>
        </div>}

        {/* Lane 2: Track blocks */}
        <div className={`${styles.laneRow} ${styles.laneTracks}`}>
          <div className={styles.laneHead}>
            <div className={styles.laneHeadTop}>
              <span className={styles.laneName}>TRACKS</span>
              <span className={styles.laneReadout}>
                {hasActive && activeIdx >= 0 ? `#${activeIdx + 1}` : ""}
              </span>
            </div>
          </div>
          <div className={styles.lanePlot} data-lane-plot="tracks" data-panning={panning || undefined}>
            <svg viewBox={`0 0 ${plotWidth} ${tracksHeight}`} preserveAspectRatio="none">
              <defs>
                <pattern id={`ovHatch-${uid}`} width="4" height="4" patternUnits="userSpaceOnUse" patternTransform="rotate(45)">
                  <line x1="0" y1="0" x2="0" y2="4" stroke="var(--role-accent)" strokeOpacity="0.45" strokeWidth="1.2" />
                </pattern>
              </defs>
              <rect x={0} y={0} width={PAD_L - 1} height={tracksHeight} className={styles.gutterBg} />
              <line x1={PAD_L - 1} y1={0} x2={PAD_L - 1} y2={tracksHeight} className={styles.gutterBorder} />
              {visibleSlots.map(slot => {
                const x1 = Math.max(PAD_L, toX(slot.slotStart));
                const x2 = Math.min(PAD_L + innerW, toX(slot.slotEnd));
                const bw = Math.max(1, x2 - x1);
                const isSel = slot.index === selectedIdx;
                const isPlaying = slot.index === playingIdx;
                const cls = isSel ? styles.trackBlockSel : (slot.index % 2 === 0 ? styles.trackBlockEven : styles.trackBlockOdd);
                const numStr = String(slot.index + 1);
                const maxChars = Math.floor((bw - 6) / 5.2);
                const laneLabel = laneTrackLabel(slot.track.title);
                const startClockLabel = hasWallClock
                  ? `${formatPrimaryTime(slot.trackStart)} (${formatClock(slot.trackStart)})`
                  : formatClock(slot.trackStart);
                return (
                  <g
                    key={slot.track.id}
                    data-lane-track={slot.track.id}
                    data-selected={isSel || undefined}
                    data-playing={isPlaying || undefined}
                    aria-label={`Lane ${slot.index + 1}: ${slot.track.title}`}
                  >
                    <title>{`${slot.index + 1}. ${slot.track.title}${slot.track.row?.artist ? ` — ${slot.track.row.artist}` : ""} · ${startClockLabel}${pinTimes?.has(slot.track.id) ? ` · Pinned to ${pinTimes.get(slot.track.id)}` : ""}`}</title>
                    <rect x={x1} y={1} width={bw} height={tracksHeight - 2} className={`${cls}${isPlaying && !isSel ? ` ${styles.trackBlockPlay}` : ""}`} />
                    {pinTimes?.has(slot.track.id) && <path d={`M${x2 - 7} 2h6l-3 6z`} fill="var(--role-accent)" />}
                    {isSel ? <rect x={x1} y={1} width={bw} height={2} fill="var(--role-accent)" /> : null}
                    {isPlaying ? <circle cx={Math.min(x2 - 4, x1 + bw - 5)} cy={6.5} r={2.5} className={styles.trackPlayDot} /> : null}
                    {bw >= 34 ? (
                      <>
                        <text x={x1 + 3.5} y={11} className={isSel ? styles.trackNumSel : styles.trackNum}>{numStr}</text>
                        <text x={x1 + 3.5} y={tracksHeight - 6} className={isSel ? styles.trackTitleSel : styles.trackTitle}>
                          {ellipsize(laneLabel, maxChars)}
                        </text>
                      </>
                    ) : bw >= 13 ? (
                      <text x={x1 + bw / 2} y={tracksHeight / 2 + 3} textAnchor="middle" className={isSel ? styles.trackNumSel : styles.trackNum}>
                        {numStr}
                      </text>
                    ) : null}
                  </g>
                );
              })}
              {/* Overlap crossfade notches along bottom edge */}
              {timeline.transitions.map(tr => {
                if (tr.overlapSeconds <= 0 || tr.overlapEnd < viewport.start || tr.overlapStart > viewport.end) return null;
                const ox1 = Math.max(PAD_L, toX(tr.overlapStart));
                const ox2 = Math.min(PAD_L + innerW, toX(tr.overlapEnd));
                if (ox2 <= ox1) return null;
                return <rect key={`ov-${tr.index}`} x={ox1} y={tracksHeight - 5} width={Math.max(1.5, ox2 - ox1)} height={4} fill={`url(#ovHatch-${uid})`} />;
              })}
              {flaggedTransitions.map(m => {
                if (m.tr.seamTime < viewport.start || m.tr.seamTime > viewport.end) return null;
                const x = toX(m.tr.seamTime);
                return (
                  <line
                    key={`tflag-${m.tr.index}`}
                    x1={x}
                    y1={0}
                    x2={x}
                    y2={tracksHeight}
                    className={m.severity === "broken" ? styles.brokenLine : styles.roughLine}
                  />
                );
              })}
            </svg>
          </div>
        </div>

        {/* Lane 3: Intensity (curve + per-track summary: mean under version 2, hardest under version 3 + Recipe target) */}
        <div className={styles.laneRow} style={{ height: intHeight }}>
          <div
            className={styles.laneHead}
            title={intGutterTip}
            data-summary={summaryName(intensityVersion)}
          >
            <div className={styles.laneHeadTop}>
              <span className={styles.laneName}>INTENSITY</span>
              <button
                type="button"
                className={styles.scaleBtn}
                data-testid="intensity-scale-toggle"
                data-scale-mode={scaleMode}
                aria-label={`Intensity scale ${intScale.low.toFixed(2)} to ${intScale.high.toFixed(2)}, click to switch`}
                title={`Scale ${intScale.low.toFixed(2)}–${intScale.high.toFixed(2)} · click to switch`}
                onClick={onToggleScaleMode}
              >
                <ChevronsUpDown size={11} aria-hidden="true" />
              </button>
            </div>
            {hasActive ? (
              <span className={styles.laneReadout} style={{ color: "var(--lane-intensity)" }}>
                {liveInt != null ? liveInt.toFixed(2) : "—"}
                {activeTrack?.unchecked ? "…" : ""}
              </span>
            ) : null}
          </div>
          <div
            className={styles.lanePlot}
            data-lane-plot="intensity"
            data-panning={panning || undefined}
            role="img"
            aria-label={`Intensity lane, scale ${intScale.low.toFixed(2)} to ${intScale.high.toFixed(2)}`}
          >
            <svg viewBox={`0 0 ${plotWidth} ${intHeight}`} preserveAspectRatio="none" aria-hidden="true">
              {renderSharedGuides(intHeight, true)}
              {intScale.ticks.map((tv, idx) => {
                const y = intensityGeometry.yOf(tv);
                const isBottom = idx === intScale.ticks.length - 1;
                const label = isBottom && intScale.clippedBelow ? `${tv.toFixed(2)}↓` : tv.toFixed(2);
                return (
                  <g key={tv}>
                    <line x1={PAD_L} y1={y} x2={PAD_L + innerW} y2={y} className={styles.gridLine} />
                    <text x={PAD_L - 4} y={y + 3} textAnchor="end" className={styles.axisLabel}>{label}</text>
                  </g>
                );
              })}
              {intensityGeometry.deviations.map(d => (
                <rect key={`dev-${d.id}`} x={d.x} y={d.y} width={d.w} height={d.h} className={d.hot ? styles.intDevHot : styles.intDevCold} />
              ))}
              {intensityGeometry.allAreaD ? <path d={intensityGeometry.allAreaD} className={styles.intArea} /> : null}
              {intensityGeometry.allCurveD ? <path d={intensityGeometry.allCurveD} className={styles.intCurve} /> : null}
              {intensityGeometry.selCurveD ? <path d={intensityGeometry.selCurveD} className={styles.intCurveSel} /> : null}
              {intensityGeometry.missingLines.map(m => (
                <line key={`miss-${m.id}`} x1={m.x1} y1={intHeight - 7} x2={m.x2} y2={intHeight - 7} className={styles.intMissing} />
              ))}
              {intensityGeometry.meanBars.map(m => (
                <g key={`mean-${m.id}`}>
                  <line x1={m.x1} y1={m.y} x2={m.x2} y2={m.y} className={styles.intMeanHalo} />
                  <line x1={m.x1} y1={m.y} x2={m.x2} y2={m.y} className={m.selected ? styles.intMeanSel : styles.intMean} />
                </g>
              ))}
              {intensityGeometry.targetD ? (
                <>
                  <path d={intensityGeometry.targetD} className={styles.intTargetHalo} />
                  <path d={intensityGeometry.targetD} className={styles.intTarget} />
                </>
              ) : null}
            </svg>
          </div>
        </div>

        {/* Lane 4: BPM (stepped with change annotations) */}
        <div className={`${styles.laneRow} ${styles.laneBpm}`}>
          <div className={styles.laneHead} title={bpmGutterTip}>
            <div className={styles.laneHeadTop}>
              <span className={styles.laneName}>BPM</span>
              {hasActive ? (
                <span className={styles.laneReadout} style={{ color: "var(--lane-bpm)" }}>
                  {activeTrack?.bpm ? activeTrack.bpm.toFixed(1) : "—"}
                </span>
              ) : null}
            </div>
          </div>
          <div className={styles.lanePlot} data-lane-plot="bpm" data-panning={panning || undefined}>
            <svg viewBox={`0 0 ${plotWidth} ${bpmHeight}`} preserveAspectRatio="none" aria-hidden="true">
              {renderSharedGuides(bpmHeight, true)}
              {bpmScale.ticks.map(b => {
                const y = bpmGeometry.yOf(b);
                return (
                  <g key={b}>
                    <line x1={PAD_L} y1={y} x2={PAD_L + innerW} y2={y} className={styles.gridLine} />
                    <text x={PAD_L - 4} y={y + 3} textAnchor="end" className={styles.axisLabel}>{b}</text>
                  </g>
                );
              })}
              {bpmGeometry.areaD ? <path d={bpmGeometry.areaD} className={styles.bpmArea} /> : null}
              {bpmGeometry.lineD ? <path d={bpmGeometry.lineD} className={styles.bpmLine} /> : null}
              {selectedIdx >= 0 && timeline.slots[selectedIdx]?.track.bpm ? (() => {
                const s = timeline.slots[selectedIdx];
                if (!s || s.slotEnd < viewport.start || s.slotStart > viewport.end) return null;
                const y = bpmGeometry.yOf(s.track.bpm!);
                return (
                  <line
                    x1={Math.max(PAD_L, toX(s.slotStart))}
                    y1={y}
                    x2={Math.min(PAD_L + innerW, toX(s.slotEnd))}
                    y2={y}
                    className={styles.bpmSel}
                  />
                );
              })() : null}
              {bpmGeometry.stepLabels.map(s => {
                const pillX = s.anchor === "end" ? s.lx - s.estW + 3 : s.anchor === "start" ? s.lx - 3 : s.lx - s.estW / 2;
                return (
                  <g key={s.id}>
                    <line x1={s.x} y1={s.y1} x2={s.x} y2={s.y2} stroke={s.color} strokeWidth={s.pill ? 2.2 : 1.6} />
                    <circle cx={s.x} cy={s.y2} r={s.pill ? 2.6 : 2} fill={s.color} />
                    {s.pill ? (
                      <rect x={pillX} y={s.ly - 9} width={s.estW} height={11.5} rx={2} stroke={s.color} className={styles.bpmDeltaPill} />
                    ) : null}
                    <text x={s.lx} y={s.ly} fill={s.color} fontSize={s.pill ? 9 : 8.5} fontWeight={700} textAnchor={s.anchor}>
                      {s.text}
                    </text>
                  </g>
                );
              })}
              {bpmGeometry.plateauLabels.map(p => (
                <text key={p.id} x={p.x} y={p.y} textAnchor="middle" className={styles.bpmLabel}>{p.text}</text>
              ))}
            </svg>
          </div>
        </div>

        {/* Lane 5: Key (Camelot ribbon + move strip) */}
        <div className={`${styles.laneRow} ${styles.laneKey}`}>
          <div className={styles.laneHead} title={keyGutterTip}>
            <div className={styles.laneHeadTop}>
              <span className={styles.laneName}>KEY</span>
              {hasActive ? (
                <span className={styles.laneReadout} style={activeCamelot ? { color: `var(--cam-${activeCamelot.num})` } : undefined}>
                  {activeCamelot?.code ?? (activeTrack?.key || "—")}
                </span>
              ) : null}
            </div>
          </div>
          <div className={styles.lanePlot} data-lane-plot="key" data-panning={panning || undefined}>
            <svg viewBox={`0 0 ${plotWidth} ${keyHeight}`} preserveAspectRatio="none" aria-hidden="true">
              <rect x={0} y={0} width={PAD_L - 1} height={keyHeight} className={styles.gutterBg} />
              <line x1={PAD_L - 1} y1={0} x2={PAD_L - 1} y2={keyHeight} className={styles.gutterBorder} />
              {visibleSlots.map(slot => {
                const x1 = Math.max(PAD_L, toX(slot.slotStart));
                const x2 = Math.min(PAD_L + innerW, toX(slot.slotEnd));
                const bw = Math.max(1, x2 - x1);
                const cam = camelotParts(slot.track.key);
                const isSel = slot.index === selectedIdx;
                const hue = cam ? `var(--cam-${cam.num})` : "var(--role-border)";
                const fill = cam
                  ? `color-mix(in srgb, ${hue} ${cam.major ? "42%" : "28%"}, var(--role-panel))`
                  : "var(--role-panel)";
                const fontSize = bw < 19 ? 7.5 : bw < 28 ? 8.8 : 9.8;
                return (
                  <g key={slot.track.id}>
                    <rect
                      x={x1}
                      y={1}
                      width={bw}
                      height={keyRibbonH - 2}
                      fill={fill}
                      stroke={isSel ? "var(--role-text-bright)" : "var(--role-ground)"}
                      strokeWidth={isSel ? 1.4 : 1}
                    />
                    <rect x={x1 + 0.5} y={1} width={Math.max(0, bw - 1)} height={2.5} fill={hue} />
                    {cam?.major ? (
                      <rect x={x1 + 0.5} y={keyRibbonH - 3.5} width={Math.max(0, bw - 1)} height={2.5} fill={hue} />
                    ) : null}
                    {bw >= 15 ? (
                      <text
                        x={x1 + bw / 2}
                        y={keyRibbonH / 2 + 3.5}
                        textAnchor="middle"
                        fontSize={fontSize}
                        className={styles.keyLabel}
                      >
                        {cam?.code ?? (slot.track.key || "—")}
                      </text>
                    ) : null}
                  </g>
                );
              })}
              {/* Lower sub-band: key moves at transitions */}
              <rect x={PAD_L} y={keyRibbonH} width={plotWidth - PAD_L} height={keyMoveH} className={styles.keyMoveBg} />
              <line x1={PAD_L} y1={keyRibbonH + keyMoveH / 2} x2={PAD_L + innerW} y2={keyRibbonH + keyMoveH / 2} className={styles.keyMoveAxis} />
              {keyMoveItems.map(({ m, x, bw, l, isSel, dotOnly }) => {
                const col = moveColor(m.move.kind);
                const cy = keyRibbonH + keyMoveH / 2;
                if (dotOnly) {
                  return <circle key={m.tr.index} cx={x} cy={cy} r={2.2} fill={col} />;
                }
                const pillH = Math.min(14, keyMoveH - 3);
                const py = cy - pillH / 2;
                const bg = `color-mix(in srgb, ${col} ${m.move.kind === "clash" ? "24%" : "15%"}, var(--role-ground))`;
                return (
                  <g key={m.tr.index}>
                    <line x1={x} y1={keyRibbonH} x2={x} y2={keyRibbonH + 3.5} stroke={col} strokeWidth={m.move.kind === "clash" ? 1.5 : 1} />
                    <rect
                      x={l}
                      y={py}
                      width={bw}
                      height={pillH}
                      rx={2}
                      fill={bg}
                      stroke={isSel ? "var(--role-text-bright)" : m.move.kind === "clash" ? col : "none"}
                      strokeWidth={1}
                    />
                    <text
                      x={x}
                      y={cy + 3}
                      fill={col}
                      fontSize={8.5}
                      fontWeight={m.move.kind === "clash" ? 700 : 600}
                      textAnchor="middle"
                    >
                      {m.move.badge}
                    </text>
                  </g>
                );
              })}
            </svg>
          </div>
        </div>

        {/* Lane 6: Energy (DJ's 1..5 rating; unrated tracks draw empty hatched troughs) */}
        <div className={`${styles.laneRow} ${styles.laneEnergy}`}>
          <div className={styles.laneHead} title={energyGutterTip}>
            <div className={styles.laneHeadTop}>
              <span className={styles.laneName}>ENERGY</span>
              {hasActive ? (
                <span className={styles.laneReadout} style={activeEnergy !== null ? { color: energyColor(activeEnergy) } : undefined}>
                  {activeEnergy !== null ? `${activeEnergy}/5` : "—"}
                </span>
              ) : null}
            </div>
          </div>
          <div className={styles.lanePlot} data-lane-plot="energy" data-panning={panning || undefined}>
            <svg viewBox={`0 0 ${plotWidth} ${energyHeight}`} preserveAspectRatio="none" aria-hidden="true">
              <defs>
                <pattern id={`missEnergy-${uid}`} width="6" height="6" patternUnits="userSpaceOnUse" patternTransform="rotate(-45)">
                  <line x1="0" y1="0" x2="0" y2="6" stroke="var(--role-hairline)" strokeWidth="1.5" />
                </pattern>
              </defs>
              <rect x={0} y={0} width={PAD_L - 1} height={energyHeight} className={styles.gutterBg} />
              <line x1={PAD_L - 1} y1={0} x2={PAD_L - 1} y2={energyHeight} className={styles.gutterBorder} />
              <text x={PAD_L - 4} y={9.5} textAnchor="end" className={styles.axisLabel}>5</text>
              <text x={PAD_L - 4} y={energyHeight - 3} textAnchor="end" className={styles.axisLabel}>1</text>
              {visibleSlots.map(slot => {
                const x1 = Math.max(PAD_L, toX(slot.slotStart));
                const x2 = Math.min(PAD_L + innerW, toX(slot.slotEnd));
                const bw = Math.max(1, x2 - x1);
                const isSel = slot.index === selectedIdx;
                const energy = trackEnergy(slot.track);
                if (energy === null) {
                  return (
                    <g key={slot.track.id} data-energy-empty={slot.track.id}>
                      <rect
                        x={x1 + 0.5}
                        y={2}
                        width={Math.max(1, bw - 1)}
                        height={energyHeight - 4}
                        fill={`url(#missEnergy-${uid})`}
                        className={isSel ? styles.energyMissingSel : styles.energyMissing}
                      />
                      {bw >= 14 ? (
                        <text x={x1 + bw / 2} y={energyHeight / 2 + 3.5} textAnchor="middle" className={styles.energyDash}>—</text>
                      ) : null}
                    </g>
                  );
                }
                const col = energyColor(energy);
                const maxBarH = energyHeight - 4;
                const barH = Math.max(6, (energy / 5) * maxBarH);
                const by = energyHeight - 2 - barH;
                return (
                  <g key={slot.track.id} data-energy-level={energy}>
                    <rect x={x1 + 0.5} y={2} width={Math.max(1, bw - 1)} height={maxBarH} className={isSel ? styles.energyWellSel : styles.energyWell} />
                    <rect x={x1 + 1.5} y={by} width={Math.max(1, bw - 3)} height={barH} fill={col} fillOpacity={isSel ? 0.95 : 0.78} />
                    {bw >= 13 ? (
                      <text x={x1 + bw / 2} y={energyHeight - 4.5} textAnchor="middle" className={styles.energyNum}>{energy}</text>
                    ) : null}
                  </g>
                );
              })}
              {flaggedTransitions.map(m => {
                if (m.tr.seamTime < viewport.start || m.tr.seamTime > viewport.end) return null;
                const x = toX(m.tr.seamTime);
                return (
                  <line
                    key={`eflag-${m.tr.index}`}
                    x1={x}
                    y1={0}
                    x2={x}
                    y2={energyHeight}
                    className={m.severity === "broken" ? styles.brokenLine : styles.roughLine}
                  />
                );
              })}
            </svg>
          </div>
        </div>

        {/* Shared crosshair & live playhead overlays */}
        <div className={styles.overlayLayer}>
          <div ref={playheadLineRef} className={styles.playheadLine} data-testid="lanes-playhead" data-playing={playing || undefined}>
            <div className={styles.playheadCap} />
          </div>
          <div ref={crosshairLineRef} className={styles.crosshairLine} />
          <div ref={crosshairClockRef} className={styles.crosshairClock} role="tooltip" />
        </div>
      </div>

      {/* Show missing-Intensity notice only when tracks are missing curves */}
      {missingCurveCount > 0 ? (
        <div className={styles.foot} data-testid="lanes-unmeasured-foot">
          <span>
            {measuringIntensity
              ? `Measuring Intensity (${measuringIntensity.done}/${measuringIntensity.total})…`
              : `${missingCurveCount} not measured`}
          </span>
          {onMeasureMissing ? (
            <button
              type="button"
              className={styles.measureBtn}
              data-testid="measure-intensity-btn"
              disabled={Boolean(measuringIntensity)}
              onClick={() => onMeasureMissing(missingCurveIds)}
            >
              {measuringIntensity ? "Measuring…" : "Measure"}
            </button>
          ) : null}
          {measureUnavailable ? <span className={styles.measureNote}>{measureUnavailable}</span> : null}
        </div>
      ) : null}

      <ResizeHandle
        className={styles.resize}
        label="Journey height"
        axis="y"
        value={journeyHeight}
        bounds={JOURNEY_HEIGHT}
        onChange={setPlanJourneyHeight => update("view", { setPlanJourneyHeight })}
      />
    </div>
  );
}
