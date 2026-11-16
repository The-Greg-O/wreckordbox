import { describe, expect, it } from "vitest";
import { keyMove, moveTrack, movedCount, transition, trackProblems, journey, type PlanTrack } from "./setPlan";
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
  it("checks the key as heard with key lock off, and its remaining detune", () => {
    const checked = transition(track("a", "8A", 128), track("b", "8A", 120), { key: { key_lock: false, max_moves: 1, max_detune: 5 } }, 1, 2);
    expect(checked.heard).not.toBe("8A");
    expect(checked.broken).toHaveLength(2);
  });

});
