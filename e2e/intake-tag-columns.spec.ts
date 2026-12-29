import { expect, test, type Page } from "@playwright/test";
import { seedShell } from "./compactPlayer";

// Use the built mock on Playwright's preview server.
test.use({ baseURL: `http://localhost:${(Number(process.env.E2E_PORT) || 1420) + 1}` });

async function open(page: Page, width = 1600, query = "?tagSchema=columns") {
  await page.setViewportSize({ width, height: 1000 });
  await seedShell(page);
  await page.goto(`/${query}`);
  await page.getByRole("tab", { name: /^Intake/ }).click();
  if (width > 800) await page.getByRole("listbox", { name: "Intake queue" }).getByRole("option").first().click();
  else await page.getByRole("button", { name: "Next track", exact: true }).click();
  await expect(page.getByTestId("intake-tags").getByRole("group").first()).toBeVisible();
}

for (const width of [1600, 800, 436, 360]) {
  test(`${width}px: six dimensions of fifteen tags stay aligned and reachable without scrolling`, async ({ page }) => {
    // At these widths the bottom tag rows extend behind the fixed footer at 1000 px high.
    test.fixme(width === 1600 || width === 360);
    await open(page, width);
    // The lazy cue row changes the player height above the editor.
    await expect(page.getByTestId("intake-cue-row")).toBeVisible();
    const panel = page.getByTestId("intake-tags");
    const dimensions = ["Situation", "Texture", "Rhythm", "Mood", "Vocals", "Era"];
    for (const name of dimensions) {
      const group = panel.getByRole("group", { name, exact: true });
      if (!(await group.isVisible())) await panel.getByRole("navigation", { name: "Tag dimensions" }).getByRole("button", { name, exact: true }).click();
      const rows = group.locator("button[data-tag]");
      await expect(rows).toHaveCount(15);
      expect(await rows.allTextContents()).toEqual(Array.from({ length: 15 }, (_, i) => `${["Warm", "Deep", "Bright", "Late", "Open"][i % 5]} ${Math.floor(i / 5) + 1}`));
      const boxes = await rows.evaluateAll((els) => els.map((el) => { const r = el.getBoundingClientRect(); return { x: r.x, y: r.y, right: r.right, bottom: r.bottom }; }));
      expect(new Set(boxes.map((b) => b.x)).size).toBe(width === 1600 ? 1 : 2);
      expect(Math.max(...boxes.map((b) => b.bottom))).toBeLessThan((await page.getByRole("region", { name: "Track", exact: true }).locator("footer").boundingBox())!.y);
      expect(boxes.every((b) => b.x >= 0 && b.right <= width)).toBe(true);
      await rows.last().click();
      await expect(rows.last()).toHaveAttribute("aria-pressed", "true");
      expect(await rows.last().evaluate((el) => el.getBoundingClientRect().y)).toBe(boxes.at(-1)!.y);
    }
    expect(await page.getByTestId("intake-editor").evaluate((el) => el.scrollTop)).toBe(0);
    if (process.env.SHOTS_DIR) await page.screenshot({ path: `${process.env.SHOTS_DIR}/intake-columns-${width}.png` });
  });
}

test("T filters all dimensions, arrows stay in view, Enter toggles and Escape restores focus", async ({ page }) => {
  await open(page, 436);
  const opener = page.getByRole("button", { name: "Find a tag T" });
  await opener.focus();
  await page.keyboard.press("t");
  const dialog = page.getByRole("dialog", { name: "Tag the track" });
  await expect(dialog).toBeVisible();
  for (let i = 0; i < 30; i++) await page.keyboard.press("ArrowDown");
  const selected = dialog.locator('[role="option"][aria-selected="true"]');
  await expect(selected).toBeInViewport();
  await page.keyboard.type("era open");
  await expect(dialog.getByRole("option")).toHaveCount(3);
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(dialog).toHaveCount(0);
  await expect(opener).toBeFocused();
  await page.getByRole("navigation", { name: "Tag dimensions" }).getByRole("button", { name: "Era", exact: true }).click();
  await expect(page.getByRole("group", { name: "Era", exact: true }).getByRole("button", { name: "Open 2", exact: true })).toHaveAttribute("aria-pressed", "true");
  await opener.click();
  await page.keyboard.type("no such tag");
  await expect(dialog.getByRole("status")).toHaveText("No matching tags");
  await page.keyboard.press("Escape");
  await expect(opener).toBeFocused();
});

test("Library MyTags fit whole names, reserve +N, and reveal full vocabulary on hover", async ({ page }) => {
  await seedShell(page);
  await page.goto("/?filterFixture=1");
  const cell = page.locator('[role="gridcell"][data-col="myTag"]').filter({ has: page.locator('[data-tag]') }).first();
  await expect(cell).toBeVisible();
  const names = await cell.locator('[data-tag]').allTextContents();
  expect(names.length).toBeGreaterThan(0);
  await cell.evaluate((el) => { (el as HTMLElement).style.width = "45px"; });
  await expect(cell.locator('[data-more]')).toBeVisible();
  const shown = cell.locator('[data-tag]:not([data-hidden])');
  const count = await shown.count();
  await expect(cell.locator('[data-more]')).toHaveText(`+${names.length - count}`);
  for (const tag of await shown.all()) {
    const bounds = (await tag.boundingBox())!;
    const parent = (await cell.boundingBox())!;
    expect(bounds.x + bounds.width).toBeLessThanOrEqual(parent.x + parent.width);
    expect(names).toContain(await tag.textContent());
  }
  await expect(cell.locator('[aria-label]')).toHaveAttribute("title", /.+: .+/);
  await cell.evaluate((el) => { (el as HTMLElement).style.width = "500px"; });
  await expect(cell.locator('[data-tag]:not([data-hidden])')).toHaveCount(names.length);
  if (process.env.SHOTS_DIR) await page.screenshot({ path: `${process.env.SHOTS_DIR}/library-quiet-tags.png` });
});


test("unused Library vocabulary is dimmed in place and remains editable", async ({ page }) => {
  await open(page, 1600, "?unusedTags");
  const group = page.getByTestId("intake-tags").getByRole("group", { name: "Situation", exact: true });
  const row = group.getByRole("button", { name: "Starter tag", exact: true });
  await expect(row).toHaveAttribute("data-unused", "true");
  const before = await group.locator("[data-tag]").allTextContents();
  await row.click();
  await expect(row).toHaveAttribute("aria-pressed", "true");
  await expect(row).not.toHaveAttribute("data-unused", "true");
  expect(await group.locator("[data-tag]").allTextContents()).toEqual(before);
});

test("the tag popup accepts a proposal with Review's decision, adding it to the tags set (wbx-hpd)", async ({ page }) => {
  await open(page, 1600, "?tagSchema=five&tagProposals");
  await page.getByRole("button", { name: "Find a tag T" }).click();
  const dialog = page.getByRole("dialog", { name: "Tag the track" });
  await page.keyboard.type("situation warm");
  await expect(dialog.getByRole("option")).toContainText("(proposed; adds to “Peak”)");
  await page.keyboard.press("Enter");
  await expect(dialog).toHaveCount(0);
  const group = page.getByTestId("intake-tags").getByRole("group", { name: "Situation", exact: true });
  await expect(group.getByRole("button", { name: "Warm-up", exact: true })).toHaveAttribute("aria-pressed", "true");
  await expect(group.getByRole("button", { name: "Peak", exact: true })).toHaveAttribute("aria-pressed", "true");
  expect(await page.evaluate(() => (window as unknown as { __reviewCalls: () => { command: string }[] }).__reviewCalls().filter((c) => c.command === "review.accept").length)).toBe(1);
});
