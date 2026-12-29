import { expect, test, type Page } from "@playwright/test";
import { seedShell } from "./compactPlayer";

test.setTimeout(90_000);
if (process.env.E2E_STATIC) test.use({ baseURL: `http://localhost:${(Number(process.env.E2E_PORT) || 1420) + 1}`, deviceScaleFactor: 2 });

async function open(page: Page, query = "?noCleanColour&noProblemColour") {
  await page.setViewportSize({ width: 1600, height: 1000 });
  await seedShell(page);
  await page.goto(`/${query}`);
  await page.getByRole("tab", { name: /^Intake/ }).click();
  await page.getByRole("listbox", { name: "Intake queue" }).getByRole("option").first().click();
  await expect(page.getByTestId("intake-tags")).toBeVisible();
}

test("choose existing labels, mark done and Problem, and share their queues", async ({ page }) => {
  await open(page);
  const settings = page.getByTestId("intake-colour-settings");
  await expect(settings).toContainText("their names stay the same");
  await page.getByRole("button", { name: "Mark done and next", exact: true }).click();
  await expect(settings.getByLabel("Done colour", { exact: true })).toBeFocused();
  if (process.env.SHOTS_DIR) await page.screenshot({ path: `${process.env.SHOTS_DIR}/intake-choose-colours.png` });
  await settings.getByLabel("Done colour", { exact: true }).selectOption("4");
  await expect(settings.getByLabel("Done colour", { exact: true })).toHaveValue("4");
  await settings.getByLabel("Problem colour", { exact: true }).selectOption("8");
  await expect(settings).toHaveCount(0);
  const queue = page.getByRole("listbox", { name: "Intake queue" });
  const first = await queue.getByRole("option").first().getAttribute("data-track");
  await page.getByRole("button", { name: "Mark done and next", exact: true }).click();
  await expect(queue.locator(`[data-track="${first}"]`)).toHaveCount(0);
  const second = await queue.getByRole("option").first().getAttribute("data-track");
  await page.getByRole("button", { name: "Mark Problem", exact: true }).click();
  await expect(queue.locator(`[data-track="${second}"]`)).toHaveCount(0);
  const colours = await page.evaluate(([a, b]) => {
    const read = (window as unknown as { __prepColourOf: (id: string) => number }).__prepColourOf;
    return [read(a!), read(b!)];
  }, [first, second]);
  expect(colours).toEqual([4, 8]);
  await page.getByRole("treeitem", { name: /^Problems/ }).click();
  await expect(page.getByRole("listbox", { name: "Problems queue" }).locator(`[data-track="${second}"]`)).toBeVisible();
});

test("native tags without a schema give one truthful status and refresh needs", async ({ page }) => {
  await open(page, "");
  const tags = page.getByTestId("intake-tags");
  for (const group of await tags.getByRole("group").all()) {
    const off = group.locator('button[data-tag][aria-pressed="false"]').first();
    if (await off.count()) await off.click();
  }
  // No Tag schema is the ordinary case: the save is said plainly, with no schema or file words.
  await expect(page.getByTestId("status-line").getByText("Tags saved.", { exact: true })).toHaveCount(1);
  await expect(page.getByText(/Tag schema|separate record/)).toHaveCount(0);
  await expect(page.getByTestId("intake-tags-failed")).toHaveCount(0);
  await expect(page.getByTestId("intake-tag-failures")).toHaveCount(0);
  await expect(page.getByTestId("intake-panel-needs")).not.toContainText(/tags|Situation|Components|everything/);
  if (process.env.SHOTS_DIR) await page.screenshot({ path: `${process.env.SHOTS_DIR}/intake-tag-save.png` });
  await page.getByRole("button", { name: "Skip", exact: true }).click();
  await expect(page.getByTestId("intake-tag-failures")).toHaveCount(0);
});

test("completion controls stay in view above long scrolling tag columns", async ({ page }) => {
  await open(page, "?tagSchema=longColumns");
  const actions = page.getByTestId("intake-actions");
  for (const name of ["Mark done and next", "Mark Problem", "Skip"]) await expect(actions.getByRole("button", { name, exact: true })).toBeInViewport();
  const before = await actions.boundingBox();
  await page.getByTestId("intake-tags").evaluate((tags) => { const scroll = tags.parentElement!; scroll.scrollTop = scroll.scrollHeight; });
  expect((await actions.boundingBox())!.y).toBe(before!.y);
  for (const name of ["Mark done and next", "Mark Problem", "Skip"]) await expect(actions.getByRole("button", { name, exact: true })).toBeInViewport();
  if (process.env.SHOTS_DIR) await page.screenshot({ path: `${process.env.SHOTS_DIR}/intake-sticky-footer.png` });
});

test("Preferences offers the same shared colour choices", async ({ page }) => {
  await open(page);
  await page.getByRole("button", { name: "Command palette", exact: true }).click();
  await page.getByLabel("Search actions").fill("Preferences");
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("dialog", { name: "Preferences" });
  await dialog.getByRole("tab", { name: "Advanced", exact: true }).click();
  await dialog.getByRole("tab", { name: "Browse", exact: true }).click();
  const settings = dialog.getByTestId("intake-colour-settings");
  await settings.getByLabel("Done colour", { exact: true }).selectOption("6");
  await expect(settings.getByLabel("Done colour", { exact: true })).toHaveValue("6");
  await settings.getByLabel("Problem colour", { exact: true }).selectOption("8");
  await expect(settings.getByLabel("Problem colour", { exact: true })).toHaveValue("8");
  if (process.env.SHOTS_DIR) await page.screenshot({ path: `${process.env.SHOTS_DIR}/preferences-intake.png` });
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("intake-colour-settings")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Mark done and next", exact: true })).toHaveAttribute("title", "Aqua (Aqua)");
});
