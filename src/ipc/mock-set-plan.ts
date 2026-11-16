import type { Backend, RowDto } from "./types";
import { recipeTarget } from "@/lib/setPlanJourney";
import type { Recipe, SetPlan } from "@/lib/setPlan";

/** Fictional, deterministic demonstration; the plan uses actual mock Library rows. */
export function createMockSetPlan(all: RowDto[]): Pick<Backend, "setPlanRead" | "setPlanRows" | "onSetPlanBuilt"> {
  const names = ["Low Sun", "Fernlight", "Open Field", "Saltwater Choir", "Ember Row", "Arc Lamp", "Cold Start", "Undertow", "Glass Harbour", "Signal Fire", "Quiet Engine", "First Light", "Tidal Memory", "Distant Rooms"];
  const artists = ["Ostrava Club", "Dovecote", "Hale & Wren", "Mara Venn", "Juno Halde"];
  const keys = ["5A", "6A", "7A", "7A", "8A", "9A", "11A", "11B", "12B", "12B", "1B", "2B", "9A", "8A"];
  const levels = [0.25, 0.31, 0.38, 0.43, 0.50, 0.60, 0.70, 0.76, 0.84, 0.88, 0.65, 0.40, 0.58, 0.48];
  const fixture = typeof location !== "undefined" && new URLSearchParams(location.search).has("setPlanFixture");
  const crowded = !fixture || new URLSearchParams(location.search).has("setPlanCrowded");
  const count = crowded ? 29 : 12;
  const rows = fixture ? all.slice(0, count + 2) : all.length >= 100 ? all.slice(-(count + 2)) : [];
  // Only the explicit visual fixture changes Library metadata. The normal
  // demo must keep imported tracks (including those restored at the tail)
  // intact, and its plan must describe the rows the Library actually holds.
  if (fixture) rows.forEach((r, i) => Object.assign(r, { title: `${names[i % names.length]}${i >= names.length ? " (After Hours Version)" : ""}`, artist: artists[i % artists.length], key: keys[i % keys.length], bpmX100: (122 + Math.min(i, 8)) * 100, durationSec: 280 + (i * 37) % 135, rating: i === 3 ? 3 : r.rating }));
  const level = (i: number) => crowded ? 0.76 + ((i * 7) % 12) / 100 : levels[i % levels.length]!;
  const shape = crowded ? [{ at: 0, intensity: 0.76 }, { at: 0.5, intensity: 0.86 }, { at: 1, intensity: 0.76 }] : [{ at: 0, intensity: 0.25 }, { at: 0.8, intensity: 0.88 }, { at: 1, intensity: 0.4 }];
  const recipe: Recipe = { intensity: { max_step: 0.3, missing: "energy", shape }, tempo: { max_change: 4 }, key: { max_moves: 2, key_lock: true } };
  const curves = rows.map((row, at) => Array.from({ length: row.durationSec }, (_, i) => {
    const phase = i / row.durationSec;
    const intro = crowded ? 0.5 + 0.08 * (at % 4) : 0;
    const envelope = phase < 0.08 ? intro + (1 - intro) * phase / 0.08 : phase > 0.93 ? intro + (1 - intro) * (1 - phase) / 0.07 : 1;
    const dipAt = crowded ? 0.3 + (at % 5) * 0.08 : 0.42;
    const dipLength = crowded ? 0.06 + (at % 3) * 0.025 : 0.14;
    const breakdown = phase > dipAt && phase < dipAt + dipLength ? (crowded ? 0.6 + (at % 4) * 0.08 : 0.55) : 1;
    return Math.max(0, Math.min(1, level(at) * envelope * breakdown + Math.sin(i * 0.17) * 0.035 + Math.sin(i * 2.37 + at) * (crowded ? 0.12 : 0.018)));
  }));
  const means = curves.map(curve => curve.reduce((sum, value) => sum + value, 0) / Math.max(1, curve.length));
  const stored: SetPlan = {
    id: 1, name: "Friday · slow burn", recipe: 'version = 1\nname = "Friday · slow burn"\ntracks = 12\n[intensity]\nmissing = "energy"\nmax_step = 0.3\nshape = [{at=0, intensity=0.25}, {at=0.8, intensity=0.88}, {at=1, intensity=0.4}]\n[tempo]\nmax_change = 4\n[key]\nmax_moves = 2', recipe_file: "slow-burn.recipe", pool: rows.map(r => r.id),
    plan: { tracks: rows.slice(0, count).map((r, i) => ({ id: r.id, title: r.title, position: i + 1, at: i / (count - 1), key: r.key, bpm: r.bpmX100 / 100, intensity: !crowded && i === 3 ? 0.5 : means[i]!, target_intensity: recipeTarget(shape, i / (count - 1)), situations: [i < 3 ? "Opener" : i < 7 ? "Tension builder" : i < 10 ? "Peak time" : "Closer"], genres: [r.genre] })), transitions: [] },
  };
  stored.recipe = `version = 1
name = "Friday · slow burn"
tracks = ${count}
[intensity]
missing = "energy"
max_step = 0.3
shape = [${shape.map(p => `{at=${p.at}, intensity=${p.intensity}}`).join(", ")}]
[tempo]
max_change = 4
[key]
max_moves = 2`;
  stored.plan.transitions = stored.plan.tracks.slice(1).map((b, i) => ({ from_track: rows[i]!.id, to_track: b.id, criteria: [{ criterion: "intensity", score: 0.8, reason: i < 5 ? "Build gradually toward the Recipe’s peak" : i < 9 ? "Hold the peak before easing the room down" : "Leave space for the closing tracks" }], ...(fixture && !crowded && i % 3 !== 0 ? { mix_out_seconds: rows[i]!.durationSec - 32, mix_in_seconds: 16 } : {}) }));
  // `?setPlanUnchecked`: every third track is not yet compared with its audio
  // file for its first two asks, as on a slow disk.
  const asked = new Map<number, number>();
  return {
    onSetPlanBuilt: () => () => {},
    setPlanRows: ids => Promise.resolve(ids.flatMap(id => all.filter(r => r.id === id))),
    setPlanRead: async (command, args) => {
      await Promise.resolve();
      const flags = typeof location === "undefined" ? new URLSearchParams() : new URLSearchParams(location.search);
      if (flags.has("setPlanError")) throw new Error("Set plans could not be read: service unavailable");
      if (command === "setplans.list") return { set_plans: (flags.has("setPlanEmpty") || rows.length === 0) ? [] : [{ id: 1, name: stored.name, tracks: stored.plan.tracks.length }] };
      if (command === "setplans.check") return { valid: true, recipe, problems: [] };
      if (command === "setplans.show") { if (args.id !== 1) throw new Error("Set plan not found"); return stored; }
      if (command === "facts.standing") return { standing: null };
      const at = rows.findIndex(r => r.id === args.id), row = rows[at];
      if (!row || (!crowded && at === 3)) return { intensity: null, previous: [] };
      const times = (asked.get(at) ?? 0) + 1; asked.set(at, times);
      const audio = flags.has("setPlanUnchecked") && at % 3 === 1 && times <= 2 ? "unchecked" : "checked";
      return { intensity: { stale: false, superseded: false, value: { summary: { intensity: means[at] }, curve: { offset_seconds: 0, step_seconds: 1, intensity: curves[at] } } }, previous: [], audio };
    },
  };
}
