import { describe, expect, it } from "vitest";
import { meanScale, smoothIntensity, recipeTarget } from "./setPlanJourney";

describe("journey display", () => {
  it("averages twenty seconds without flattening a sustained breakdown or crossing tracks", () => {
    const raw = Array.from({ length: 120 }, (_, i) => i < 40 || i >= 80 ? (i % 2 ? 1 : 0.7) : 0.3);
    const smooth = smoothIntensity(raw, 1);
    expect(smooth[20]).toBeCloseTo(0.85, 2);
    expect(smooth[60]).toBeCloseTo(0.3);
    expect(smooth[100]).toBeCloseTo(0.85, 2);
    expect(smoothIntensity([0.8], 1)).toEqual([0.8]);
    expect(smoothIntensity([], 1)).toEqual([]);
    expect(smoothIntensity([0, 1, 0, 1], 10)).toEqual([0.5, 0.5, 0.5, 1]);
  });
  it("zooms to finite means and targets with room at both edges", () => {
    expect(meanScale([0.78, 0.84, null, 0.87])).toEqual({ low: 0.75, high: 0.9 });
    expect(meanScale([])).toEqual({ low: 0, high: 1 });
    const equal = meanScale([0.8, 0.8]);
    expect(equal.high).toBeGreaterThan(equal.low);
  });
  it("keeps the Recipe target at the position when a track moves", () => {
    const shape = [{ at: 0, intensity: 0.7 }, { at: 0.5, intensity: 0.9 }, { at: 1, intensity: 0.8 }];
    expect(recipeTarget(shape, 0.25)).toBeCloseTo(0.8);
    expect(recipeTarget(shape, 0.75)).toBeCloseTo(0.85);
    expect(recipeTarget(undefined, 0)).toBeNull();
  });
});
