import { expect, test, type Page } from "@playwright/test";
import { mkdir } from "node:fs/promises";
import path from "node:path";

test.use({ deviceScaleFactor: 2 });

async function open(page: Page, query = "", skin = "graphite") {
  await page.addInitScript(skin => localStorage.setItem("rbl.preferences", JSON.stringify({ advanced: { protectLibrary: true }, view: { viewShell: true, skin } })), skin);
  // Exercise the built mock bundle, including its on-demand view chunk.
  const port = Number(process.env.E2E_PORT || 1420) + 1;
  await page.goto(`http://localhost:${port}/?setPlanFixture=1&${query}`);
  if ((page.viewportSize()?.width ?? 1600) <= 800) await page.getByRole("button", { name: /^Open the tree:/ }).click();
  await page.getByRole("treeitem", { name: query.includes("Error") ? "Set plans unavailable" : query.includes("Empty") ? "No Set plans yet" : "Friday · slow burn" }).click();
}
const view = (page: Page) => page.getByTestId("set-plan-view");
const rows = (page: Page) => view(page).locator("[data-plan-row]");
test("journey selects the ordered row, rows select blocks, and a row plays in the strip", async ({ page }) => {
  await open(page);
  await expect(rows(page)).toHaveCount(12);
  await view(page).getByRole("button", { name: "Journey 7: Cold Start" }).click();
  await expect(rows(page).nth(6)).toHaveAttribute("aria-current", "true");
  await rows(page).nth(1).click();
  await expect(view(page).getByRole("button", { name: "Journey 2: Fernlight" })).toHaveAttribute("aria-pressed", "true");
  await rows(page).nth(1).press("Enter");
  await expect(page.getByTestId("compact-player-title")).toContainText("Fernlight");
  await expect(page.getByRole("region", { name: "Preview player" }).getByRole("button", { name: "Pause", exact: true })).toBeVisible();
  await expect(view(page)).toContainText("dashed placeholder");
  await expect(view(page)).toContainText("wreckordbox intensity measure");
  await expect(view(page)).toContainText("Mix out 4:");
});
test("keyboard and drag reorder update violations and moved count; drafts survive view switches", async ({ page }) => {
  await open(page);
  const status = view(page).getByRole("status");
  await expect(status).toContainText("0 tracks moved");
  await rows(page).nth(6).click();
  await rows(page).nth(6).press("Alt+ArrowUp");
  await expect(rows(page).nth(5)).toContainText("Cold Start");
  await expect(status).toContainText("2 tracks moved · What-if · not saved");
  await expect(view(page).locator("[data-broken]")).not.toHaveCount(0);
  await page.getByRole("tab", { name: "Intake", exact: false }).click();
  await page.getByRole("tab", { name: "Library", exact: true }).click();
  await expect(status).toContainText("2 tracks moved");
  await view(page).getByRole("button", { name: "Reset order" }).click();
  await rows(page).nth(0).dragTo(rows(page).nth(2));
  await expect(rows(page).nth(2)).toContainText("Low Sun");
  await expect(status).toContainText("3 tracks moved");
  await view(page).getByRole("button", { name: "Reset order" }).click();
  await expect(rows(page).nth(0)).toContainText("Low Sun");
  await expect(status).toContainText("0 tracks moved");
});
test("swap exchanges positions or replaces from the Recipe pool", async ({ page }) => {
  await open(page);
  await rows(page).nth(0).click();
  await view(page).getByRole("button", { name: "Swap track…" }).click();
  await page.getByRole("region", { name: "Swap track", exact: true }).getByRole("button", { name: /Fernlight/ }).click();
  await expect(rows(page).nth(0)).toContainText("Fernlight");
  await view(page).getByRole("button", { name: "Swap track…" }).click();
  await page.getByRole("region", { name: "Swap track", exact: true }).getByRole("button", { name: /Tidal Memory/ }).click();
  await expect(rows(page)).toHaveCount(12);
  await expect(rows(page).nth(1)).toContainText("Tidal Memory");
  await expect(view(page).getByRole("status")).toContainText("not saved");
});
test("empty and unavailable Set plans say what happened", async ({ page }) => {
  await open(page, "setPlanEmpty=1");
  await expect(page.getByRole("tabpanel")).toContainText("Build a Set plan from a Recipe");
  await open(page, "setPlanError=1");
  await expect(page.getByRole("tabpanel")).toContainText("service unavailable");
});
for (const skin of ["graphite", "vinyl"]) for (const width of [1600, 436]) test(`${skin} at ${width}: journey, transitions and controls fit`, async ({ page }) => {
  await page.setViewportSize({ width, height: 1000 });
  await open(page, "", skin);
  await expect(rows(page)).toHaveCount(12);
  await view(page).getByRole("button", { name: "Journey 7: Cold Start" }).click();
  await view(page).getByRole("button", { name: "Move selected track up" }).click();
  await expect(view(page).getByRole("status")).toContainText("not saved");
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  for (const button of await view(page).locator('button').all()) {
    if (!await button.isVisible() || await button.getAttribute("aria-label")?.then(n => n?.startsWith("Journey"))) continue;
    const box = await button.boundingBox();
    if (box) expect(box.x + box.width).toBeLessThanOrEqual(width + 1);
  }
  await view(page).getByRole("button", { name: "Play Cold Start", exact: true }).click();
  await expect(page.getByTestId("compact-player-title")).toContainText("Cold Start");
  if (process.env.SET_PLAN_SHOTS) {
    await mkdir(process.env.SET_PLAN_SHOTS, { recursive: true });
    await page.screenshot({ path: path.join(process.env.SET_PLAN_SHOTS, `${skin}-${width}.png`) });
  }
});

test("the command palette offers local Set plan edits even with Library Protection on", async ({ page }) => {
  await open(page);
  await rows(page).nth(4).click();
  await rows(page).nth(4).press("Alt+ArrowUp");
  await page.getByRole("button", { name: "Command palette", exact: true }).click();
  const palette = page.getByRole("dialog", { name: "Command palette" });
  await palette.getByRole("combobox", { name: "Search actions" }).fill("Set plan: reset");
  await palette.getByRole("option", { name: /Set plan: reset what-if order/ }).click();
  await expect(view(page).getByRole("status")).toContainText("0 tracks moved");
  await page.getByRole("tab", { name: "Review", exact: false }).click();
  await page.getByRole("button", { name: "Command palette", exact: true }).click();
  await palette.getByRole("combobox", { name: "Search actions" }).fill("Set plan: swap");
  await expect(palette.getByRole("option", { name: /Set plan: swap selected track/ })).toHaveAttribute("aria-disabled", "true");
});
test("an Intensity not yet checked against the audio is shown as it is, quietly, until it is", async ({ page }) => {
  await page.setViewportSize({ width: 1600, height: 1000 });
  await open(page, "setPlanUnchecked=1");
  // The plan is there at once, every curve drawn; four tracks are still to be compared.
  await expect(rows(page)).toHaveCount(12);
  const header = view(page).locator("header");
  await expect(header).toContainText("4 not checked against the audio yet");
  await expect(rows(page).nth(1)).toContainText("…");
  if (process.env.SET_PLAN_SHOTS) {
    await mkdir(process.env.SET_PLAN_SHOTS, { recursive: true });
    await page.screenshot({ path: path.join(process.env.SET_PLAN_SHOTS, "unchecked.png") });
  }
  // The view asks again by itself; when the service has read the files, the note goes.
  await expect(header).not.toContainText("not checked against the audio", { timeout: 15_000 });
  await expect(rows(page).nth(1)).not.toContainText("…");
  if (process.env.SET_PLAN_SHOTS) await page.screenshot({ path: path.join(process.env.SET_PLAN_SHOTS, "checked.png") });
});
