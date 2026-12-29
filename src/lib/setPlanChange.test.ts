import { describe, expect, it, vi } from "vitest";
import type { Backend, RowDto } from "@/ipc/types";
import type { PlanTrack, SetPlan, SetPlanData } from "./setPlan";
import {
  isUnsupportedSetPlanCommand,
  NOT_AVAILABLE_MESSAGE,
  reconcileSavedPlan,
  runSetPlanChange,
  saveSetPlanOrder,
} from "./setPlanChange";

const makeRow = (id: string): RowDto => ({
  id, trackNo: 1, title: `Title ${id}`, artist: "Artist", album: "", genre: "House", label: "", comment: "",
  bpmX100: 12400, key: "8A", durationSec: 300, rating: 3, analysed: 1, dateAdded: "2026-01-01",
  releaseDate: "2026-01-01", hotCues: [], artworkHue: 0, hasArtwork: false,
});

const makeTrack = (id: string, pos: number): PlanTrack => ({
  id, title: `Title ${id}`, position: pos, at: (pos - 1) / 2, bpm: 124, key: "8A",
  intensity: 0.5, target_intensity: 0.5, situations: [], genres: ["House"],
  row: makeRow(id), duration: 300, measuredSummary: 0.55, curve: [0.4, 0.55, 0.5], curveOffset: 0, curveStep: 1,
});

const makeData = (tracks: PlanTrack[]): SetPlanData => ({
  stored: {
    id: 1, name: "Draft 1", recipe: "", recipe_file: "test.recipe", pool: tracks.map(t => t.id),
    plan: { tracks, transitions: [], intensity_version: 3 },
  },
  recipe: {},
  tracks,
  pool: tracks.map(t => t.row!),
  methodVersion: 3,
});

const stripHydrated = (t: PlanTrack): PlanTrack => ({
  id: t.id, title: t.title, position: t.position, at: t.at, bpm: t.bpm, key: t.key,
  intensity: t.intensity, target_intensity: t.target_intensity, situations: t.situations, genres: t.genres,
});

describe("setPlanChange save, undo, and fallback logic", () => {
  it("recognizes unknown/unimplemented command errors cleanly", () => {
    expect(isUnsupportedSetPlanCommand({ detail: "unknown_command", message: "unknown command: setplans.edit" })).toBe(true);
    expect(isUnsupportedSetPlanCommand(new Error("unknown command: setplans.delete"))).toBe(true);
    expect(isUnsupportedSetPlanCommand(new Error("Command set_plan_change not found"))).toBe(true);
    expect(isUnsupportedSetPlanCommand(new Error("Library Protection is on"))).toBe(false);
  });

  it("saves reordered tracks when backend offers setplans.edit and preserves curves", async () => {
    const a = makeTrack("a", 1);
    const b = makeTrack("b", 2);
    const data = makeData([a, b]);
    const nextOrder = [b, a];
    const updatedFromService: SetPlan = {
      ...data.stored,
      plan: {
        tracks: [
          { ...stripHydrated(b), position: 1, at: 0 },
          { ...stripHydrated(a), position: 2, at: 1 },
        ],
        transitions: [{ from_track: "b", to_track: "a", criteria: [] }],
        intensity_version: 3,
      },
    };
    const backend: Pick<Backend, "setPlanChange"> = {
      setPlanChange: vi.fn().mockResolvedValue(updatedFromService),
    };

    const result = await saveSetPlanOrder(backend, 1, data, nextOrder);
    expect(backend.setPlanChange).toHaveBeenCalledWith("setplans.edit", { id: 1, order: ["b", "a"], source: { kind: "dj", name: "dj" }, expected_run: undefined });
    expect(result.kind).toBe("saved");
    if (result.kind === "saved") {
      expect(result.tracks.map(t => t.id)).toEqual(["b", "a"]);
      // Hydrated curve and row survived the save response without refetching.
      expect(result.tracks[0]!.curve).toEqual([0.4, 0.55, 0.5]);
      expect(result.tracks[0]!.row?.id).toBe("b");
      expect(result.data.tracks.map(t => t.id)).toEqual(["b", "a"]);
    }
  });

  it("falls back to local what-if when backend omits setPlanChange or reports unknown_command", async () => {
    const a = makeTrack("a", 1);
    const b = makeTrack("b", 2);
    const data = makeData([a, b]);

    const noMethod = await saveSetPlanOrder({}, 1, data, [b, a]);
    expect(noMethod).toEqual({ kind: "fallback", tracks: [b, a] });

    const unsupported = await saveSetPlanOrder(
      { setPlanChange: vi.fn().mockRejectedValue({ detail: "unknown_command", message: "unknown command: setplans.edit" }) },
      1, data, [b, a],
    );
    expect(unsupported).toEqual({ kind: "fallback", tracks: [b, a] });
  });

  it("reports real errors from setplans.edit instead of silently falling back", async () => {
    const a = makeTrack("a", 1);
    const b = makeTrack("b", 2);
    const data = makeData([a, b]);
    const res = await saveSetPlanOrder(
      { setPlanChange: vi.fn().mockRejectedValue(new Error("disk full")) },
      1, data, [b, a],
    );
    expect(res).toEqual({ kind: "error", message: "disk full" });
  });

  it("translates unsupported rename/delete/to_playlist/from_playlist into 'Not available in this build'", async () => {
    const missing = await runSetPlanChange({}, "setplans.delete", { id: 1 });
    expect(missing).toEqual({ ok: false, unsupported: true, message: NOT_AVAILABLE_MESSAGE });

    const unknown = await runSetPlanChange(
      { setPlanChange: vi.fn().mockRejectedValue(new Error("unknown command: setplans.to_playlist")) },
      "setplans.to_playlist",
      { id: 1, name: "Friday", folder: null },
    );
    expect(unknown).toEqual({ ok: false, unsupported: true, message: NOT_AVAILABLE_MESSAGE });

    const realErr = await runSetPlanChange(
      { setPlanChange: vi.fn().mockRejectedValue(new Error("Library Protection is on")) },
      "setplans.to_playlist",
      { id: 1, name: "Friday", folder: null },
    );
    expect(realErr).toEqual({ ok: false, unsupported: false, message: "Library Protection is on" });
  });

  it("reconcileSavedPlan falls back to pool rows for newly introduced tracks", () => {
    const a = makeTrack("a", 1);
    const b = makeTrack("b", 2);
    const data = makeData([a, b]);
    const updated: SetPlan = {
      ...data.stored,
      plan: { tracks: [stripHydrated(b)], transitions: [], intensity_version: 3 },
    };
    const merged = reconcileSavedPlan(data, [a], updated);
    expect(merged.tracks[0]!.row?.id).toBe("b");
    expect(merged.tracks[0]!.duration).toBe(300);
  });
});
