import type { Backend, RowDto } from "./types";
import type { Recipe, SetPlan } from "@/lib/setPlan";

/** Fictional, deterministic demonstration; the plan uses actual mock Library rows. */
export function createMockSetPlan(all: RowDto[]): Pick<Backend, "setPlanRead" | "setPlanRows" | "onSetPlanBuilt"> {
  const names = ["Low Sun", "Fernlight", "Open Field", "Saltwater Choir", "Ember Row", "Arc Lamp", "Cold Start", "Undertow", "Glass Harbour", "Signal Fire", "Quiet Engine", "First Light", "Tidal Memory", "Distant Rooms"];
  const artists = ["Ostrava Club", "Dovecote", "Hale & Wren", "Mara Venn", "Juno Halde"];
  const keys = ["5A", "6A", "7A", "7A", "8A", "9A", "11A", "11B", "12B", "12B", "1B", "2B", "9A", "8A"];
  const levels = [0.25, 0.31, 0.38, 0.43, 0.50, 0.60, 0.70, 0.76, 0.84, 0.88, 0.65, 0.40, 0.58, 0.48];
  const fixture = typeof location !== "undefined" && new URLSearchParams(location.search).has("setPlanFixture");
  const rows = fixture ? all.slice(0, 14) : all.length >= 100 ? all.slice(-14) : [];
  // Only the explicit visual fixture changes Library metadata. The normal
  // demo must keep imported tracks (including those restored at the tail)
  // intact, and its plan must describe the rows the Library actually holds.
  if (fixture) rows.forEach((r, i) => Object.assign(r, { title: names[i], artist: artists[i % artists.length], key: keys[i], bpmX100: (122 + Math.min(i, 8)) * 100, durationSec: 280 + (i * 37) % 135, rating: i === 3 ? 3 : r.rating }));
  const recipe: Recipe = { intensity: { max_step: 0.3, missing: "energy", shape: [{ at: 0, intensity: 0.25 }, { at: 0.8, intensity: 0.88 }, { at: 1, intensity: 0.4 }] }, tempo: { max_change: 4 }, key: { max_moves: 2, key_lock: true } };
  const stored: SetPlan = {
    id: 1, name: "Friday · slow burn", recipe: 'version = 1\nname = "Friday · slow burn"\ntracks = 12\n[intensity]\nmissing = "energy"\nmax_step = 0.3\nshape = [{at=0, intensity=0.25}, {at=0.8, intensity=0.88}, {at=1, intensity=0.4}]\n[tempo]\nmax_change = 4\n[key]\nmax_moves = 2', recipe_file: "slow-burn.recipe", pool: rows.map(r => r.id),
    plan: { tracks: rows.slice(0, 12).map((r, i) => ({ id: r.id, title: r.title, position: i + 1, at: i / 11, key: r.key, bpm: r.bpmX100 / 100, intensity: i === 3 ? 0.5 : levels[i]!, target_intensity: i <= 9 ? 0.25 + i / 9 * 0.63 : 0.88 - (i - 9) / 2 * 0.48, situations: [i < 3 ? "Opener" : i < 7 ? "Tension builder" : i < 10 ? "Peak time" : "Closer"], genres: [r.genre] })), transitions: [] },
  };
  stored.plan.transitions = stored.plan.tracks.slice(1).map((b, i) => ({ from_track: rows[i]!.id, to_track: b.id, criteria: [{ criterion: "intensity", score: 0.8, reason: i < 5 ? "Build gradually toward the Recipe’s peak" : i < 9 ? "Hold the peak before easing the room down" : "Leave space for the closing tracks" }], ...(fixture && i % 3 !== 0 ? { mix_out_seconds: rows[i]!.durationSec - 32, mix_in_seconds: 16 } : {}) }));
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
      if (!row || at === 3) return { intensity: null, previous: [] };
      const curve = Array.from({ length: row.durationSec }, (_, i) => {
        const phase = i / row.durationSec;
        const envelope = phase < 0.08 ? phase / 0.08 : phase > 0.93 ? (1 - phase) / 0.07 : 1;
        const breakdown = phase > 0.42 && phase < 0.56 ? 0.55 : 1;
        return Math.max(0, Math.min(1, levels[at]! * envelope * breakdown + Math.sin(i * 0.17) * 0.035 + Math.sin(i * 0.7) * 0.018));
      });
      return { intensity: { stale: false, superseded: false, value: { summary: { intensity: levels[at] }, curve: { offset_seconds: 0, step_seconds: 1, intensity: curve } } }, previous: [] };
    },
  };
}
