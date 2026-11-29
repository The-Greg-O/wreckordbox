import type { Backend, RowDto } from "./types";
import { recipeTarget } from "@/lib/setPlanJourney";
import type { Recipe, SetPlan } from "@/lib/setPlan";

/** Fictional, deterministic demonstration; the plans use actual mock Library rows. */
export function createMockSetPlan(all: RowDto[]): Pick<Backend, "setPlanRead" | "setPlanRows" | "onSetPlanBuilt"> {
  const names = [
    "Low Sun", "Fernlight", "Open Field", "Saltwater Choir", "Ember Row", "Arc Lamp",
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

  const level = (i: number) => (crowded ? 0.76 + ((i * 7) % 12) / 100 : levels[i % levels.length]!);
  const shape = crowded
    ? [{ at: 0, intensity: 0.76 }, { at: 0.5, intensity: 0.86 }, { at: 1, intensity: 0.76 }]
    : [{ at: 0, intensity: 0.25 }, { at: 0.8, intensity: 0.88 }, { at: 1, intensity: 0.4 }];
  const recipe1: Recipe = {
    intensity: { max_step: 0.3, missing: "energy", shape },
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
  const means1 = curves1.map(curve => curve.reduce((sum, value) => sum + value, 0) / Math.max(1, curve.length));

  const stored1: SetPlan = {
    id: 1,
    name: "Friday · slow burn",
    recipe: `version = 1
name = "Friday · slow burn"
tracks = ${count}
[intensity]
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
        intensity: !crowded && i === 3 ? 0.5 : means1[i]!,
        target_intensity: recipeTarget(shape, i / Math.max(1, count - 1)),
        situations: [i < 3 ? "Opener" : i < 7 ? "Tension builder" : i < 10 ? "Peak time" : "Closer"],
        genres: [r.genre],
      })),
      transitions: [],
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

  // Second Set plan ("Saturday · late room"): realistic narrow-band Intensity
  // (0.67–0.87), unrated Energy tracks, a key clash, a tempo jump, explicit
  // mix points and an unchecked track — all with invented names.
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
  const lateLevels = [
    0.72, 0.75, 0.78, 0.80, 0.82, 0.84, 0.86, 0.87, 0.85, 0.83,
    0.84, 0.82, 0.77, 0.76, 0.74, 0.73, 0.69, 0.67, 0.70, 0.68,
  ];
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
    { at: 0, intensity: 0.72 },
    { at: 0.4, intensity: 0.86 },
    { at: 0.75, intensity: 0.78 },
    { at: 1, intensity: 0.68 },
  ];
  const recipe2: Recipe = {
    intensity: { max_step: 0.2, missing: "energy", shape: lateShape },
    tempo: { max_change: 4, min_bpm: 118, max_bpm: 134 },
    key: { max_moves: 2, key_lock: true },
  };
  const curves2 = lateRows.map((row, at) => makeCurve(row.durationSec, lateLevels[at % lateLevels.length]!, at + 3, true));
  const means2 = curves2.map(curve => curve.reduce((sum, value) => sum + value, 0) / Math.max(1, curve.length));
  const stored2: SetPlan = {
    id: 2,
    name: "Saturday · late room",
    recipe: `version = 1
name = "Saturday · late room"
tracks = ${lateCount}
[intensity]
missing = "energy"
max_step = 0.2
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
        intensity: means2[i]!,
        target_intensity: recipeTarget(lateShape, i / Math.max(1, lateCount - 1)),
        situations: [i < 3 ? "Opener" : i < 10 ? "Peak time" : i < 14 ? "Reset" : "Closer"],
        genres: [r.genre],
      })),
      transitions: [],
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

  // `?setPlanUnchecked`: every third track of plan 1 is not yet compared with
  // its audio file for its first two asks, as on a slow disk. In plan 2,
  // track index 3 ("Night Ferry") starts unchecked and settles on recheck.
  const asked1 = new Map<number, number>();
  const asked2 = new Map<number, number>();
  return {
    onSetPlanBuilt: () => () => {},
    setPlanRows: ids => Promise.resolve(ids.flatMap(id => {
      const late = lateRowById.get(id);
      if (late) return [late];
      return all.filter(r => r.id === id);
    })),
    setPlanRead: async (command, args) => {
      await Promise.resolve();
      const flags = typeof location === "undefined" ? new URLSearchParams() : new URLSearchParams(location.search);
      if (flags.has("setPlanError")) throw new Error("Set plans could not be read: service unavailable");
      if (command === "setplans.list") {
        if (flags.has("setPlanEmpty") || rows.length === 0) return { set_plans: [] };
        return {
          set_plans: [
            { id: 1, name: stored1.name, tracks: stored1.plan.tracks.length },
            ...(lateRows.length >= lateCount ? [{ id: 2, name: stored2.name, tracks: stored2.plan.tracks.length }] : []),
          ],
        };
      }
      if (command === "setplans.check") {
        const text = typeof args.recipe === "string" ? args.recipe : "";
        return { valid: true, recipe: text.includes("late room") ? recipe2 : recipe1, problems: [] };
      }
      if (command === "setplans.show") {
        if (args.id === 1) return stored1;
        if (args.id === 2 && lateRows.length >= lateCount) return stored2;
        throw new Error("Set plan not found");
      }
      if (command === "facts.standing") return { standing: null };
      const id = typeof args.id === "string" ? args.id : "";
      const at2 = lateRows.findIndex(r => r.id === id);
      if (at2 >= 0) {
        const times = (asked2.get(at2) ?? 0) + 1;
        asked2.set(at2, times);
        const audio = at2 === 3 && times <= 1 ? "unchecked" : "checked";
        return {
          intensity: {
            stale: false,
            superseded: false,
            value: {
              summary: { intensity: means2[at2] },
              curve: { offset_seconds: 0, step_seconds: 1, intensity: curves2[at2] },
            },
          },
          previous: [],
          audio,
        };
      }
      const at = rows.findIndex(r => r.id === id);
      const row = rows[at];
      if (!row || (!crowded && at === 3)) return { intensity: null, previous: [] };
      const times = (asked1.get(at) ?? 0) + 1;
      asked1.set(at, times);
      const audio = flags.has("setPlanUnchecked") && at % 3 === 1 && times <= 2 ? "unchecked" : "checked";
      return {
        intensity: {
          stale: false,
          superseded: false,
          value: {
            summary: { intensity: means1[at] },
            curve: { offset_seconds: 0, step_seconds: 1, intensity: curves1[at] },
          },
        },
        previous: [],
        audio,
      };
    },
  };
}
