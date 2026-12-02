import { expect, it } from "vitest";
import { createMockBackend } from "./backend-mock";

it("returns service-shaped Set plan listings, clocks, problems and playlist links", async () => {
  const backend = createMockBackend({ trackCount: 120 });
  const draft = await backend.setPlanRead("setplans.show", { id: 1 });
  expect(draft).toMatchObject({
    created_at: expect.any(Number),
    plan: {
      problems: { count: expect.any(Number), sentences: expect.any(Array) },
      pins: [expect.objectContaining({ asked: "7:20 pm", start_seconds: expect.any(Number) })],
      tracks: expect.arrayContaining([expect.objectContaining({ duration_seconds: expect.any(Number), wall_clock: "7:00 pm" })]),
    },
  });
  const { plan, recipe } = draft as { plan: { problems: { count: number; sentences: string[] } }; recipe: string };
  expect(plan.problems).toEqual({ count: plan.problems.sentences.length, sentences: expect.any(Array) });
  expect(await backend.setPlanRead("setplans.check", { stored: true, recipe })).toMatchObject({
    valid: true, recipe: { tracks: 0, length_seconds: 3000 },
  });
  expect(await backend.setPlanRead("setplans.check", { stored: true, recipe: "" })).toMatchObject({
    valid: true, recipe: { tracks: 0, length_seconds: null, pin: [] },
  });
  const saved = await backend.setPlanChange!("setplans.to_playlist", { id: 1 }) as { playlist: string };
  const linked = { playlist_id: saved.playlist, plan_id: 1, plan_exists: true, plan_name: "Friday · slow burn" };
  expect(await backend.setPlanRead("setplans.list", {})).toMatchObject({
    set_plans: [{ id: 2, score: expect.any(Number) }, { id: 1, recipe_file: "slow-burn.recipe" }],
    linked_playlists: [linked],
  });
  await backend.setPlanChange!("setplans.delete", { id: 1 });
  expect(await backend.setPlanRead("setplans.list", {})).toMatchObject({ linked_playlists: [{ ...linked, plan_exists: false }] });
  expect(await backend.setPlanRead("setplans.playlist", { playlist: saved.playlist })).toMatchObject({
    origin: { id: 1 }, plan: { overlap_seconds: 45, start_clock: "19:00", problems: { sentences: expect.any(Array) } },
  });
});
