/**
 * The Stick view never shows another Stick in place of the one the DJ chose
 * (wbx-u4v): Eject and Load act on the Stick shown, so a Stick that drops
 * out of the list, or is mounted but does not answer, must not be swapped
 * for its neighbour without a word.
 *
 * Mock hooks: `src/ipc/mock-stick-load.ts` (`__silenceStick`) and
 * `__unmountDevice`.
 */
import { expect, test, type Page } from "@playwright/test";

import { open } from "./compactPlayer";

const tab = (page: Page, name: string) => page.getByRole("tablist", { name: "Views" }).getByRole("tab", { name });
const view = (page: Page) => page.getByTestId("stick-view");
const others = (page: Page) => view(page).getByRole("group", { name: "Mounted Sticks" });

const DJ = "/Volumes/DJ STICK";
const TEST = "/Volumes/TEST";

async function showTest(page: Page): Promise<void> {
  await open(page);
  await tab(page, "Stick").click();
  await others(page).getByRole("button", { name: "TEST" }).click();
  await expect(view(page).getByTestId("stick-name")).toHaveText("TEST");
}

const readAgain = (page: Page) => page.evaluate(() => {
  window.dispatchEvent(new Event("focus"));
  window.dispatchEvent(new Event("rbl:stick-protection"));
});

test("a chosen Stick that is no longer listed is said to be gone; the other Stick is not shown in its place", async ({ page }) => {
  await showTest(page);
  await page.evaluate((path) => {
    (window as unknown as { __unmountDevice: (path: string) => void }).__unmountDevice(path);
  }, TEST);
  await readAgain(page);

  await expect(view(page).getByTestId("stick-none")).toContainText("TEST is not mounted");
  // Nothing of DJ STICK is under the DJ's hands: no name, no eject, no load.
  await expect(view(page).getByTestId("stick-name")).toHaveCount(0);
  await expect(view(page).getByTestId("stick-eject")).toHaveCount(0);
  await expect(view(page).getByTestId("stick-load")).toHaveCount(0);
  await expect(view(page)).not.toHaveAttribute("data-stick", DJ);

  // The other Stick is the DJ's to choose.
  await others(page).getByRole("button", { name: "DJ STICK" }).click();
  await expect(view(page).getByTestId("stick-name")).toHaveText("DJ STICK");
});

test("a Stick that is mounted but not answering stays shown as itself, marked, and can be ejected", async ({ page }) => {
  await showTest(page);
  await page.evaluate((path) => {
    (window as unknown as { __silenceStick: (path: string, on: boolean) => void }).__silenceStick(path, true);
  }, TEST);
  await readAgain(page);

  await expect(view(page).getByTestId("stick-not-answering")).toHaveText("Not answering");
  await expect(view(page).getByTestId("stick-name")).toHaveText("TEST");
  await expect(view(page)).toHaveAttribute("data-stick", TEST);
  await expect(view(page).getByRole("status")).toContainText("TEST is plugged in but is not answering");
  // Nothing is planned for it, and the eject offered is its own.
  await expect(view(page).getByTestId("stick-load")).toHaveCount(0);
  await expect(view(page).getByTestId("stick-eject")).toHaveText("Eject TEST");

  // It answers again: the view is the Stick's own, as before.
  await page.evaluate((path) => {
    (window as unknown as { __silenceStick: (path: string, on: boolean) => void }).__silenceStick(path, false);
  }, TEST);
  await view(page).getByRole("button", { name: "Try again" }).click();
  await expect(view(page).getByTestId("stick-not-answering")).toHaveCount(0);
  await expect(view(page).getByTestId("stick-protection")).toBeVisible();
  await expect(view(page).getByTestId("stick-name")).toHaveText("TEST");
});
