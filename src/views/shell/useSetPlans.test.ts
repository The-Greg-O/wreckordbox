import { describe, expect, it, vi } from "vitest";
import type { Backend, RowDto } from "@/ipc/types";
import type { PlanTrack } from "@/lib/setPlan";
import { measured, recheck, withSettled } from "./useSetPlans";
const track: PlanTrack = { id: "1", title: "Test", position: 1, at: 0, bpm: 124, key: "8A", intensity: 0.6, target_intensity: 0.5, situations: [], genres: [] };
const backend = (answer: unknown) => ({ setPlanRead: vi.fn().mockResolvedValue(answer) }) as unknown as Backend;
describe("measured curves in a Set plan", () => {
  it("does not invent a curve from the stored mean or use stale measurements", async () => {
    const missing = await measured(backend({ intensity: null }), track, undefined, 2);
    expect(missing.curve).toBeUndefined();
    expect(missing.measuredSummary).toBeUndefined();
    expect(missing.intensity).toBe(0.6);
    expect(missing.problem).toBe("Track no longer in the Library");
    const stale = await measured(backend({ intensity: { stale: true, value: { method: { version: 2 }, curve: { intensity: [0.5], offset_seconds: 0, step_seconds: 1 } } } }), track, undefined, 2);
    expect(stale.curve).toBeUndefined();
    expect(stale.measuredSummary).toBeUndefined();
  });
  it("preserves the curve’s timing and distinguishes a refused read from never measured", async () => {
    const row = { id: "1", durationSec: 120 } as RowDto;
    const current = await measured(backend({ intensity: { value: { method: { version: 2 }, summary: { intensity: 0.4 }, curve: { intensity: [0.2, 0.6], offset_seconds: 4, step_seconds: 2 } } } }), track, row, 2);
    expect(current).toMatchObject({ duration: 120, measuredSummary: 0.4, curve: [0.2, 0.6], curveOffset: 4, curveStep: 2 });
    const failed = backend(null); vi.spyOn(failed, "setPlanRead").mockRejectedValue(new Error("service stopped"));
    expect((await measured(failed, track, row, 2)).problem).toContain("service stopped");
  });
  it("shows an Intensity not yet compared with the audio as last measured, and settles it either way when asked again", async () => {
    const row = { id: "1", durationSec: 120 } as RowDto;
    const held = { stale: false, superseded: false, value: { method: { version: 2 }, summary: { intensity: 0.4 }, curve: { intensity: [0.2, 0.6], offset_seconds: 0, step_seconds: 1 } } };
    const waiting = await measured(backend({ intensity: held, audio: "unchecked" }), track, row, 2);
    expect(waiting).toMatchObject({ unchecked: true, measuredSummary: 0.4, curve: [0.2, 0.6] });
    // Nothing measured is nothing to check: the ordinary "no Intensity" state.
    expect((await measured(backend({ intensity: null, audio: "unchecked" }), track, row, 2)).unchecked).toBeUndefined();
    const current = await recheck(backend({ intensity: held, audio: "checked" }), waiting, 2);
    expect(current.unchecked).toBeUndefined();
    expect(current.curve).toEqual([0.2, 0.6]);
    // The audio had changed: the curve it was shown with goes.
    const stale = await recheck(backend({ intensity: null, previous: [{ ...held, stale: true }], audio: "checked" }), waiting, 2);
    expect(stale.unchecked).toBeUndefined();
    expect(stale.curve).toBeUndefined();
    expect(stale.measuredSummary).toBeUndefined();
    const other = { ...track, id: "2", curve: [0.9] };
    const moved = withSettled([other, { ...waiting, position: 2 }], new Map([["1", stale]]));
    expect(moved[0]).toBe(other);
    expect(moved[1]).toMatchObject({ id: "1", position: 2 });
    expect(moved[1]!.curve).toBeUndefined();
    expect(moved[1]!.unchecked).toBeUndefined();
  });
  it("never mixes method versions: a Measurement of another version than the plan's leaves the plan's own value and no curve", async () => {
    const row = { id: "1", durationSec: 120 } as RowDto;
    const v3 = { stale: false, superseded: false, value: { method: { version: 3 }, summary: { intensity: 0.9, mean: 0.5, low: 0.2 }, curve: { intensity: [0.2, 0.9], offset_seconds: 0, step_seconds: 1 } } };
    const v2 = { stale: false, superseded: false, value: { method: { version: 2 }, summary: { intensity: 0.7, high: 0.8, low: 0.6 }, curve: { intensity: [0.6, 0.8], offset_seconds: 0, step_seconds: 1 } } };
    // A version 2 plan, a track already re-measured at version 3.
    const remeasured = await measured(backend({ intensity: v3, method_version: 3, needs_remeasure: false }), track, row, 2);
    expect(remeasured).toMatchObject({ intensity: 0.6, otherVersion: true, measurementVersion: 3 });
    expect(remeasured.measuredSummary).toBeUndefined();
    expect(remeasured.curve).toBeUndefined();
    expect(remeasured.needsRemeasure).toBeUndefined();
    // The same plan, a track still at version 2: its own version, so it is shown, and it waits.
    const waiting = await measured(backend({ intensity: v2, method_version: 3, needs_remeasure: true }), track, row, 2);
    expect(waiting).toMatchObject({ measuredSummary: 0.7, curve: [0.6, 0.8], needsRemeasure: true, measurementVersion: 2 });
    expect(waiting.otherVersion).toBeUndefined();
    // A version 3 plan: the version 2 Measurement is not used; the version 3 one is, as the track at its hardest.
    const old = await measured(backend({ intensity: v2, method_version: 3, needs_remeasure: true }), track, row, 3);
    expect(old).toMatchObject({ intensity: 0.6, otherVersion: true, needsRemeasure: true });
    expect(old.measuredSummary).toBeUndefined();
    expect(old.curve).toBeUndefined();
    expect(await measured(backend({ intensity: v3, method_version: 3, needs_remeasure: false }), track, row, 3)).toMatchObject({ measuredSummary: 0.9, curve: [0.2, 0.9] });
    // A Measurement that names no version is not assumed to be the plan's.
    const unnamed = await measured(backend({ intensity: { ...v3, value: { summary: v3.value.summary, curve: v3.value.curve } } }), track, row, 3);
    expect(unnamed.otherVersion).toBe(true);
    expect(unnamed.measuredSummary).toBeUndefined();
    // Asked again once re-measured, a waiting track of a version 3 plan gets its curve and stops waiting.
    const settled = withSettled([old], new Map([["1", await recheck(backend({ intensity: v3, method_version: 3, needs_remeasure: false }), old, 3)]]));
    expect(settled[0]).toMatchObject({ measuredSummary: 0.9, curve: [0.2, 0.9] });
    expect(settled[0]!.otherVersion).toBeUndefined();
    expect(settled[0]!.needsRemeasure).toBeUndefined();
  });
});
