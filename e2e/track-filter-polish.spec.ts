import { expect, test, type Page } from "@playwright/test";

const bar = (page: Page) => page.getByRole("search", { name: "Track Filter" });
const grid = (page: Page) => page.getByRole("tabpanel").getByRole("grid");
async function open(page: Page) {
  await page.addInitScript(() => {
    if (!localStorage.getItem("polish-initialized")) {
      localStorage.setItem("rbl.preferences", JSON.stringify({ view: { viewShell: true }, advanced: { protectLibrary: false } }));
      localStorage.setItem("polish-initialized", "1");
    }
  });
  await page.goto("/?filterFixture=1&writable=1");
  await page.getByTestId("shell-tree").getByRole("treeitem", { name: /^All Tracks/ }).click();
  await expect(grid(page)).toHaveAttribute("aria-rowcount", "30");
}

test("tag dimensions default to Any, combine across dimensions, and keep explicit All", async ({ page }) => {
  await open(page);
  await bar(page).getByRole("button", { name: /^Situation/ }).click();
  const match = bar(page).getByRole("group", { name: "Situation match" });
  await expect(match.getByRole("button", { name: "Any", exact: true })).toHaveAttribute("aria-pressed", "true");
  const tags = bar(page).getByRole("group", { name: "Situation tags" });
  await tags.getByRole("button", { name: "Peak", exact: true }).click();
  await tags.getByRole("button", { name: "Warm-up", exact: true }).click();
  await expect(grid(page)).toHaveAttribute("aria-rowcount", "18");
  await match.getByRole("button", { name: "All", exact: true }).click();
  await expect(grid(page)).toHaveAttribute("aria-rowcount", "3");
  await bar(page).getByRole("button", { name: /^Components/ }).click();
  await bar(page).getByRole("group", { name: "Components tags" }).getByRole("button", { name: "Synth", exact: true }).click();
  await expect(grid(page)).toHaveAttribute("aria-rowcount", "2");
});

test("persistent filter explains hidden playlist rows and blocked reordering", async ({ page }) => {
  await open(page);
  await bar(page).getByRole("textbox", { name: "Filter text" }).fill("no matches here");
  await page.getByTestId("shell-tree").getByRole("group", { name: "Playlists" }).getByRole("treeitem", { name: "Melodic Vox", exact: true }).click();
  await expect(page.getByTestId("filter-impact")).toContainText("18 of 18 hidden by the filter");
  const notice = (await page.getByTestId("filter-impact").boundingBox())!;
  const list = (await grid(page).boundingBox())!;
  expect(Math.abs(list.y - notice.y - notice.height)).toBeLessThan(2);
  expect(list.height).toBeGreaterThan(400);
  await expect(page.getByTestId("filter-impact")).toContainText("Reordering is off while filtered");
  await bar(page).getByRole("textbox", { name: "Filter text" }).fill("Bar");
  await expect(page.getByTestId("filter-impact")).toContainText("0 of 18 hidden by the filter");
  await expect(page.getByTestId("filter-impact")).toContainText("Reordering is off while filtered");
  await page.getByTestId("filter-impact").getByRole("button", { name: "Clear filter" }).click();
  await expect(grid(page)).toHaveAttribute("aria-rowcount", "18");
  await expect(page.getByTestId("filter-impact")).toHaveCount(0);
});

test("Energy chips select a range in either direction and clear without native selects", async ({ page }) => {
  await open(page);
  const energy = bar(page).getByRole("group", { name: "Energy filter", exact: true });
  await energy.getByRole("button", { name: "Energy 4", exact: true }).click();
  await expect(grid(page)).toHaveAttribute("aria-rowcount", "4");
  await energy.getByRole("button", { name: "Energy 2", exact: true }).click();
  await expect(grid(page)).toHaveAttribute("aria-rowcount", "14");
  for (const n of [2, 3, 4]) await expect(energy.getByRole("button", { name: `Energy ${n}`, exact: true })).toHaveAttribute("aria-pressed", "true");
  await energy.getByRole("button", { name: "Any Energy", exact: true }).click();
  await expect(grid(page)).toHaveAttribute("aria-rowcount", "30");
});

test("comfortable rows enlarge sleeves and waveforms, remember the choice, and use spare width", async ({ page }) => {
  await page.setViewportSize({ width: 1600, height: 1000 });
  await open(page);
  const row = grid(page).locator('[role="row"][aria-selected]').first();
  const compact = (await row.boundingBox())!.height;
  const art = row.locator('[data-track-artwork]');
  expect((await art.boundingBox())!.height).toBeCloseTo(compact, 0);
  await page.getByRole("button", { name: "Comfortable", exact: true }).click();
  await expect.poll(async () => (await row.boundingBox())!.height).toBeGreaterThan(compact);
  expect((await art.boundingBox())!.height).toBeCloseTo((await row.boundingBox())!.height, 0);
  const cells = row.getByRole("gridcell");
  const last = (await cells.last().boundingBox())!;
  const list = (await grid(page).boundingBox())!;
  expect(list.x + list.width - last.x - last.width).toBeLessThan(20);
  expect((await row.locator('[data-col="title"]').boundingBox())!.width).toBeGreaterThan(300);
  expect((await row.locator('[data-col="artist"]').boundingBox())!.width).toBeGreaterThan(160);
  await expect(page.getByRole("searchbox", { name: "Search within this track list", exact: true })).toHaveCount(0);
  await page.keyboard.press("ControlOrMeta+f");
  await expect(bar(page).getByRole("textbox", { name: "Filter text" })).toBeFocused();
  await page.reload();
  await expect(page.getByRole("button", { name: "Comfortable", exact: true })).toHaveAttribute("aria-pressed", "true");
});

for (const skin of ["graphite", "midnight", "ember", "ultraviolet", "vinyl", "booth"]) {
  test(`six dimensions have whole stable labels and grouped actions in ${skin}`, async ({ page }) => {
    await page.setViewportSize({ width: 1600, height: 1000 });
    await page.addInitScript((skin) => localStorage.setItem("rbl.preferences", JSON.stringify({
      view: { viewShell: true, uiScale: 2, skin }, advanced: { protectLibrary: false },
    })), skin);
    await page.goto("/?filterFixture=1&filterPolish=1&rowMedia=1");
    await page.getByTestId("shell-tree").getByRole("treeitem", { name: /^All Tracks/ }).click();
    await expect(bar(page).getByRole("status")).toHaveText("30 tracks");
    const names = ["Situation", "Components", "Mood/Emotion", "Sound Elements", "Sub-genre", "Era", "Prep colour", "BPM", "Key", "Key match", "BPM ±6%"];
    const controls = names.map((name) => bar(page).getByRole("button", { name, exact: true }));
    const before = await Promise.all(controls.map((control) => control.boundingBox()));
    for (const control of controls) {
      expect(await control.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    }
    await controls[0]!.click();
    await bar(page).getByRole("group", { name: "Situation tags" }).getByRole("button", { name: "Peak", exact: true }).click();
    await expect(bar(page).getByRole("status")).toHaveText("15 of 30 tracks");
    // Accessible names describe picks; visible labels keep exactly the same footprint.
    const after = await Promise.all(names.map((name) => bar(page).getByRole("button", { name: new RegExp(`^${name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}(?: Peak)?$`) }).boundingBox()));
    expect(after).toEqual(before);
    const actions = await Promise.all([bar(page).getByRole("status"), bar(page).getByRole("button", { name: "Clear filter" }), bar(page).getByRole("button", { name: "Save as intelligent playlist" })].map((c) => c.boundingBox()));
    expect(Math.max(...actions.map((b) => b!.y)) - Math.min(...actions.map((b) => b!.y))).toBeLessThan(4);
    await page.getByRole("button", { name: "Comfortable", exact: true }).click();
    if (process.env.POLISH_SHOTS) await page.screenshot({ path: `${process.env.POLISH_SHOTS}/${skin}-comfortable.png` });
  });
}
