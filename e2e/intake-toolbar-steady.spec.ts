/**
 * The large player's control row keeps its height while a track is worked on:
 * marking the grid checked, unlocking it, and the moment a track is loading
 * never wrap the grid's tools onto a second line, which would move the Stems
 * row, the queue and the tag panel under the pointer.
 */
import { expect, test, type Page } from "@playwright/test";

import { player, seedShell } from "./compactPlayer";

// Use the built mock on Playwright's preview server.
test.use({ baseURL: `http://localhost:${(Number(process.env.E2E_PORT) || 1420) + 1}` });

const gridGroup = (page: Page) => player(page).getByRole("group", { name: "Beat grid" });
const checked = (page: Page) => gridGroup(page).getByTestId("grid-checked");
const queue = (page: Page) => page.getByRole("listbox", { name: "Intake queue" });

async function openTrack(page: Page, width: number): Promise<void> {
  await page.setViewportSize({ width, height: 1000 });
  await seedShell(page);
  await page.goto("/?writable=1");
  await expect(page.getByTestId("shell")).toBeVisible({ timeout: 20_000 });
  await page.getByRole("tablist", { name: "Views" }).getByRole("tab", { name: "Intake" }).click();
  await queue(page).getByRole("option").first().click();
  await expect(checked(page)).toBeEnabled();
}

const boxes = async (page: Page) => ({
  row: await page.getByTestId("intake-cue-row").boundingBox(),
  button: await checked(page).boundingBox(),
  panel: await page.getByRole("region", { name: "Track" }).boundingBox(),
});

// Where the pads and the grid share a line, up to a wide window.
for (const width of [1280, 1440, 1600, 1920]) {
  test(`marking the grid checked and unlocking it move nothing at ${width}px`, async ({ page }) => {
    await openTrack(page, width);
    const before = await boxes(page);
    await checked(page).click();
    await expect(checked(page)).toHaveAttribute("aria-pressed", "true");
    await expect(checked(page)).toHaveText("✓ Checked · Unlock");
    expect(await boxes(page)).toEqual(before);
    await checked(page).click();
    await expect(checked(page)).toHaveAttribute("aria-pressed", "false");
    await expect(checked(page)).toHaveText("Mark grid checked");
    expect(await boxes(page)).toEqual(before);
  });
}

test("reading the next track's grid keeps the row as it was, and the tooltips say why the tools are off", async ({ page }) => {
  await openTrack(page, 1440);
  const before = await boxes(page);
  const call = (name: string) => page.evaluate((hook) => (window as unknown as Record<string, () => void>)[hook]!(), name);
  await call("__holdGridReads");
  await queue(page).getByRole("option").nth(1).click();
  await expect(gridGroup(page).getByRole("button", { name: "Double grid BPM" })).toHaveAttribute("title", /^Reading this track/);
  expect(await boxes(page)).toEqual(before);
  await call("__releaseGridReads");
  await expect(checked(page)).toBeEnabled();
  expect(await boxes(page)).toEqual(before);
});
