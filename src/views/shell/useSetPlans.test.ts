import { describe, expect, it, vi } from "vitest";
import type { Backend, RowDto } from "@/ipc/types";
import type { PlanTrack } from "@/lib/setPlan";
import { measured } from "./useSetPlans";
const track: PlanTrack = { id: "1", title: "Test", position: 1, at: 0, bpm: 124, key: "8A", intensity: 0.6, target_intensity: 0.5, situations: [], genres: [] };
const backend = (answer: unknown) => ({ setPlanRead: vi.fn().mockResolvedValue(answer) }) as unknown as Backend;
describe("measured curves in a Set plan", () => {
  it("does not invent a curve from the stored mean or use stale measurements", async () => {
    const missing = await measured(backend({ intensity: null }), track);
    expect(missing.curve).toBeUndefined();
    expect(missing.measuredMean).toBeUndefined();
    expect(missing.intensity).toBe(0.6);
    expect(missing.problem).toBe("Track no longer in the Library");
    const stale = await measured(backend({ intensity: { stale: true, value: { curve: { intensity: [0.5], offset_seconds: 0, step_seconds: 1 } } } }), track);
    expect(stale.curve).toBeUndefined();
    expect(stale.measuredMean).toBeUndefined();
  });
  it("preserves the curve’s timing and distinguishes a refused read from never measured", async () => {
    const row = { id: "1", durationSec: 120 } as RowDto;
    const current = await measured(backend({ intensity: { value: { summary: { intensity: 0.4 }, curve: { intensity: [0.2, 0.6], offset_seconds: 4, step_seconds: 2 } } } }), track, row);
    expect(current).toMatchObject({ duration: 120, measuredMean: 0.4, curve: [0.2, 0.6], curveOffset: 4, curveStep: 2 });
    const failed = backend(null); vi.spyOn(failed, "setPlanRead").mockRejectedValue(new Error("service stopped"));
    expect((await measured(failed, track, row)).problem).toContain("service stopped");
  });
});
