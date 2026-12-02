/**
 * A first start with no Library to show (wbx-m4v): no rekordbox Library on
 * this machine, or the chosen copy of the Library missing. Behind the
 * question the window asks, nothing says it failed to read the Library it
 * does not have: the Track Filter and the status line say quietly that no
 * Library is open, and the real reads start once one is.
 */
import { expect, test, type Page } from "@playwright/test";
import { enableViewShell } from "./helpers";

const rows = '[role="row"] [data-col="title"]';

async function noFalseError(page: Page) {
  const filter = page.getByRole("search", { name: "Track Filter" });
  await expect(filter.getByRole("status")).toHaveText("No Library open");
  // Long enough for every read the bar would have made to have come back.
  await page.waitForTimeout(600);
  const noError = async () => {
    await expect(page.getByText(/could not be read/)).toHaveCount(0);
    await expect(page.getByText(/not finished loading/i)).toHaveCount(0);
    await expect(page.getByText(/unavailable/i)).toHaveCount(0);
  };
  await noError();
  // The tree's Set plans: hidden when empty, not "Set plans unavailable" (the mock
  // refuses every Set plan read with no Library, as the app's service does).
  await expect(page.getByTestId("shell-tree").getByRole("treeitem", { name: /^Set plans/ })).toHaveCount(0);
  await expect(page.getByTestId("shell-status")).toContainText("No Library open");
  await expect(page.getByTestId("shell-status")).not.toContainText("Loading the library");
  // Intake and Review behind the question: the quiet note, not their read
  // failures. The question is modal, so the tab is switched by a script click.
  const views = page.getByRole("tablist", { name: "Views" });
  for (const view of ["Intake", "Review"]) {
    await views.getByRole("tab", { name: new RegExp(`^${view}`) }).dispatchEvent("click");
    await expect(page.getByTestId("shell-empty")).toContainText("No Library is open yet.");
    await page.waitForTimeout(300);
    await noError();
    await expect(page.getByRole("button", { name: "Retry" })).toHaveCount(0);
  }
  await views.getByRole("tab", { name: /^Library/ }).dispatchEvent("click");
}

test("with no rekordbox Library, nothing behind the question says it failed, and creating one reads it", async ({ page }) => {
  await enableViewShell(page);
  await page.goto("/?nolibrary");
  const dialog = page.getByRole("dialog", { name: "No rekordbox Library" });
  await expect(dialog).toBeVisible();
  await noFalseError(page);
  const shots = process.env.WBX_SHOTS;
  if (shots) await page.screenshot({ path: `${shots}/first-start-no-library.png` });

  await dialog.getByRole("button", { name: "Create" }).click();
  await expect(dialog).toBeHidden();
  await expect.poll(async () => page.locator(rows).count(), { timeout: 10_000 }).toBeGreaterThan(0);
  await expect(page.getByRole("search", { name: "Track Filter" }).getByRole("status")).toHaveText(/^\d+ tracks?$/);
  await expect(page.getByText(/could not be read/)).toHaveCount(0);
  await expect(page.getByTestId("shell-status")).not.toContainText("No Library open");
});

test("with the chosen copy missing, nothing behind the question says it failed", async ({ page }) => {
  await enableViewShell(page);
  await page.goto("/?copymissing");
  await expect(page.getByRole("heading", { name: "Your copy of the Library" })).toBeVisible();
  await noFalseError(page);
  const shots = process.env.WBX_SHOTS;
  if (shots) await page.screenshot({ path: `${shots}/copy-missing.png` });
});
