import { expect, test } from "@playwright/test";
import {
  elapsedSeconds, engine, expectHeadAt, jumpForward, load, overview, pauseButton, playButton, player, seekTo, size,
} from "./compactPlayer";

// Exercise the shipped mock bundle, with the view shell enabled by load().
test.use({ baseURL: `http://localhost:${Number(process.env.E2E_PORT || 1420) + 1}`,
  viewport: { width: 1600, height: 1000 }, deviceScaleFactor: 2 });

async function totalSeconds(page: import("@playwright/test").Page) {
  const text = await player(page).getByTestId("compact-player-position").innerText();
  const [, m, s] = /\/ (\d+):(\d\d)/.exec(text)!;
  return Number(m) * 60 + Number(s);
}

for (const playing of [false, true]) {
  test(`jump beyond the end ${playing ? "playing" : "paused"} stops both waveform views and Play restarts`, async ({ page }) => {
    await load(page);
    const title = await player(page).getByTestId("compact-player-title").innerText();
    const total = await totalSeconds(page);
    await expect(player(page).getByRole("button", { name: "Hide detail waveform" })).toHaveAttribute("aria-expanded", "true");
    await expect(page.getByTestId("large-player-detail")).toBeVisible();
    await seekTo(page, (total - 2) / total);
    if (playing) await playButton(page).click();
    await size(page, 32).click();
    await jumpForward(page).click();
    await expectHeadAt(page, total);
    await expect(playButton(page)).toBeVisible();
    await expect(overview(page)).toHaveAttribute("aria-valuenow", String(total));
    const detail = page.getByTestId("large-player-detail");
    await expect(detail).toBeVisible();
    // The drawer is still interactive at the end: seeking backwards moves
    // the same clock without starting the stopped deck.
    await page.waitForTimeout(600);
    expect((await engine(page)).a).toBe(total);
    await expect(player(page).getByTestId("compact-player-title")).toHaveText(title);
    if (process.env.DECK_SCREENSHOTS) {
      await page.screenshot({ path: `${process.env.DECK_SCREENSHOTS}/end-${playing ? "playing" : "paused"}.png` });
    }
    const box = (await detail.boundingBox())!;
    await detail.click({ position: { x: box.width * 0.25, y: 60 } });
    await expect.poll(async () => (await engine(page)).a).toBeLessThan(total - 0.5);
    await expect(playButton(page)).toBeVisible();
    // Landing at the exact right edge of the overview is safe too.
    const overviewBox = (await overview(page).boundingBox())!;
    await page.mouse.move(overviewBox.x + overviewBox.width * 0.9, overviewBox.y + 12);
    await page.mouse.down();
    await page.mouse.move(overviewBox.x + overviewBox.width + 20, overviewBox.y + 12);
    await page.mouse.up();
    await expectHeadAt(page, total);
    await playButton(page).click();
    await expect(pauseButton(page)).toBeVisible();
    await expect.poll(async () => (await engine(page)).a).toBeLessThan(2);
    await expect.poll(() => elapsedSeconds(page)).toBeLessThan(2);
    if (process.env.DECK_SCREENSHOTS) {
      await page.screenshot({ path: `${process.env.DECK_SCREENSHOTS}/restarted-${playing ? "playing" : "paused"}.png` });
    }
  });
}

test("natural track end in the view shell stops instead of repeating or loading the next row", async ({ page }) => {
  await load(page);
  const title = await player(page).getByTestId("compact-player-title").innerText();
  const total = await totalSeconds(page);
  await seekTo(page, (total - 0.4) / total);
  await playButton(page).click();
  await expect(playButton(page)).toBeVisible({ timeout: 5000 });
  await expectHeadAt(page, total);
  await page.waitForTimeout(500);
  await expect(player(page).getByTestId("compact-player-title")).toHaveText(title);
  expect((await engine(page)).a).toBe(total);
});
