import { expect, test, type Page } from "@playwright/test";
import { mkdir } from "node:fs/promises";

const grid = (page: Page) => page.getByRole("tabpanel").getByRole("grid");
const bar = (page: Page) => page.getByRole("search", { name: "Track Filter" });
async function open(page: Page, query = "filterFixture=1", skin = "graphite") {
  await page.setViewportSize({ width: 1600, height: 1000 });
  await page.addInitScript(skin => {
    if (localStorage.getItem("morning-initialized")) return;
    localStorage.setItem("morning-initialized", "1");
    localStorage.setItem("rbl.preferences", JSON.stringify({ view: { viewShell: true, skin, uiScale: 2 } }));
    // A session from the old layout must not open the new shell's panel.
    localStorage.setItem("rbl.session", JSON.stringify({ infoOpen: true }));
  }, skin);
  await page.goto(`http://localhost:${Number(process.env.E2E_PORT || 1420) + 1}/?${query}`);
}
async function library(page: Page) {
  await page.getByTestId("shell-tree").getByRole("treeitem", { name: /^All Tracks/ }).click();
  await expect(grid(page).locator('[role="row"][aria-selected]').first()).toBeVisible();
}
async function shot(page: Page, name: string) {
  if (!process.env.MORNING_POLISH_SHOTS) return;
  await mkdir(process.env.MORNING_POLISH_SHOTS, { recursive: true });
  await page.screenshot({ path: `${process.env.MORNING_POLISH_SHOTS}/${name}.png` });
}
test("information starts closed, remembers explicit opens and closes, and returns list width", async ({ page }) => {
  await open(page); await library(page);
  const info = page.getByRole("complementary", { name: "Track information", exact: true });
  await expect(info).toHaveCount(0);
  const width = (await grid(page).boundingBox())!.width;
  await grid(page).locator('[role="row"][aria-selected]').first().click({ button: "right" });
  await page.getByRole("menuitem", { name: "Show information", exact: true }).click();
  await expect(info).toBeVisible();
  expect((await grid(page).boundingBox())!.width).toBeLessThan(width - 150);
  await page.reload(); await library(page);
  await expect(info).toBeVisible();
  await page.getByRole("button", { name: "Close track information" }).click();
  await expect(info).toHaveCount(0);
  expect((await grid(page).boundingBox())!.width).toBeCloseTo(width, 0);
  await page.reload(); await library(page);
  await expect(info).toHaveCount(0);
  await page.getByRole("button", { name: "Command palette", exact: true }).click();
  const palette = page.getByRole("dialog", { name: "Command palette" });
  await palette.getByRole("combobox", { name: "Search actions" }).fill("Information Window");
  await palette.getByRole("option", { name: /Information Window/ }).click();
  await expect(info).toBeVisible();
});
test("filter actions share a line when they fit and leave no blank summary band when wrapped", async ({ page }) => {
  await open(page); await library(page);
  const text = bar(page).getByRole("textbox", { name: "Filter text" });
  const count = bar(page).getByRole("status");
  await expect(count).toHaveText("30 tracks");
  expect(Math.abs((await text.boundingBox())!.y - (await count.boundingBox())!.y)).toBeLessThan(5);
  const checkBottom = async () => {
    const filter = (await bar(page).boundingBox())!;
    const actions = (await bar(page).getByRole("button", { name: "Clear filter" }).boundingBox())!;
    expect(filter.y + filter.height - actions.y - actions.height).toBeLessThan(8);
    const head = (await grid(page).getByRole("columnheader").first().boundingBox())!;
    expect(Math.abs(head.y - filter.y - filter.height)).toBeLessThan(2);
  };
  await checkBottom();
  await page.setViewportSize({ width: 1000, height: 1000 });
  await expect.poll(async () => (await count.boundingBox())!.y - (await bar(page).getByRole("button", { name: "Situation", exact: true }).boundingBox())!.y).toBeGreaterThan(5);
  await checkBottom();
  await shot(page, "library-filter-wrapped");
});
test("comfortable text gets larger and heavier while numeric columns retain their size", async ({ page }) => {
  await open(page); await library(page);
  const row = grid(page).locator('[role="row"][aria-selected]').first();
  const type = () => row.evaluate(el => Object.fromEntries(["title", "artist", "bpm"].map(col => {
    const style = getComputedStyle(el.querySelector(`[data-col="${col}"]`)!);
    return [col, { size: parseFloat(style.fontSize), weight: Number(style.fontWeight) }];
  })));
  const before = await type();
  await page.getByRole("button", { name: "Comfortable", exact: true }).click();
  const after = await type();
  expect(after.title!.size).toBeGreaterThan(before.title!.size);
  expect(after.title!.weight).toBeGreaterThan(before.title!.weight);
  expect(after.artist!.size).toBeGreaterThan(before.artist!.size);
  expect(after.artist!.weight).toBeGreaterThan(before.artist!.weight);
  expect(after.bpm).toEqual(before.bpm);
  await shot(page, "library-comfortable");
});
for (const skin of ["graphite", "vinyl"]) test(`crowded journey: zoom, full selection, resize and restored height in ${skin}`, async ({ page }) => {
  await open(page, "setPlanFixture=1&setPlanCrowded=1", skin);
  const plan = page.getByRole("treeitem", { name: "Friday · slow burn", exact: true });
  await plan.click();
  const view = page.getByTestId("set-plan-view");
  await expect(view.locator("[data-plan-row]")).toHaveCount(29);
  await expect(view).toContainText("20 s average");
  await expect(view).not.toContainText("Mix out —");
  await expect(view).not.toContainText("Mix in —");
  await expect(view.getByRole("img", { name: /^Track mean Intensity/ })).toHaveAttribute("aria-label", /scale 0\.\d+ to 0\.\d+/);
  const block = view.getByRole("button", { name: "Journey 15: Low Sun (After Hours Version)", exact: true });
  await block.click();
  await expect(page.getByTestId("journey-selection")).toContainText("15 · Low Sun (After Hours Version)");
  await expect(block).toHaveAttribute("title", /Low Sun \(After Hours Version\)/);
  await shot(page, `${skin}-journey-fit`);
  const scroller = page.getByTestId("journey-scroll");
  expect(await scroller.evaluate(el => el.scrollWidth / el.clientWidth)).toBeCloseTo(1, 1);
  await view.getByRole("button", { name: "2x", exact: true }).click();
  expect(await scroller.evaluate(el => el.scrollWidth / el.clientWidth)).toBeCloseTo(2, 1);
  await view.getByRole("button", { name: "4x", exact: true }).click();
  expect(await scroller.evaluate(el => el.scrollWidth / el.clientWidth)).toBeCloseTo(4, 1);
  await scroller.evaluate(el => { el.scrollLeft = el.clientWidth; });
  expect(await scroller.evaluate(el => el.scrollLeft)).toBeGreaterThan(100);
  const caption = view.getByText("MEAN INTENSITY", { exact: false }).filter({ hasText: "scale" });
  const captionBox = (await caption.boundingBox())!, scrollBox = (await scroller.boundingBox())!;
  expect(captionBox.x).toBeGreaterThanOrEqual(scrollBox.x - 1);
  expect(captionBox.x + captionBox.width).toBeLessThanOrEqual(scrollBox.x + scrollBox.width + 1);
  await shot(page, `${skin}-journey-4x`);
  const resize = view.getByRole("separator", { name: "Journey height" });
  const initial = Number(await resize.getAttribute("aria-valuenow"));
  const handle = (await resize.boundingBox())!;
  await page.mouse.move(handle.x + handle.width / 2, handle.y + handle.height / 2);
  await page.mouse.down(); await page.mouse.move(handle.x + handle.width / 2, handle.y + 50); await page.mouse.up();
  await expect.poll(async () => Number(await resize.getAttribute("aria-valuenow"))).toBeGreaterThan(initial + 30);
  const height = await resize.getAttribute("aria-valuenow");
  await page.reload(); await plan.click();
  await expect(resize).toHaveAttribute("aria-valuenow", height!);
  await resize.press("Home");
  await expect(resize).toHaveAttribute("aria-valuenow", "240");
  await resize.press("ArrowDown");
  await expect(resize).toHaveAttribute("aria-valuenow", "260");
});
