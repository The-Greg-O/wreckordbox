import { describe, expect, it } from "vitest";
import type { RowDto } from "@/ipc/types";
import type { PlanTrack, PlanTransition } from "./setPlan";
import {
  auditionPlan,
  bpmRange,
  classifyKeyMove,
  clockTicks,
  computeTimeline,
  deckPositionForSetTime,
  downsampleTrackCurve,
  fitViewport,
  formatClock,
  formatClockLong,
  formatWallClock,
  defaultScaleMode,
  intensityRange,
  laneTrackLabel,
  nearestTransitionAtX,
  nextPlanTrack,
  panBy,
  parseStartClock,
  planTracksFromRows,
  prevPlanTrack,
  revealRange,
  sampleIntensityAt,
  setTimeForDeckPosition,
  timeToX,
  trackEnergy,
  trackIndexAtTime,
  transitionSeverity,
  viewportZoom,
  xToTime,
  zoomAround,
} from "./setPlanLanes";
import { transition } from "./setPlan";

const row = (id: string, rating = 3, durationSec = 300): RowDto => ({
  id,
  trackNo: 1,
  title: `Track ${id}`,
  artist: "Artist",
  album: "",
  genre: "House",
  label: "",
  comment: "",
  bpmX100: 12400,
  key: "8A",
  durationSec,
  rating,
  analysed: 1,
  dateAdded: "2026-01-01",
  releaseDate: "2026-01-01",
  hotCues: [],
  artworkHue: 0,
  hasArtwork: false,
});

const track = (
  id: string,
  overrides: { [K in keyof PlanTrack]?: PlanTrack[K] | undefined } = {},
): PlanTrack => {
  const base: PlanTrack = {
    id,
    title: `Track ${id}`,
    position: 1,
    at: 0,
    bpm: 124,
    key: "8A",
    intensity: 0.75,
    measuredSummary: 0.75,
    target_intensity: 0.75,
    situations: [],
    genres: ["House"],
    duration: 300,
    row: row(id),
  };
  for (const [k, v] of Object.entries(overrides)) {
    if (v === undefined) delete (base as unknown as Record<string, unknown>)[k];
    else (base as unknown as Record<string, unknown>)[k] = v;
  }
  return base;
};

describe("computeTimeline", () => {
  it("computes honest running time with assumed overlap per transition", () => {
    const tracks = [track("a", { duration: 300 }), track("b", { duration: 240 }), track("c", { duration: 360 })];
    const tl = computeTimeline(tracks, [], 30);

    expect(tl.rawSec).toBe(900);
    expect(tl.totalSec).toBe(840);
    expect(tl.savedSec).toBe(60);
    expect(tl.estimated).toBe(false);

    // Track A: 0..300, overlap with B is 270..300 (seam 285)
    expect(tl.slots[0]).toMatchObject({ trackStart: 0, trackEnd: 300, slotStart: 0, slotEnd: 285 });
    // Track B: 270..510, overlap with C is 480..510 (seam 495)
    expect(tl.slots[1]).toMatchObject({ trackStart: 270, trackEnd: 510, slotStart: 285, slotEnd: 495 });
    // Track C: 480..840
    expect(tl.slots[2]).toMatchObject({ trackStart: 480, trackEnd: 840, slotStart: 495, slotEnd: 840 });

    expect(tl.transitions[0]).toMatchObject({ seamTime: 285, overlapStart: 270, overlapEnd: 300, overlapSeconds: 30, mixOut: 270, mixIn: 0, hasExplicitMix: false });
    expect(tl.transitions[1]).toMatchObject({ seamTime: 495, overlapStart: 480, overlapEnd: 510, overlapSeconds: 30, mixOut: 210, mixIn: 0, hasExplicitMix: false });
  });

  it("caps overlap on very short tracks so slots never invert", () => {
    const tracks = [track("a", { duration: 40 }), track("b", { duration: 30 })];
    const tl = computeTimeline(tracks, [], 60);
    expect(tl.transitions[0]!.overlapSeconds).toBe(13); // floor(30 * 0.45)
    expect(tl.slots[0]!.slotEnd).toBeGreaterThan(tl.slots[0]!.slotStart);
    expect(tl.slots[1]!.slotEnd).toBeGreaterThan(tl.slots[1]!.slotStart);
    expect(tl.totalSec).toBe(57);
  });

  it("uses explicit mix_out_seconds and mix_in_seconds when supplied for a pair", () => {
    const tracks = [track("a", { duration: 300 }), track("b", { duration: 300 }), track("c", { duration: 300 })];
    const stored: PlanTransition[] = [
      { from_track: "a", to_track: "b", criteria: [], mix_out_seconds: 250, mix_in_seconds: 20 },
    ];
    const tl = computeTimeline(tracks, stored, 30);

    // Pair a->b uses explicit mix points: hand-over at clock 250, b starts at 250 - 20 = 230, b ends at 530
    expect(tl.transitions[0]).toMatchObject({ seamTime: 250, mixOut: 250, mixIn: 20, hasExplicitMix: true });
    expect(tl.slots[0]).toMatchObject({ trackStart: 0, slotStart: 0, slotEnd: 250 });
    expect(tl.slots[1]).toMatchObject({ trackStart: 230, trackEnd: 530, slotStart: 250, slotEnd: 515 });
    // Pair b->c has no explicit mix points: falls back to assumed 30s overlap (500..530, seam 515)
    expect(tl.transitions[1]).toMatchObject({ seamTime: 515, hasExplicitMix: false });
    expect(tl.totalSec).toBe(800);
    expect(tl.hasExplicitMix).toBe(true);
  });

  it("prefers service-supplied start_seconds when useServiceStarts is enabled", () => {
    const tracks = [
      track("a", { duration: 344, start_seconds: 0 }),
      track("b", { duration: 310, start_seconds: 292 }),
      track("c", { duration: 300, start_seconds: 550 }),
    ];
    const tl = computeTimeline(tracks, [], 30, { useServiceStarts: true });
    expect(tl.slots[0]!.trackStart).toBe(0);
    expect(tl.slots[1]!.trackStart).toBe(292);
    expect(tl.slots[2]!.trackStart).toBe(550);
    expect(tl.transitions[0]!.overlapSeconds).toBe(52);
    expect(tl.totalSec).toBe(850);
  });

  it("matches service start_seconds with plan overlap rather than shifting by half the overlap", () => {
    // 5:44 (344s) track with 30s overlap -> track 2 starts at 314s (5:14), NOT 329s (5:29).
    const tracks = [track("a", { duration: 344 }), track("b", { duration: 300 })];
    const tl = computeTimeline(tracks, [], 30);
    expect(tl.slots[1]!.trackStart).toBe(314);
    expect(formatClock(tl.slots[1]!.trackStart)).toBe("5:14");
  });

  it("estimates unknown durations honestly from known mean or 300s", () => {
    const tl = computeTimeline([track("a", { duration: 120 }), track("b", { duration: 240 }), track("c", { duration: undefined })], [], 0);
    expect(tl.estimated).toBe(true);
    expect(tl.slots[2]!.duration).toBe(180);
    expect(tl.totalSec).toBe(540);
  });

  it("handles zero overlap and empty plans cleanly", () => {
    expect(computeTimeline([], [], 30)).toMatchObject({ totalSec: 0, rawSec: 0, slots: [], transitions: [] });
    const tl = computeTimeline([track("a", { duration: 200 }), track("b", { duration: 200 })], [], 0);
    expect(tl.totalSec).toBe(400);
    expect(tl.transitions[0]!.seamTime).toBe(200);
  });
});

describe("wall-clock and lane labels", () => {
  it("parses HH:MM start_clock and formats wall-clock times matching clock.rs", () => {
    expect(parseStartClock("19:00")).toBe(1140);
    expect(parseStartClock("00:00")).toBe(0);
    expect(parseStartClock("24:00")).toBeNull();
    expect(parseStartClock("7:00 pm")).toBeNull();
    expect(formatWallClock("19:00", 0)).toBe("7:00 pm");
    expect(formatWallClock("19:00", 255)).toBe("7:04 pm");
    expect(formatWallClock("19:00", 8760)).toBe("9:26 pm");
    expect(formatWallClock("23:30", 3600)).toBe("12:30 am");
  });

  it("labels clockTicks with wall-clock times when start_clock is given", () => {
    const ticks = clockTicks(0, 3600, 960, "19:00");
    const majors = ticks.filter(t => t.major);
    expect(majors[0]?.label).toBe("7:00 pm");
    expect(majors.some(t => t.label === "7:30 pm" || t.label === "7:10 pm")).toBe(true);
  });

  it("strips trailing (Extended Mix) and (Original Mix) from lane labels only", () => {
    expect(laneTrackLabel("Arc Lamp (Extended Mix)")).toBe("Arc Lamp");
    expect(laneTrackLabel("Ember Row (Original Mix)")).toBe("Ember Row");
    expect(laneTrackLabel("Quiet Engine (extended mix) ")).toBe("Quiet Engine");
    expect(laneTrackLabel("Cold Start (After Hours Remix)")).toBe("Cold Start (After Hours Remix)");
    expect(laneTrackLabel("(Original Mix)")).toBe("(Original Mix)");
  });
});

describe("zoom, pan and coordinate mapping", () => {
  it("zooms around the pointer anchor while staying clamped inside [0, total]", () => {
    const total = 3600;
    const fit = fitViewport(total);
    expect(viewportZoom(fit, total)).toBeCloseTo(1);

    // Zoom 2x around t = 900 (25% across the viewport)
    const zoomed = zoomAround(fit, total, 2, 900);
    expect(zoomed.end - zoomed.start).toBeCloseTo(1800);
    expect((900 - zoomed.start) / (zoomed.end - zoomed.start)).toBeCloseTo(0.25);

    // Zooming out past fit returns to [0, total]
    const back = zoomAround(zoomed, total, 0.2, 900);
    expect(back).toEqual({ start: 0, end: total });
  });

  it("pans within bounds without changing span and reveals a selected track", () => {
    const total = 3600;
    const vp = { start: 600, end: 1800 };
    expect(panBy(vp, total, 300)).toEqual({ start: 900, end: 2100 });
    expect(panBy(vp, total, -2000)).toEqual({ start: 0, end: 1200 });
    expect(panBy(vp, total, 5000)).toEqual({ start: 2400, end: 3600 });

    // Already visible -> unchanged
    expect(revealRange(vp, total, 900, 1200)).toEqual(vp);
    // Off to the right -> centers the track inside the 1200s window
    const revealed = revealRange(vp, total, 2600, 2900);
    expect(revealed.end - revealed.start).toBe(1200);
    expect(revealed.start).toBeLessThanOrEqual(2600);
    expect(revealed.end).toBeGreaterThanOrEqual(2900);
  });

  it("maps time <-> x round-trip and generates readable clock ticks", () => {
    const vp = { start: 600, end: 1800 };
    const x = timeToX(1200, vp, 40, 1000);
    expect(x).toBeCloseTo(540);
    expect(xToTime(x, vp, 40, 1000)).toBeCloseTo(1200);

    const ticks = clockTicks(0, 7200, 1000);
    const majors = ticks.filter(t => t.major);
    expect(majors.length).toBeGreaterThanOrEqual(4);
    expect(majors.length).toBeLessThanOrEqual(20);
    expect(majors[0]!.label).toBe("0:00");
  });
});

describe("crosshair hit-testing, sampling and downsampling", () => {
  it("finds the track under a clock time and nearest transition in pixels", () => {
    const tracks = [
      track("a", { duration: 200, curve: [0.4, 0.8, 0.6], curveOffset: 0, curveStep: 100 }),
      track("b", { duration: 200, curve: [0.5, 0.9], curveOffset: 0, curveStep: 100 }),
      track("c", { duration: 200 }),
    ];
    const tl = computeTimeline(tracks, [], 20);
    // Seam 0 is at 190, seam 1 is at 370, total is 560
    expect(trackIndexAtTime(tl, 0)).toBe(0);
    expect(trackIndexAtTime(tl, 189)).toBe(0);
    expect(trackIndexAtTime(tl, 195)).toBe(1);
    expect(trackIndexAtTime(tl, 559)).toBe(2);

    // Linear interpolation at t = 50 in track a (between 0.4 at 0s and 0.8 at 100s)
    expect(sampleIntensityAt(tl.slots[0]!, 50)).toBeCloseTo(0.6);
    expect(sampleIntensityAt(tl.slots[2]!, 400)).toBeNull();

    const vp = fitViewport(tl.totalSec);
    const seam0X = timeToX(190, vp, 40, 560);
    expect(nearestTransitionAtX(tl, vp, seam0X + 4, 40, 560, 10)).toBe(0);
    expect(nearestTransitionAtX(tl, vp, seam0X + 30, 40, 560, 10)).toBeNull();
  });

  it("downsamples long 4-hour curves without dropping peaks or creating huge point lists", () => {
    const longCurve = Array.from({ length: 360 }, (_, i) => (i === 180 ? 0.95 : 0.7));
    const tl = computeTimeline([track("a", { duration: 360, curve: longCurve, curveOffset: 0, curveStep: 1 })], [], 0);
    const pts = downsampleTrackCurve(tl.slots[0]!, fitViewport(360), 0, 100);
    expect(pts.length).toBeLessThan(120);
    expect(Math.max(...pts.map(p => p[1]))).toBeCloseTo(0.95);
  });
});

describe("scales, key moves, energy and formatting", () => {
  it("stretches Intensity scale around the plan's actual band and supports full 0–1", () => {
    const tracks = [track("a", { measuredSummary: 0.68 }), track("b", { measuredSummary: 0.86 })];
    const stretched = intensityRange(tracks, [0.7, 0.85], "stretched");
    expect(stretched.low).toBeGreaterThanOrEqual(0.5);
    expect(stretched.low).toBeLessThanOrEqual(0.65);
    expect(stretched.high).toBeGreaterThanOrEqual(0.9);
    expect(stretched.high).toBeLessThanOrEqual(1);
    expect(stretched.clippedBelow).toBe(true);

    const full = intensityRange(tracks, [0.7, 0.85], "full");
    expect(full).toMatchObject({ low: 0, high: 1, clippedBelow: false });
  });

  it("opens a version 3 plan on the full scale and a version 2 plan stretched, with both modes there for either", () => {
    expect(defaultScaleMode(3)).toBe("full");
    expect(defaultScaleMode(2)).toBe("stretched");
    // Version 3 values spread over the scale: the default shows all of it.
    const v3 = [track("a", { measuredSummary: 0.26 }), track("b", { measuredSummary: 0.85 })];
    expect(intensityRange(v3, [0.3, 0.8], defaultScaleMode(3))).toMatchObject({ low: 0, high: 1, clippedBelow: false });
    expect(intensityRange(v3, [0.3, 0.8], "stretched")).toMatchObject({ low: 0.15, high: 0.95 });
    // Version 2 values sat in a narrow band: the default spreads it over the lane.
    const v2 = [track("a", { measuredSummary: 0.65 }), track("b", { measuredSummary: 0.87 })];
    expect(intensityRange(v2, [], defaultScaleMode(2)).low).toBeGreaterThan(0.4);
    expect(intensityRange(v2, [], "full")).toMatchObject({ low: 0, high: 1 });
  });

  it("scales a track measured by another version by the value the plan was built with", () => {
    const tracks = [track("a", { intensity: 0.7, measuredSummary: undefined, otherVersion: true }), track("b", { intensity: 0.8, measuredSummary: 0.8 })];
    const range = intensityRange(tracks, [], "stretched");
    expect(range.low).toBeLessThanOrEqual(0.6);
    expect(range.high).toBeGreaterThanOrEqual(0.85);
  });

  it("classifies Camelot moves via keyMove and flags broken vs rough transitions", () => {
    expect(classifyKeyMove("8A", "8A")).toMatchObject({ kind: "same", badge: "=" });
    expect(classifyKeyMove("8A", "9A")).toMatchObject({ kind: "smooth", badge: "+1" });
    expect(classifyKeyMove("8A", "8B")).toMatchObject({ kind: "smooth", badge: "rel" });
    expect(classifyKeyMove("8A", "10A")).toMatchObject({ kind: "lift", badge: "+2↑" });
    expect(classifyKeyMove("8A", "6A")).toMatchObject({ kind: "wind", badge: "−2↓" });
    expect(classifyKeyMove("11A", "7A")).toMatchObject({ kind: "clash", badge: "−4" });
    expect(classifyKeyMove("", "7A")).toMatchObject({ kind: "unknown", badge: "?" });

    const recipe = { tempo: { max_change: 4 }, key: { max_moves: 2 }, intensity: { max_step: 0.3 } };
    const okCheck = transition(track("a", { key: "8A", bpm: 124 }), track("b", { key: "9A", bpm: 125 }), recipe, 1, 2);
    expect(transitionSeverity(okCheck, "smooth", recipe)).toBe("ok");

    // Tempo stretch of 3.2% is within max_change 4% (>= 75% of limit) -> rough
    const roughCheck = transition(track("a", { key: "8A", bpm: 124 }), track("b", { key: "9A", bpm: 128 }), recipe, 1, 2);
    expect(transitionSeverity(roughCheck, "smooth", recipe)).toBe("rough");

    // Key clash exceeding max_moves -> broken
    const brokenCheck = transition(track("a", { key: "11A", bpm: 124 }), track("b", { key: "7A", bpm: 124 }), recipe, 1, 2);
    expect(transitionSeverity(brokenCheck, "clash", recipe)).toBe("broken");
  });

  it("reads Energy strictly from row rating 1..5 and never guesses when missing", () => {
    expect(trackEnergy(track("a", { row: row("a", 4) }))).toBe(4);
    expect(trackEnergy(track("b", { row: row("b", 0) }))).toBeNull();
    expect(trackEnergy(track("c", { row: undefined }))).toBeNull();
  });

  it("formats clock times and computes BPM axis ranges cleanly", () => {
    expect(formatClock(0)).toBe("0:00");
    expect(formatClock(213)).toBe("3:33");
    expect(formatClock(4475)).toBe("1:14:35");
    expect(formatClockLong(7715)).toBe("2h 08m 35s");
    expect(formatClockLong(645)).toBe("10m 45s");

    const br = bpmRange([track("a", { bpm: 120 }), track("b", { bpm: 132 })]);
    expect(br.low).toBeLessThan(120);
    expect(br.high).toBeGreaterThan(132);
    expect(br.ticks.length).toBeGreaterThanOrEqual(2);
    expect(br.ticks.length).toBeLessThanOrEqual(3);

    const full = intensityRange([track("a")], [], "full");
    expect(full.ticks).toEqual([1, 0.5, 0]);
    const stretched = intensityRange([track("a", { measuredSummary: 0.65 }), track("b", { measuredSummary: 0.85 })], [], "stretched");
    expect(stretched.ticks.length).toBeLessThanOrEqual(3);
  });

  it("models a plain playlist with no Recipe: no broken transitions, rough key/tempo moves still marked", () => {
    const r1 = { ...row("p1", 3, 300), bpmX100: 12400, key: "8A" };
    const r2 = { ...row("p2", 4, 280), bpmX100: 12900, key: "4A" }; // +4% tempo jump & key clash
    const r3 = { ...row("p3", 0, 260), bpmX100: 12900, key: "5A" }; // smooth
    const tracks = planTracksFromRows([r1, r2, r3]);
    expect(tracks).toHaveLength(3);
    expect(tracks[0]).toMatchObject({ id: "p1", bpm: 124, key: "8A", intensity: null, target_intensity: null, duration: 300 });
    expect(trackEnergy(tracks[0]!)).toBe(3);
    expect(trackEnergy(tracks[2]!)).toBeNull();

    const tl = computeTimeline(tracks, [], 30);
    expect(tl.slots).toHaveLength(3);
    expect(tl.totalSec).toBe(300 + 280 + 260 - 60);

    const c0 = transition(tracks[0]!, tracks[1]!, {}, 1, 3);
    expect(c0.broken).toEqual([]);
    expect(transitionSeverity(c0, classifyKeyMove(tracks[0]!.key, tracks[1]!.key).kind, null)).toBe("rough");

    const c1 = transition(tracks[1]!, tracks[2]!, {}, 2, 3);
    expect(c1.broken).toEqual([]);
    expect(transitionSeverity(c1, classifyKeyMove(tracks[1]!.key, tracks[2]!.key).kind, null)).toBe("ok");
  });
});

describe("play in order, audition and playhead mapping", () => {
  it("finds next and previous playable tracks in plan order", () => {
    const a = track("a");
    const b = track("b", { row: undefined });
    const c = track("c");
    const list = [a, b, c];

    expect(nextPlanTrack(list, "a")?.id).toBe("c"); // skips unplayable track b
    expect(nextPlanTrack(list, "c")).toBeNull(); // stops at end
    expect(nextPlanTrack(list, null)?.id).toBe("a");

    expect(prevPlanTrack(list, "c")?.id).toBe("a");
    expect(prevPlanTrack(list, "a")).toBeNull();
  });

  it("computes audition start and cutover points for assumed overlap and explicit mix points", () => {
    const tracks = [track("a", { duration: 300 }), track("b", { duration: 280 }), track("c", { duration: 40 })];
    const stored: PlanTransition[] = [
      { from_track: "a", to_track: "b", criteria: [], mix_out_seconds: 255, mix_in_seconds: 16 },
    ];
    const tl = computeTimeline(tracks, stored, 30);

    // Explicit mix points: start outgoing 30s before mix_out (225), cut at 255 into incoming at 16
    expect(auditionPlan(tracks, tl, 0, 30)).toMatchObject({
      transitionIndex: 0,
      outgoing: tracks[0],
      incoming: tracks[1],
      startOutgoingSeconds: 225,
      cutAtSeconds: 255,
      startIncomingSeconds: 16,
    });

    // Assumed overlap: overlap on b(280)->c(40) is min(30, 126, 18) = 18 -> overlap begins at 262, start 30s before = 232
    expect(auditionPlan(tracks, tl, 1, 30)).toMatchObject({
      transitionIndex: 1,
      startOutgoingSeconds: 232,
      cutAtSeconds: 262,
      startIncomingSeconds: 0,
    });

    // Out of bounds returns null
    expect(auditionPlan(tracks, tl, 2, 30)).toBeNull();
    expect(auditionPlan(tracks, tl, -1, 30)).toBeNull();
  });

  it("maps deck playback position <-> set running time consistently across mix points", () => {
    const tracks = [track("a", { duration: 300 }), track("b", { duration: 300 })];
    const stored: PlanTransition[] = [
      { from_track: "a", to_track: "b", criteria: [], mix_out_seconds: 260, mix_in_seconds: 20 },
    ];
    const tl = computeTimeline(tracks, stored, 30);
    // Track A at 260s and Track B at 20s both sit on set clock 260s
    expect(setTimeForDeckPosition(tl.slots[0]!, 260, tl.totalSec)).toBe(260);
    expect(setTimeForDeckPosition(tl.slots[1]!, 20, tl.totalSec)).toBe(260);
    expect(deckPositionForSetTime(tl.slots[1]!, 260)).toBe(20);
    expect(deckPositionForSetTime(tl.slots[1]!, 300)).toBe(60);
  });
});
