/**
 * MEMORY (`M`) in Intake stores a memory cue at the playhead.
 *
 * The shell's player draws no cue point, so a memory cue stored there instead
 * landed wherever the deck was last cued or paused, beats away from the beat
 * under the playhead. What is checked is what the DJ sees: the new marker on
 * the detail waveform, against the playhead's line.
 */
import { expect, test, type Page } from "@playwright/test";
import { engine, engineMovedFrom, jumpBack, pauseButton, playButton, player, seedShell, tempo } from "./compactPlayer";

// Use the built mock on Playwright's preview server.
test.use({ baseURL: `http://localhost:${(Number(process.env.E2E_PORT) || 1420) + 1}` });

const detail = (page: Page) => player(page).getByTestId("large-player-detail");
const head = (page: Page) => player(page).getByTestId("large-player-head");
const overviewMarks = (page: Page) => player(page).getByTestId("compact-player-overview").locator('[data-cue=""]');

const middle = async (page: Page) => {
  const box = (await detail(page).boundingBox())!;
  return { x: box.x + box.width / 2, y: box.y + box.height * 0.6 };
};

/** How far each memory marker on the detail stands from the playhead, in pixels. */
async function marksFromHead(page: Page): Promise<number[]> {
  const at = await head(page).evaluate((el) => { const b = el.getBoundingClientRect(); return b.left + b.width / 2; });
  return detail(page).locator('[data-cue=""]').evaluateAll((all, x) =>
    all.map((el) => { const b = el.getBoundingClientRect(); return b.left + b.width / 2 - x; }), at);
}

/** Intake with an analysed track on the deck, and its count of memory cues. */
async function openIntake(page: Page): Promise<number> {
  await seedShell(page);
  await page.goto("/?writable=1");
  await page.getByRole("tablist", { name: "Views" }).getByRole("tab", { name: "Intake" }).click();
  const rows = page.getByRole("listbox", { name: "Intake queue" }).getByRole("option");
  await expect(rows.first()).toBeVisible();
  const count = await rows.count();
  for (let at = 0; at < count; at += 1) {
    const id = (await rows.nth(at).getAttribute("data-track"))!;
    const gridded = await page.evaluate((track) =>
      (window as unknown as { __gridOf: (id: string) => unknown }).__gridOf(track) !== null, id);
    if (!gridded) continue;
    await rows.nth(at).click();
    await expect(player(page).getByRole("group", { name: "Beat grid" })).toHaveAttribute("data-ready");
    await expect(player(page).getByRole("group", { name: "Hot cue pads" })).toHaveAttribute("data-ready");
    return overviewMarks(page).count();
  }
  throw new Error("no queued track has a grid");
}

test("paused by a click and moved back to a beat, M puts the memory cue on that beat", async ({ page }) => {
  const before = await openIntake(page);
  await playButton(page).click();
  await expect.poll(async () => (await engine(page)).aNow).toBeGreaterThan(3);
  const at = await middle(page);
  // Heard the beat, clicked to pause a little past it.
  await page.mouse.click(at.x, at.y);
  await expect(playButton(page)).toBeVisible();

  // Pull the waveform right, back to the beat.
  const past = (await engine(page)).a;
  await page.mouse.move(at.x, at.y);
  await page.mouse.down();
  await page.mouse.move(at.x + 60, at.y, { steps: 4 });
  await page.mouse.up();
  await engineMovedFrom(page, past);
  const beat = 60 / (await tempo(page));
  const target = (await engine(page)).a;
  expect(past - target).toBeGreaterThan(beat * 0.6);

  await page.keyboard.press("m");
  await expect(overviewMarks(page)).toHaveCount(before + 1);
  // Q is on: the beat nearest the playhead, so within half a beat of it, and
  // the distance the drag covered is what half a beat is measured by.
  const half = (60 / (past - target)) * (beat / 2);
  await expect.poll(async () => Math.min(...(await marksFromHead(page)).map(Math.abs))).toBeLessThan(half + 2);
  await expect(playButton(page)).toBeVisible();
});

test("after a beat jump M stores the cue under the playhead, and CUE returns there", async ({ page }) => {
  const before = await openIntake(page);
  await playButton(page).click();
  await expect.poll(async () => (await engine(page)).aNow).toBeGreaterThan(4);
  await pauseButton(page).click();
  await page.keyboard.press("c");
  await page.waitForTimeout(150);
  const from = (await engine(page)).a;
  await jumpBack(page).click();
  const landed = await engineMovedFrom(page, from);

  await page.keyboard.press("m");
  await expect(overviewMarks(page)).toHaveCount(before + 1);
  await expect.poll(async () => Math.min(...(await marksFromHead(page)).map(Math.abs))).toBeLessThan(3);

  // The stored cue is the cue point too: CUE while playing comes back to it.
  await playButton(page).click();
  await expect.poll(async () => (await engine(page)).aNow).toBeGreaterThan(landed + 0.8);
  await page.keyboard.press("c");
  await expect.poll(async () => Math.abs((await engine(page)).a - landed)).toBeLessThan(0.05);
});

test("playing, M stores the beat being played and the deck plays on", async ({ page }) => {
  const before = await openIntake(page);
  await playButton(page).click();
  await expect.poll(async () => (await engine(page)).aNow).toBeGreaterThan(3);
  await page.keyboard.press("m");
  const pressed = (await engine(page)).aNow;
  await expect(overviewMarks(page)).toHaveCount(before + 1);
  await expect(pauseButton(page)).toBeVisible();

  await page.keyboard.press("c");
  const beat = 60 / (await tempo(page));
  await expect.poll(async () => Math.abs((await engine(page)).a - pressed)).toBeLessThan(beat / 2 + 0.1);
});
