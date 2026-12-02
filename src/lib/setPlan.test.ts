import { describe, expect, it } from "vitest";
import { keyMove, moveTrack, movedCount, normalizeServiceProblems, resolvePlanProblems, transition, trackProblems, journey, olderVersionNotice, planIntensityVersion, remeasureNotice, summaryMeaning, summaryName, type PlanTrack, type SetPlan } from "./setPlan";
const track = (id: string, key = "8A", bpm = 124, intensity = 0.5): PlanTrack => ({ id, title: id, key, bpm, intensity, target_intensity: 0.5, situations: [], genres: [], position: 1, at: 0 });
describe("Set plan what-if", () => {
  it("moves without losing tracks and counts changed positions; reset returns to zero", () => {
    const original = [track("a"), track("b"), track("c")];
    const moved = moveTrack(original, 0, 2);
    expect(moved.map(t => t.id)).toEqual(["b", "c", "a"]);
    expect(movedCount(original, moved)).toBe(3);
    expect(movedCount(original, moveTrack(moved, 2, 0))).toBe(0);
  });
  it("names directed keys, including wrap, relative and a boost only clockwise", () => {
    expect(keyMove("12A", "1A").name).toBe("+1");
    expect(keyMove("8A", "8B").name).toBe("relative");
    expect(keyMove("8A", "10A").name).toBe("boost");
    expect(keyMove("8A", "6A").name).toBe("−2 · wind-down");
    expect(keyMove("8A", "2A").name).toContain("clash");
    expect(keyMove("", "2A").cost).toBeNull();
  });
  it("counts broken transitions once while explaining all broken rules", () => {
    const result = transition(track("a"), track("b", "2A", 134, 0.9), { key: { max_moves: 1 }, tempo: { max_change: 4 }, intensity: { max_step: 0.2 } }, 1, 2);
    expect(result.broken).toHaveLength(3);
  });
  it("handles missing values honestly and folds double-time tempo when asked", () => {
    expect(transition({ ...track("a"), intensity: null, bpm: null, key: "" }, track("b"), {}, 1, 2).step).toBeNull();
    expect(transition(track("a", "8A", 70), track("b", "8A", 140), { tempo: { fold: true, max_change: 2 } }, 1, 2).broken).toEqual([]);
  });
  it("lays blocks on elapsed time; unknown durations are explicitly estimated", () => {
    const result = journey([{ ...track("a"), duration: 120 }, { ...track("b"), duration: 240 }, track("c")]);
    expect(result.blocks[1]?.start).toBe(120);
    expect(result.estimated).toBe(true);
    expect(result.total).toBe(540);
  });
  it("checks opening Situations and swapped tracks against missing-data and tempo-range rules", () => {
    const recipe = { situations: { place: [{ situation: "opener", from: 0, to: 0, require: true }] }, tempo: { min_bpm: 120, max_bpm: 130 }, intensity: { missing: "leave_out" } };
    expect(trackProblems({ ...track("a", "8A", 70), intensity: null }, recipe, 0, 12)).toHaveLength(3);
    expect(trackProblems(track("a", "8A", 62), { tempo: { min_bpm: 120, max_bpm: 130, fold: true } }, 1, 12)).toEqual([]);
  });
  it("uses Energy for scoring when the Recipe allows it and the recording has no measurement", () => {
    const first = { ...track("a"), intensity: null, energy: 4 };
    const second = { ...track("b"), intensity: null, energy: 3 };
    const recipe = { intensity: { missing: "energy" } };
    expect(trackProblems(first, recipe, 0, 2)).toEqual([]);
    expect(transition(first, second, recipe, 1, 2).step).toBe(-0.25);
    expect(trackProblems(first, { intensity: { missing: "leave_out" } }, 0, 2)).toHaveLength(1);
  });
  it("checks the key as heard with key lock off, and its remaining detune", () => {
    const checked = transition(track("a", "8A", 128), track("b", "8A", 120), { key: { key_lock: false, max_moves: 1, max_detune: 5 } }, 1, 2);
    expect(checked.heard).not.toBe("8A");
    expect(checked.broken).toHaveLength(2);
  });
});
describe("Intensity method versions in a Set plan", () => {
  const plan = (intensity_version?: number | null, tracks: PlanTrack[] = [track("a")]) => ({ plan: { tracks, transitions: [], ...(intensity_version === undefined ? {} : { intensity_version }) } }) as Pick<SetPlan, "plan">;
  it("reads a plan that names no version and holds Intensity values as version 2", () => {
    expect(planIntensityVersion(plan())).toBe(2);
    expect(planIntensityVersion(plan(null))).toBe(2);
    expect(planIntensityVersion(plan(3))).toBe(3);
  });
  it("gives a plan with no Intensity values no version of its own, and no older-version notice", () => {
    const none = plan(null, [{ ...track("a"), intensity: null, target_intensity: null }]);
    expect(planIntensityVersion(none)).toBeNull();
    expect(olderVersionNotice(planIntensityVersion(none), 3)).toBeNull();
  });
  it("calls the per-track summary what it is under the plan's version", () => {
    expect(summaryName(2)).toBe("mean");
    expect(summaryName(3)).toBe("hardest");
    expect(summaryMeaning(2)).toBe("Measured mean used by the plan");
    expect(summaryMeaning(3)).toContain("the track at its hardest (90th percentile of its curve)");
    expect(summaryMeaning(3)).not.toContain("mean");
  });
  it("says a plan was built under an older version only when the service measures with a newer one", () => {
    expect(olderVersionNotice(2, 3)).toBe("Built with Intensity version 2. The Library is now measured by version 3, whose scale differs, so this plan shows the values it was built with. Build it again from a Recipe marked version = 3.");
    expect(olderVersionNotice(3, 3)).toBeNull();
    expect(olderVersionNotice(2, null)).toBeNull();
  });
  it("counts the tracks waiting to be re-measured without naming a CLI command", () => {
    const waiting = (id: string): PlanTrack => ({ ...track(id), needsRemeasure: true, measurementVersion: 2 });
    expect(remeasureNotice([track("a"), track("b")], 3)).toBeNull();
    expect(remeasureNotice([waiting("a"), track("b"), waiting("c"), waiting("d")], 3)).toBe("3 tracks waiting to be re-measured (Intensity version 2 → 3)");
    expect(remeasureNotice([waiting("a"), track("b")], 3)).toBe("1 track waiting to be re-measured (Intensity version 2 → 3)");
    expect(remeasureNotice([{ ...track("a"), needsRemeasure: true }], null)).toBe("1 track waiting to be re-measured");
  });
});

describe("Set plan problems resolution", () => {
  it("reads the service's own name for the list", () => {
    expect(normalizeServiceProblems({ count: 2, sentences: ["a", "b"] })).toEqual({ count: 2, items: ["a", "b"] });
  });

  it("prefers service-supplied problem counts and sentences over client-only transition counts", () => {
    const service = normalizeServiceProblems({
      count: 5,
      items: [
        "Transition 2→3: key move exceeds 2",
        "Recipe length is 9000s; draft runs for 8657s",
        "Pin needs position 21",
        "Position 9: outside section",
        "Transition 5→6: key move exceeds 2",
      ],
    });
    const checks = [{ broken: ["key move exceeds 2"] }, { broken: [] }];
    const resolved = resolvePlanProblems(service, checks, { key: { max_moves: 2 } }, true);
    expect(resolved).toEqual({
      count: 5,
      items: service!.items,
      fromService: true,
    });
  });

  it("falls back to transition checks when service omits problems or plan has local moves", () => {
    const service = normalizeServiceProblems({ count: 5, items: ["length problem"] });
    const checks = [{ broken: ["key move exceeds 2"] }, { broken: [] }, { broken: ["tempo stretch exceeds 4%"] }];
    expect(resolvePlanProblems(null, checks, { key: { max_moves: 2 } }, true)).toEqual({
      count: 2,
      items: ["Transition 1→2: key move exceeds 2", "Transition 3→4: tempo stretch exceeds 4%"],
      fromService: false,
    });
    expect(resolvePlanProblems(service, checks, { key: { max_moves: 2 } }, false)).toEqual({
      count: 2,
      items: ["Transition 1→2: key move exceeds 2", "Transition 3→4: tempo stretch exceeds 4%"],
      fromService: false,
    });
    expect(resolvePlanProblems(null, checks, null, true)).toEqual({ count: 0, items: [], fromService: false });
  });
});
