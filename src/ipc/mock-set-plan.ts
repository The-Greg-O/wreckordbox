import { computeTimeline, formatWallClock, planTracksFromRows } from "@/lib/setPlanLanes";
import type { Backend, RowDto, SetPlanBuiltEvent } from "./types";
import { recipeTarget } from "@/lib/setPlanJourney";
import { transition, type Recipe, type SetPlan } from "@/lib/setPlan";

/** The `q` quantile (0 to 1) of a curve, as the service's summaries take it. */
function quantile(curve: readonly number[], q: number): number {
  const sorted = [...curve].sort((a, b) => a - b);
  return sorted[Math.min(sorted.length - 1, Math.max(0, Math.round(q * (sorted.length - 1))))] ?? 0;
}
const mean = (curve: readonly number[]) => curve.reduce((sum, value) => sum + value, 0) / Math.max(1, curve.length);
/** A Measurement as `intensity.show` holds it: the summary is the mean under version 2, the 90th percentile under version 3. */
function measurement(curve: number[], version: number) {
  const summary = version >= 3
    ? { intensity: quantile(curve, 0.9), mean: mean(curve), low: quantile(curve, 0.1) }
    : { intensity: mean(curve), high: quantile(curve, 0.9), low: quantile(curve, 0.1) };
  return { method: { name: "intensity", version }, summary, curve: { offset_seconds: 0, step_seconds: 1, intensity: curve } };
}
/** True when the Recipe text's `[intensity]` section carries the line `version = 3` (or it has no such section). */
function markedVersion3(recipe: string): boolean {
  const lines = recipe.split("\n").map(line => line.trim());
  const from = lines.indexOf("[intensity]");
  if (from < 0) return true;
  for (const line of lines.slice(from + 1)) {
    if (/^\[[a-z_]+\]$/.test(line)) break;
    if (/^version\s*=\s*3$/.test(line)) return true;
  }
  return false;
}

export interface MockSetPlanPlaylistHooks {
  createPlaylistWithTracks: (name: string, folder: string | null, trackIds: readonly string[]) => Promise<{ id: string; name: string }>;
  readPlaylist: (id: string) => { name: string; trackIds: string[] } | null;
  protectedNow: () => boolean;
}

/**
 * Fictional, deterministic demonstration; the plans use actual mock Library rows.
 * Both are Intensity version 3 plans. `?setPlanOldVersion` makes the second one
 * a plan built under version 2 (no `intensity_version`, an unmarked Recipe,
 * compressed values) whose tracks are partly re-measured, and leaves a few of
 * the first plan's tracks waiting to be re-measured.
 */
export function createMockSetPlan(
  all: RowDto[],
  playlistHooks?: MockSetPlanPlaylistHooks,
): Pick<Backend, "setPlanRead" | "setPlanChange" | "setPlanRows" | "onSetPlanBuilt"> {
  const names = [
    "Low Sun", "Fernlight", "Open Field", "Saltwater Choir", "Ember Row (Original Mix)", "Arc Lamp (Extended Mix)",
    "Cold Start", "Undertow", "Glass Harbour", "Signal Fire", "Quiet Engine", "First Light",
    "Tidal Memory", "Distant Rooms",
  ];
  const artists = ["Ostrava Club", "Dovecote", "Hale & Wren", "Mara Venn", "Juno Halde"];
  const keys = ["5A", "6A", "7A", "7A", "8A", "9A", "11A", "11B", "12B", "12B", "1B", "4B", "9A", "8A"];
  const bpms = [122, 123, 124, 124, 125, 128, 128, 129, 130, 130, 124, 124, 126, 125];
  const ratings = [2, 3, 3, 3, 4, 0, 4, 5, 5, 0, 3, 2, 4, 0];
  const levels = [0.25, 0.31, 0.38, 0.43, 0.50, 0.60, 0.70, 0.76, 0.84, 0.88, 0.65, 0.40, 0.58, 0.48];
  const fixture = typeof location !== "undefined" && new URLSearchParams(location.search).has("setPlanFixture");
  const crowded = !fixture || new URLSearchParams(location.search).has("setPlanCrowded");
  const oldVersion = typeof location !== "undefined" && new URLSearchParams(location.search).has("setPlanOldVersion");
  const count = crowded ? 29 : 12;
  const rows = fixture ? all.slice(0, count + 2) : all.length >= 100 ? all.slice(-(count + 2)) : [];
  // Only the explicit visual fixture changes Library metadata. The normal
  // demo must keep imported tracks (including those restored at the tail)
  // intact, and its plan must describe the rows the Library actually holds.
  if (fixture) {
    rows.forEach((r, i) => Object.assign(r, {
      title: `${names[i % names.length]}${i >= names.length ? " (After Hours Version)" : ""}`,
      artist: artists[i % artists.length],
      key: keys[i % keys.length],
      bpmX100: bpms[i % bpms.length]! * 100,
      durationSec: 280 + (i * 37) % 135,
      rating: ratings[i % ratings.length]!,
    }));
  }

  // Version 3 values spread over the scale: the crowded plan rises from about 0.3 to 0.85 and comes back.
  const level = (i: number) => (crowded
    ? 0.3 + 0.52 * Math.sin(Math.PI * Math.min(1, i / (count - 1))) + ((i * 7) % 5) / 100
    : levels[i % levels.length]!);
  const shape = crowded
    ? [{ at: 0, intensity: 0.3 }, { at: 0.5, intensity: 0.85 }, { at: 1, intensity: 0.3 }]
    : [{ at: 0, intensity: 0.25 }, { at: 0.8, intensity: 0.88 }, { at: 1, intensity: 0.4 }];
  const recipe1: Recipe = {
    overlap_seconds: 45,
    start_clock: "19:00",
    intensity: { version: 3, max_step: 0.3, missing: "energy", shape },
    tempo: { max_change: 4 },
    key: { max_moves: 2, key_lock: true },
  };

  const makeCurve = (durationSec: number, targetLevel: number, at: number, dense: boolean) =>
    Array.from({ length: Math.max(30, durationSec) }, (_, i) => {
      const len = Math.max(30, durationSec);
      const phase = i / len;
      const intro = dense ? 0.62 + 0.06 * (at % 3) : 0.25;
      const envelope = phase < 0.08
        ? intro + (1 - intro) * phase / 0.08
        : phase > 0.92
          ? intro + (1 - intro) * (1 - phase) / 0.08
          : 1;
      const dipAt = dense ? 0.34 + (at % 4) * 0.07 : 0.42;
      const dipLength = dense ? 0.09 + (at % 3) * 0.025 : 0.14;
      const inDip = phase > dipAt && phase < dipAt + dipLength;
      const dipPos = inDip ? Math.sin(((phase - dipAt) / dipLength) * Math.PI) : 0;
      const breakdown = 1 - dipPos * (dense ? 0.34 : 0.42);
      // Musical phrase-level swells (16-bar and 4-bar undulations) rather than rapid sawtooth jitter.
      const phrase = Math.sin(phase * Math.PI * 8 + at) * 0.04 + Math.sin(phase * Math.PI * 24 + at * 1.7) * 0.025;
      return Math.max(0, Math.min(1, targetLevel * envelope * breakdown + phrase));
    });

  const curves1 = rows.map((row, at) => makeCurve(row.durationSec, level(at), at, crowded));
  const held1 = curves1.map(curve => measurement(curve, 3));

  const stored1: SetPlan = {
    run: 1,
    id: 1,
    name: "Friday · slow burn",
    recipe: `version = 1
name = "Friday · slow burn"
length = "0:50:00"
overlap_seconds = 45
start_clock = "19:00"
[[pin]]
track = "${rows[6]?.id ?? ""}"
clock = "0:20:00"
[[section]]
name = "Arrival"
from = 0.0
to = 0.5
[[section]]
name = "Departure"
from = 0.5
to = 1.0
[intensity]
version = 3
missing = "energy"
max_step = 0.3
shape = [${shape.map(p => `{at=${p.at}, intensity=${p.intensity}}`).join(", ")}]
[tempo]
max_change = 4
[key]
max_moves = 2`,
    recipe_file: "slow-burn.recipe",
    pool: rows.map(r => r.id),
    plan: {
      tracks: rows.slice(0, count).map((r, i) => ({
        id: r.id,
        title: r.title,
        position: i + 1,
        at: i / Math.max(1, count - 1),
        key: r.key,
        bpm: r.bpmX100 / 100,
        intensity: !crowded && i === 3 ? 0.5 : held1[i]!.summary.intensity,
        target_intensity: recipeTarget(shape, i / Math.max(1, count - 1)),
        situations: [i < 3 ? "Opener" : i < 7 ? "Tension builder" : i < 10 ? "Peak time" : "Closer"],
        genres: [r.genre],
      })),
      transitions: [],
      intensity_version: 3,
      overlap_seconds: 45,
      start_clock: "19:00",
    },
  };
  stored1.plan.transitions = stored1.plan.tracks.slice(1).map((b, i) => ({
    from_track: rows[i]!.id,
    to_track: b.id,
    criteria: [{
      criterion: "intensity",
      score: 0.8,
      reason: i < 5
        ? "Build gradually toward the Recipe’s peak"
        : i < 9
          ? "Hold the peak before easing the room down"
          : "Leave space for the closing tracks",
    }],
    ...(fixture && !crowded && i % 3 !== 0 ? { mix_out_seconds: rows[i]!.durationSec - 32, mix_in_seconds: 16 } : {}),
  }));
  // Second Set plan ("Saturday · late room"): unrated Energy tracks, a key
  // clash, a tempo jump, explicit mix points and an unchecked track — all with
  // invented names. Its Intensity is version 3 (about 0.3–0.88); under
  // `?setPlanOldVersion` it is the narrow band version 2 gave (0.67–0.87).
  const lateNames = [
    "Amber Drift", "Cinder Hall", "Glass Meridian", "Night Ferry", "Stone Echo", "Soft Voltage",
    "Harbour Mist", "Copper Wire", "Rain Canopy", "Velvet Static", "Outer Quay", "Subway Bloom",
    "Warm Relay", "Dusk Signal", "Hollow Bell", "Cedar Haze", "North Platform", "Last Tram",
    "Silver Wharf", "Quiet Arcade",
  ];
  const lateArtists = ["Kestrel Line", "Bram & Sol", "Vesper Foundry", "Tamsin Vale", "Nora Lind"];
  const lateKeys = [
    "11A", "10A", "9A", "8A", "8B", "9B", "10A", "10A", "12A", "1A",
    "11A", "11A", "7A", "6A", "6A", "5A", "4A", "3A", "2A", "2A",
  ];
  const lateBpms = [
    124, 124, 125, 126, 126, 127, 128, 128, 129, 130,
    130, 129, 129, 128, 127, 129, 123, 122, 122, 121,
  ];
  const lateRatings = [3, 3, 4, 4, 0, 4, 5, 5, 4, 0, 4, 5, 3, 3, 0, 4, 2, 2, 3, 2];
  const lateVersion = oldVersion ? 2 : 3;
  // The version 2 band, and the same arc spread over the version 3 scale.
  const spread = (v: number) => (oldVersion ? v : Number((0.3 + (v - 0.67) * 2.9).toFixed(2)));
  const lateLevels = [
    0.72, 0.75, 0.78, 0.80, 0.82, 0.84, 0.86, 0.87, 0.85, 0.83,
    0.84, 0.82, 0.77, 0.76, 0.74, 0.73, 0.69, 0.67, 0.70, 0.68,
  ].map(spread);
  const lateCount = 18;
  const lateBaseRows = all.length >= 60 ? all.slice(30, 30 + lateCount + 2) : [];
  const lateRows: RowDto[] = lateBaseRows.map((base, i) => ({
    ...base,
    title: lateNames[i % lateNames.length]!,
    artist: lateArtists[i % lateArtists.length]!,
    key: lateKeys[i % lateKeys.length]!,
    bpmX100: lateBpms[i % lateBpms.length]! * 100,
    rating: lateRatings[i % lateRatings.length]!,
  }));
  const lateShape = [
    { at: 0, intensity: spread(0.72) },
    { at: 0.4, intensity: spread(0.86) },
    { at: 0.75, intensity: spread(0.78) },
    { at: 1, intensity: spread(0.68) },
  ];
  const lateMaxStep = oldVersion ? 0.2 : 0.3;
  const recipe2: Recipe = {
    intensity: { version: oldVersion ? null : 3, max_step: lateMaxStep, missing: "energy", shape: lateShape },
    tempo: { max_change: 4, min_bpm: 118, max_bpm: 134 },
    key: { max_moves: 2, key_lock: true },
  };
  const curves2 = lateRows.map((row, at) => makeCurve(row.durationSec, lateLevels[at % lateLevels.length]!, at + 3, true));
  const held2 = curves2.map(curve => measurement(curve, lateVersion));
  const stored2: SetPlan = {
    run: 2,
    id: 2,
    name: "Saturday · late room",
    recipe: `version = 1
name = "Saturday · late room"
tracks = ${lateCount}
[intensity]${oldVersion ? "" : "\nversion = 3"}
missing = "energy"
max_step = ${lateMaxStep}
shape = [${lateShape.map(p => `{at=${p.at}, intensity=${p.intensity}}`).join(", ")}]
[tempo]
min_bpm = 118
max_bpm = 134
max_change = 4
[key]
max_moves = 2`,
    recipe_file: "late-room.recipe",
    pool: lateRows.map(r => r.id),
    plan: {
      tracks: lateRows.slice(0, lateCount).map((r, i) => ({
        id: r.id,
        title: r.title,
        position: i + 1,
        at: i / Math.max(1, lateCount - 1),
        key: r.key,
        bpm: r.bpmX100 / 100,
        intensity: held2[i]!.summary.intensity,
        target_intensity: recipeTarget(lateShape, i / Math.max(1, lateCount - 1)),
        situations: [i < 3 ? "Opener" : i < 10 ? "Peak time" : i < 14 ? "Reset" : "Closer"],
        genres: [r.genre],
      })),
      transitions: [],
      ...(oldVersion ? {} : { intensity_version: 3 }),
    },
  };
  stored2.plan.transitions = stored2.plan.tracks.slice(1).map((b, i) => ({
    from_track: lateRows[i]!.id,
    to_track: b.id,
    criteria: [{
      criterion: i === 11 ? "key" : i === 15 ? "tempo" : "intensity",
      score: i === 11 || i === 15 ? 0.35 : 0.85,
      reason: i === 11
        ? "11A to 7A (−4 clash) while dropping room tension"
        : i === 15
          ? "129 to 123 BPM (−4.7%) pull-back for closing stretch"
          : "Smooth harmonic step along the Recipe arc",
    }],
    ...(i === 2 || i === 7 || i === 11
      ? { mix_out_seconds: Math.max(30, lateRows[i]!.durationSec - 36), mix_in_seconds: 16 }
      : {}),
  }));

  const lateRowById = new Map(lateRows.map(r => [r.id, r]));

  const plans = new Map<number, SetPlan>();
  if (rows.length > 0) plans.set(stored1.id, stored1);
  if (lateRows.length >= lateCount) plans.set(stored2.id, stored2);
  let nextPlanId = 3;
  const previousPlans = new Map<number, SetPlan["plan"]>();
  let run = 2;
  const linkedPlaylists = new Map<string, Pick<SetPlan, "id" | "name" | "recipe" | "run">>();
  const builtListeners = new Set<(event?: SetPlanBuiltEvent) => void>();
  const notifyBuilt = (event?: SetPlanBuiltEvent) => { for (const fn of builtListeners) fn(event); };
  const measuredOverrides = new Map<string, ReturnType<typeof measurement>>();
  const mockRuns: {
    id: number;
    source: { kind: string; name: string };
    description: string;
    counts: { store: string; kind: string; count: number }[];
  }[] = [];

  // `?setPlanUnchecked`: every third track of plan 1 is not yet compared with
  // its audio file for its first two asks, as on a slow disk. In plan 2,
  // track index 3 ("Night Ferry") starts unchecked and settles on recheck.
  const asked1 = new Map<number, number>();
  const asked2 = new Map<number, number>();
  const flagsOf = () => (typeof location === "undefined" ? new URLSearchParams() : new URLSearchParams(location.search));
  const findRow = (id: string) => lateRowById.get(id) ?? all.find(row => row.id === id);
  const createdAt = new Map([...plans.keys()].map(id => [id, Date.now() + id]));
  const scoreOf = (tr: SetPlan["plan"]["transitions"][number]) =>
    tr.criteria.reduce((sum, part) => sum + part.score, 0);
  const scorePlan = (plan: SetPlan["plan"]) => plan.transitions.reduce((sum, tr) => sum + scoreOf(tr), 0);

  function recipeAnswer(text: string, count: number) {
    const first = text === stored1.recipe;
    const fixtureRecipe = first ? recipe1 : text === stored2.recipe ? recipe2 : {};
    const pin = first && rows[6] ? [{ track: rows[6].id, clock: "0:20:00", position: null, at: null }] : [];
    return {
      name: /^name = "(.*)"$/m.exec(text)?.[1] ?? "", tracks: first ? 0 : text === stored2.recipe ? lateCount : count, pin, section: first ? [{ name: "Arrival", from: 0, to: 0.5 }, { name: "Departure", from: 0.5, to: 1 }] : [],
      length_seconds: first ? 3000 : null, overlap_seconds: fixtureRecipe.overlap_seconds ?? 30,
      start_clock: fixtureRecipe.start_clock ?? null, genre: null, recency: null, situations: null,
      intensity: fixtureRecipe.intensity ? { ...fixtureRecipe.intensity, step_weight: 0.5, weight: 1 } : null,
      tempo: { max_change: null, min_bpm: null, max_bpm: null, fold: false, weight: 1, ...fixtureRecipe.tempo },
      key: { max_moves: null, max_detune: null, variety: 0, key_lock: true, weight: 1, ...fixtureRecipe.key },
    };
  }

  function lengthWords(seconds: number) {
    const minutes = Math.round(Math.abs(seconds) / 60);
    const hours = Math.floor(minutes / 60);
    return [hours ? `${hours} h` : "", minutes % 60 || !hours ? `${minutes % 60} min` : ""].filter(Boolean).join(" ");
  }

  // Use one wire representation for drafts, edits and playlist Set view.
  function planAnswer(plan: SetPlan["plan"], recipeText: string, poolSize: number) {
    const overlap = plan.overlap_seconds ?? 30;
    const startClock = plan.start_clock ?? null;
    const placed = plan.tracks.map(t => ({ ...t, duration: findRow(t.id)?.durationSec ?? 0 }));
    const clock = computeTimeline(placed, plan.transitions, overlap);
    const tracks = placed.map(({ row: _row, duration, ...t }, i) => {
      const row = findRow(t.id);
      const start = clock.slots[i]!.trackStart;
      return { ...t, situations: [...t.situations], genres: [...t.genres], artist: row?.artist ?? "", duration_seconds: duration, energy: row?.rating || null,
        ...(recipeText === stored1.recipe ? { section: i < placed.length / 2 ? "Arrival" : "Departure" } : {}),
        start_seconds: start, wall_clock: formatWallClock(startClock, start) };
    });
    const transitions = plan.transitions.map((tr, i) => ({ ...tr, criteria: tr.criteria.map(c => ({ ...c })), from: i + 1, to: i + 2, score: scoreOf(tr) }));
    const criteria = recipeAnswer(recipeText, tracks.length);
    const limits = recipeText === stored1.recipe ? recipe1 : recipeText === stored2.recipe ? recipe2 : {};
    const sentences: string[] = [];
    const violations: string[] = [];
    const target = criteria.length_seconds;
    if (target && (!tracks.length || Math.abs(clock.totalSec - target) > (placed.at(-1)?.duration ?? 0) / 2)) {
      const off = clock.totalSec - target;
      violations.push(`Recipe length is ${target}s; draft runs for ${clock.totalSec}s`);
      sentences.push(`The set runs ${lengthWords(clock.totalSec)}; the Recipe asks for ${lengthWords(target)} (${lengthWords(off)} ${off < 0 ? "short" : "long"}).`);
    } else if (!target && criteria.tracks !== tracks.length) {
      const difference = `Recipe asks for ${criteria.tracks} tracks; the draft holds ${tracks.length}`;
      violations.push(difference);
      sentences.push(`The ${difference}.`);
    }
    const pins = criteria.pin.map(pin => {
      const askedSeconds = pin.clock.split(":").reduce((seconds, part) => seconds * 60 + Number(part), 0);
      const t = tracks.find(track => track.id === pin.track);
      const delta = t ? t.start_seconds - askedSeconds : null;
      const title = t?.title ?? pin.track;
      const asked = formatWallClock(startClock, askedSeconds);
      const size = Math.round(Math.abs(delta ?? 0));
      const amount = size < 60 ? `${size} s` : `${Math.round(size / 60)} min`;
      const timing = size ? `${amount} ${(delta ?? 0) < 0 ? "early" : "late"}` : "on time";
      const landed = t ? `starts ${t.wall_clock} (${timing})` : "is not in the plan";
      const sentence = `Pin ${JSON.stringify(title)}: asked ${asked}, ${landed}`;
      const off = delta === null || Math.abs(delta) > 30;
      if (off) {
        sentences.push(sentence);
        violations.push(sentence);
      }
      return { track: pin.track, title, asked, asked_seconds: askedSeconds, position: t?.position ?? null,
        starts: t?.wall_clock ?? null, start_seconds: t?.start_seconds ?? null, ...(delta !== null ? { off_seconds: delta } : {}), off, sentence };
    });
    tracks.slice(1).forEach((track, i) => {
      const before = tracks[i]!;
      for (const reason of transition(before, track, limits, i + 1, tracks.length).broken) {
        sentences.push(`${i + 1} → ${i + 2}, ${JSON.stringify(before.title)} into ${JSON.stringify(track.title)}: ${reason}.`);
        violations.push(`Position ${i + 2} (${track.id}): ${reason}`);
      }
    });
    return { ...plan, recipe: criteria.name, tracks, transitions, opening: [], score: scorePlan(plan),
      ...(pins.length ? { pins } : {}), ...(violations.length ? { violations } : {}),
      running_seconds: clock.totalSec, overlap_seconds: overlap, start_clock: startClock,
      intensity_version: plan.intensity_version ?? null, pool: poolSize, usable: poolSize,
      left_out: [], recency_as_of: null, problems: { count: sentences.length, sentences } };
  }
  const clonePlan = (draft: SetPlan) => ({
    ...draft, pool: [...draft.pool], created_at: createdAt.get(draft.id), plan: planAnswer(draft.plan,
      draft.recipe, draft.pool.length),
  });

  const applyOrderEdit = (id: number, order: string[]): SetPlan => {
    const existing = plans.get(id);
    if (!existing) throw new Error("Set plan not found");
    previousPlans.set(id, existing.plan);
    const byId = new Map(existing.plan.tracks.map(t => [t.id, t]));
    const nextTracks = order.map((trackId, i) => {
      const prev = byId.get(trackId);
      if (prev) return { ...prev, position: i + 1, at: i / Math.max(1, order.length - 1) };
      const row = lateRowById.get(trackId) ?? all.find(r => r.id === trackId);
      return {
        id: trackId,
        title: row?.title ?? trackId,
        position: i + 1,
        at: i / Math.max(1, order.length - 1),
        key: row?.key ?? "",
        bpm: row && row.bpmX100 > 0 ? row.bpmX100 / 100 : null,
        intensity: null,
        target_intensity: null,
        situations: [],
        genres: row?.genre ? [row.genre] : [],
      };
    });
    const oldTransitions = existing.plan.transitions;
    const nextTransitions = nextTracks.slice(1).map((b, i) => {
      const a = nextTracks[i]!;
      const kept = oldTransitions.find(tr => tr.from_track === a.id && tr.to_track === b.id);
      return kept ?? { from_track: a.id, to_track: b.id, criteria: [] };
    });
    const updated: SetPlan = {
      ...existing, run: ++run,
      pool: [...new Set([...existing.pool, ...order])],
      plan: { ...existing.plan, tracks: nextTracks, transitions: nextTransitions },
    };
    plans.set(id, updated);
    notifyBuilt({ id: updated.id, name: updated.name, run: updated.run, tracks: nextTracks.length });
    return updated;
  };

  if (typeof window !== "undefined") {
    const hooks = window as unknown as {
      __mockAgentBuild?: (name: string) => void;
      __mockExternalSetPlanEdit?: (id: number, order: string[]) => void;
      __mockPushAgentRun?: (entry: {
        id?: number;
        source?: { kind: string; name: string };
        description: string;
        counts?: { store: string; kind: string; count: number }[];
      }) => void;
    };
    hooks.__mockAgentBuild = name => {
      const id = nextPlanId++;
      plans.set(id, { ...stored1, id, name, run: ++run });
      createdAt.set(id, Date.now());
      notifyBuilt({ id, name, run, created_by_agent: true });
    };
    hooks.__mockExternalSetPlanEdit = (id, order) => {
      applyOrderEdit(id, order);
    };
    hooks.__mockPushAgentRun = (entry) => {
      const nextId = entry.id ?? (mockRuns.length > 0 ? mockRuns[0]!.id + 1 : 100);
      mockRuns.unshift({
        id: nextId,
        source: entry.source ?? { kind: "agent", name: "assistant" },
        description: entry.description,
        counts: entry.counts ?? [{ store: "library", kind: "cues", count: 1 }],
      });
    };
  }

  return {
    onSetPlanBuilt: (listener) => {
      builtListeners.add(listener);
      return () => { builtListeners.delete(listener); };
    },
    setPlanRows: ids => Promise.resolve(ids.flatMap(id => {
      const late = lateRowById.get(id);
      if (late) return [late];
      return all.filter(r => r.id === id);
    })),
    setPlanChange: async (command, args) => {
      await Promise.resolve();
      const flags = flagsOf();
      if (flags.has("setPlanNoChanges") || (command === "setplans.edit" && flags.has("setPlanNoEdit"))) {
        throw Object.assign(new Error(`unknown command: ${command}`), { detail: "unknown_command" });
      }
      if (command === "intensity.measure") {
        if (flags.has("setPlanNoMeasure")) {
          throw Object.assign(new Error(`unknown command: ${command}`), { detail: "unknown_command" });
        }
        const rawIds = Array.isArray(args.ids) ? args.ids : Array.isArray(args.tracks) ? args.tracks : [];
        const ids = rawIds.filter((v): v is string => typeof v === "string");
        const tracksOut = ids.map((tid, idx) => {
          const row = lateRowById.get(tid) ?? all.find(r => r.id === tid);
          const curve = makeCurve(row?.durationSec || 260, 0.45 + ((idx * 13) % 35) / 100, idx + 1, true);
          const m = measurement(curve, 3);
          measuredOverrides.set(tid, m);
          return { track: { id: tid }, status: "measured", summary: m.summary };
        });
        return { tracks: tracksOut };
      }
      if (command === "setplans.edit") {
        const id = Number(args.id);
        const existing = plans.get(id);
        if (!existing) throw new Error("Set plan not found");
        if (args.expected_run !== undefined && args.expected_run !== existing.run) throw new Error("The Set plan changed.");
        if (args.undo) {
          const before = previousPlans.get(id);
          if (!before) throw new Error("This Set plan has no previous edit to undo");
          previousPlans.set(id, existing.plan);
          const updated = { ...existing, run: ++run, plan: before };
          plans.set(id, updated);
          notifyBuilt({ id: updated.id, name: updated.name, run: updated.run, tracks: before.tracks.length });
          return { ...clonePlan(updated), dry_run: false };
        }
        if (!Array.isArray(args.order) || !args.order.every((t): t is string => typeof t === "string")) {
          throw new Error("Give the complete track order");
        }
        const updated = applyOrderEdit(id, args.order);
        return { ...clonePlan(updated), dry_run: false };
      }
      if (command === "setplans.rename") {
        const id = Number(args.id);
        const name = typeof args.name === "string" ? args.name.trim() : "";
        if (!name) throw new Error("Set plan name cannot be empty");
        const existing = plans.get(id);
        if (!existing) throw new Error("Set plan not found");
        const updated: SetPlan = { ...existing, name, run: ++run };
        plans.set(id, updated);
        notifyBuilt({ id: updated.id, name: updated.name, run: updated.run, tracks: existing.plan.tracks.length });
        return { id, name, previous_name: existing.name, tracks: existing.plan.tracks.length, run: updated.run, dry_run: false };
      }
      if (command === "setplans.delete") {
        const id = Number(args.id);
        const existing = plans.get(id);
        if (!existing) throw new Error("Set plan not found");
        plans.delete(id);
        notifyBuilt({ id });
        previousPlans.delete(id);
        return { id, name: existing.name, previous_name: existing.name, tracks: existing.plan.tracks.length, run: ++run, dry_run: false };
      }
      if (command === "setplans.to_playlist") {
        const id = Number(args.id);
        const existing = plans.get(id);
        if (!existing) throw new Error("Set plan not found");
        if (playlistHooks?.protectedNow()) {
          throw new Error("Library Protection is on. Turn it off in Preferences to save a Set plan as a playlist.");
        }
        if (!playlistHooks) throw new Error("Playlist creation is unavailable");
        const name = typeof args.name === "string" && args.name.trim() ? args.name.trim() : existing.name;
        const folder = typeof args.folder === "string" && args.folder.trim() ? args.folder.trim() : null;
        const joins = existing.plan.tracks.map(t => t.id);
        const created = await playlistHooks.createPlaylistWithTracks(name, folder, joins);
        linkedPlaylists.set(created.id, {
          id, name: existing.name, recipe: existing.recipe,
          ...(existing.run !== undefined ? { run: existing.run } : {}),
        });
        notifyBuilt({ id: existing.id, name: existing.name, run: existing.run, tracks: joins.length });
        return { playlist: created.id, name: created.name, id, draft_run: existing.run,
          tracks: joins.length, affected_count: new Set(joins).size, joins, leaves: [], dry_run: false };
      }
      if (command === "setplans.from_playlist") {
        const playlistId = String(args.playlist);
        const source = playlistHooks?.readPlaylist(playlistId);
        if (!source) throw new Error("Playlist not found");
        const id = nextPlanId++;
        const name = typeof args.name === "string" && args.name.trim() ? args.name.trim() : source.name;
        const trackIds = source.trackIds;
        const createdTracks = trackIds.map((tid, i) => {
          const r = lateRowById.get(tid) ?? all.find(item => item.id === tid);
          return {
            id: tid,
            title: r?.title ?? tid,
            position: i + 1,
            at: i / Math.max(1, trackIds.length - 1),
            key: r?.key ?? "",
            bpm: r && r.bpmX100 > 0 ? r.bpmX100 / 100 : null,
            intensity: null,
            target_intensity: null,
            situations: [],
            genres: r?.genre ? [r.genre] : [],
          };
        });
        const created: SetPlan = {
          id,
          name,
          recipe: "",
          run: ++run,
          recipe_file: null,
          pool: [...new Set(trackIds)],
          plan: {
            tracks: createdTracks,
            transitions: createdTracks.slice(1).map((b, i) => ({
              from_track: createdTracks[i]!.id,
              to_track: b.id,
              criteria: [],
            })),
            intensity_version: null,
          },
        };
        createdAt.set(id, Date.now());
        plans.set(id, created);
        notifyBuilt({ id: created.id, name: created.name, run: created.run, tracks: createdTracks.length });
        return clonePlan(created);
      }
      throw Object.assign(new Error(`unknown command: ${String(command)}`), { detail: "unknown_command" });
    },
    setPlanRead: async (command, args) => {
      await Promise.resolve();
      const flags = flagsOf();
      if (command === "runs.list") {
        const limit = typeof args.limit === "number" ? args.limit : 10;
        return { runs: mockRuns.slice(0, limit), total: mockRuns.length, offset: 0, limit, next_offset: null };
      }
      if (flags.has("setPlanError")) throw new Error("Set plans could not be read: service unavailable");
      if (command === "setplans.list") {
        if (flags.has("setPlanEmpty")) return { set_plans: [], linked_playlists: [] };
        return {
          set_plans: [...plans.values()].reverse().map(p => ({ id: p.id, run: p.run, name: p.name, tracks: p.plan.tracks.length,
            recipe_file: p.recipe_file, created_at: createdAt.get(p.id), score: scorePlan(p.plan) })),
          linked_playlists: [...linkedPlaylists.entries()].sort(([a], [b]) => a.localeCompare(b)).map(([playlist_id, info]) => ({
            playlist_id,
            plan_id: info.id, plan_name: info.name, plan_exists: plans.has(info.id),
          })),
        };
      }
      if (command === "setplans.playlist") {
        const playlist = String(args.playlist);
        const source = playlistHooks?.readPlaylist(playlist);
        if (!source) throw new Error("Playlist not found");
        const link = linkedPlaylists.get(playlist);
        const recipe = link?.recipe ?? null;
        const criteria = recipeAnswer(recipe ?? "", source.trackIds.length);
        const rows = source.trackIds.flatMap(id => findRow(id) ?? []);
        const tracks = planTracksFromRows(rows).map(t => ({
          ...t, target_intensity: recipeTarget(criteria.intensity?.shape ?? [], t.at),
        }));
        const transitions = tracks.slice(1).map((next, i) => ({
          from: i + 1, to: i + 2, from_track: tracks[i]!.id, to_track: next.id, score: 0, criteria: [],
        }));
        return { playlist, name: source.name, recipe, criteria, origin: link ?? null,
          plan: planAnswer({ tracks, transitions, overlap_seconds: criteria.overlap_seconds ?? 30, start_clock: criteria.start_clock ?? null,
            intensity_version: criteria.intensity?.version ?? null }, recipe ?? "", new Set(source.trackIds).size) };
      }
      if (command === "setplans.check") {
        const text = typeof args.recipe === "string" ? args.recipe : "";
        const recipe = recipeAnswer(text, 0);
        // A Recipe to build from must be marked; the Recipe of a plan already built (`stored`) is read as written.
        if (args.stored !== true && !markedVersion3(text)) {
          return { valid: false, recipe: null, problems: [{ line: null, message: "[intensity] is not marked version = 3: its numbers were written for Intensity version 2, whose scale differs. Rewrite them for version 3 and add the line version = 3." }] };
        }
        return { valid: true, recipe, problems: [] };
      }
      if (command === "setplans.show") {
        const found = plans.get(Number(args.id));
        if (found) return clonePlan(found);
        throw new Error("Set plan not found");
      }
      if (command === "facts.standing") return { standing: null };
      const id = typeof args.id === "string" ? args.id : "";
      const override = measuredOverrides.get(id);
      if (override) {
        return {
          intensity: { stale: false, superseded: false, value: override },
          previous: [],
          audio: "checked",
          method_version: 3,
          needs_remeasure: false,
        };
      }
      const at2 = lateRows.findIndex(r => r.id === id);
      if (at2 >= 0) {
        const times = (asked2.get(at2) ?? 0) + 1;
        asked2.set(at2, times);
        const audio = at2 === 3 && times <= 1 ? "unchecked" : "checked";
        // Under `?setPlanOldVersion` every third track is already re-measured at
        // version 3; the others still hold their version 2 Measurement and wait.
        const again = oldVersion && at2 % 3 === 0;
        return {
          intensity: { stale: false, superseded: false, value: again ? measurement(curves2[at2]!, 3) : held2[at2] },
          previous: [],
          audio,
          method_version: 3,
          needs_remeasure: oldVersion && !again,
        };
      }
      const at = rows.findIndex(r => r.id === id);
      const row = rows[at];
      if (!row) {
        // Synthesize deterministic version-3 measurements for ordinary mock Library tracks
        // opened in playlist Set view (leaving every 10th track unmeasured).
        const anyAt = all.findIndex(r => r.id === id);
        const anyRow = all[anyAt];
        if (!anyRow || anyAt % 10 === 7) return { intensity: null, previous: [], method_version: 3, needs_remeasure: false };
        const baseLevel = 0.35 + ((anyAt * 19) % 50) / 100;
        const curve = makeCurve(anyRow.durationSec || 240, baseLevel, anyAt, true);
        return {
          intensity: { stale: false, superseded: false, value: measurement(curve, 3) },
          previous: [],
          audio: "checked",
          method_version: 3,
          needs_remeasure: false,
        };
      }
      if (!crowded && at === 3) return { intensity: null, previous: [], method_version: 3, needs_remeasure: false };
      const times = (asked1.get(at) ?? 0) + 1;
      asked1.set(at, times);
      const audio = flags.has("setPlanUnchecked") && at % 3 === 1 && times <= 2 ? "unchecked" : "checked";
      // Under `?setPlanOldVersion` a few tracks of this version 3 plan still hold a version 2 Measurement.
      const waiting = oldVersion && at % 5 === 2;
      return {
        intensity: { stale: false, superseded: false, value: waiting ? measurement(curves1[at]!, 2) : held1[at] },
        previous: [],
        audio,
        method_version: 3,
        needs_remeasure: waiting,
      };
    },
  };
}
