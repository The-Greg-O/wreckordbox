/**
 * Split in the Library's track menu: a track's Stems are separated without
 * going through Intake. The split is the shell's, so the status line shows
 * it; current Stems are replaced only after the DJ confirms; a computer
 * without the separation engine says so in the greyed entry. The mock's
 * separation is fake (`src/ipc/mock-stems.ts`).
 */
import { expect, test, type Page } from "@playwright/test";

import { FOURTH_ROW_ID, open, titles } from "./compactPlayer";

// Use the built mock on Playwright's preview server.
test.use({ baseURL: `http://localhost:${(Number(process.env.E2E_PORT) || 1420) + 1}` });

const entry = (page: Page, name: string | RegExp) =>
  page.getByRole("menu", { name: "Track" }).getByRole("menuitem", { name, exact: typeof name === "string" });
const runs = (page: Page) => page.evaluate((id) => (window as unknown as { __stemsRuns: (id: string) => number }).__stemsRuns(id), FOURTH_ROW_ID);
const openMenu = (page: Page) => titles(page).nth(3).click({ button: "right" });

test("splits a track from its menu, says it is being split, and then offers to split again", async ({ page }) => {
  await open(page, "?stemsDelay=1500");
  const title = await titles(page).nth(3).innerText();
  await openMenu(page);
  await entry(page, "Split into Stems").click();
  await expect(page.getByTestId("status-stems-running")).toContainText(title);
  await openMenu(page);
  await expect(entry(page, "Split into Stems (splitting now)")).toBeDisabled();
  // The menu left open follows the split to its end.
  await expect(entry(page, "Split into Stems again…")).toBeEnabled({ timeout: 10_000 });
  expect(await runs(page)).toBe(1);
});

test("without the separation engine the entry is greyed and says why", async ({ page }) => {
  await open(page, "?stemsEngine=missing");
  await openMenu(page);
  await expect(entry(page, "Split into Stems (separation engine not installed)")).toBeDisabled();
});

test("over several tracks the entry asks for one", async ({ page }) => {
  await open(page);
  await titles(page).nth(2).click();
  await titles(page).nth(3).click({ modifiers: ["Shift"] });
  await openMenu(page);
  await expect(entry(page, "Split into Stems (one track at a time)")).toBeDisabled();
});
