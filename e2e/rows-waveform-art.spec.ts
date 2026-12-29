import { expect, test, type Page } from "@playwright/test";
import { mkdir } from "node:fs/promises";
import { join } from "node:path";

test.setTimeout(90_000);
test.use({ deviceScaleFactor: 2 });
const base = process.env.ROWS_ART_URL ?? `http://127.0.0.1:${(Number(process.env.E2E_PORT) || 1420) + 1}`;
const list = (page: Page) => page.getByTestId("track-scroll");
async function open(page: Page, skin = "graphite", tracks = 20000) {
  page.on("pageerror", (error) => console.error(error.message));
  await page.setViewportSize({ width: 1600, height: 1000 });
  await page.addInitScript((skin) => {
    localStorage.setItem("rbl.preferences", JSON.stringify({ view: { viewShell: true, skin, waveformColor: "theme" } }));
  }, skin);
  await page.goto(`${base}/?rowMedia=1&tracks=${tracks}`);
  await expect(page.getByTestId("shell")).toBeVisible({ timeout: 20_000 });
  await page.getByTestId("shell-tree").getByRole("treeitem", { name: /^All Tracks/ }).click();
  await expect(list(page).locator("[data-track-artwork]").first()).toBeVisible();
}
async function toggle(page: Page, name: string) {
  await list(page).getByRole("columnheader").first().click({ button: "right" });
  await page.getByRole("menu", { name: "Columns" }).getByRole("menuitemcheckbox", { name, exact: true }).click();
  await page.keyboard.press("Escape");
}
for (const skin of ["graphite", "vinyl"]) {
  test(`Library artwork and cue previews, toggled and remembered in ${skin}`, async ({ page }) => {
    await open(page, skin);
    const rows = list(page).locator('[role="row"][aria-selected]');
    const canvas = list(page).locator("canvas[data-preview-wave]");
    await expect(canvas.first()).toBeVisible();
    await expect(list(page).locator('[data-track-artwork] img[data-state="shown"]').first()).toBeVisible();
    expect(await rows.count()).toBeLessThan(90);
    expect((await rows.first().boundingBox())?.height).toBe(24);
    // Real pixels, not merely a mounted canvas: waves and cue markers painted.
    await expect.poll(() => canvas.first().evaluate((node) => {
      const c = node as HTMLCanvasElement;
      return c.getContext("2d")!.getImageData(0, 0, c.width, c.height).data.some((value) => value !== 0);
    })).toBe(true);
    const placeholder = await list(page).locator("[data-art-placeholder] path").first().getAttribute("d");
    const folder = process.env.ROWS_ART_SCREENSHOTS;
    if (folder) {
      await mkdir(folder, { recursive: true });
      await page.screenshot({ path: join(folder, `${skin}-columns-on.png`) });
    }
    await toggle(page, "Artwork");
    await toggle(page, "Preview waveform");
    await expect(canvas).toHaveCount(0);
    await expect(list(page).locator("[data-track-artwork]")).toHaveCount(0);
    if (folder) await page.screenshot({ path: join(folder, `${skin}-columns-off.png`) });
    await page.reload({ waitUntil: "networkidle" });
    await expect(list(page).getByRole("columnheader", { name: /^Title/ })).toBeVisible({ timeout: 20_000 });
    await expect(canvas).toHaveCount(0);
    await toggle(page, "Artwork");
    await expect(list(page).locator("[data-art-placeholder] path").first()).toHaveAttribute("d", placeholder!);
  });
}

test("target and Intake offer independently remembered media columns", async ({ page }) => {
  // The standard mock Library still has multiple pages in both virtual lists.
  await open(page, "graphite", 2000);
  await list(page).locator('[data-col="title"][role="gridcell"]').first().click();
  await page.keyboard.press("ControlOrMeta+Backslash");
  const target = page.getByTestId("target-list");
  await expect(target).toBeVisible();
  const picker = target.getByRole("combobox");
  const value = await picker.locator('option').nth(1).getAttribute("value");
  await picker.selectOption(value);
  await target.getByText("Columns", { exact: true }).click();
  await target.getByRole("menuitemcheckbox", { name: "Artwork" }).click();
  await target.getByRole("menuitemcheckbox", { name: "Preview waveform" }).click();
  await target.getByText("Columns", { exact: true }).click();
  await expect(target.locator("[data-track-artwork]").first()).toBeVisible();
  await expect(target.locator("canvas[data-preview-wave]").first()).toBeVisible();
  expect(await target.locator('[role="row"][data-entry]').count()).toBeLessThan(60);
  await page.getByRole("tab", { name: /^Intake/ }).click();
  const intake = page.getByTestId("intake-view");
  const queue = intake.getByRole("listbox", { name: "Intake queue" });
  await expect(queue.getByRole("option").first()).toBeVisible();
  await expect(queue.locator("[data-track-artwork], canvas[data-preview-wave]")).toHaveCount(0);
  await intake.getByText("Columns", { exact: true }).click();
  await intake.getByRole("menuitemcheckbox", { name: "Artwork" }).click();
  await intake.getByRole("menuitemcheckbox", { name: "Preview waveform" }).click();
  await intake.getByText("Columns", { exact: true }).click();
  await expect(intake.locator("[data-track-artwork]").first()).toBeVisible();
  await expect(intake.locator("canvas[data-preview-wave]").first()).toBeVisible();
  expect(await queue.getByRole("option").count()).toBeLessThan(30);
  await page.reload({ waitUntil: "networkidle" });
  await page.getByRole("tab", { name: /^Intake/ }).click();
  await expect(queue.locator("[data-track-artwork]").first()).toBeVisible();
  await expect(queue.locator("canvas[data-preview-wave]").first()).toBeVisible();
});

test("measure a 20,000-track Library with artwork and waveforms", async ({ page }, info) => {
  await open(page);
  async function frames(scroll: boolean) {
    return page.evaluate(async (scroll) => {
      const el = document.querySelector<HTMLElement>('[data-testid="track-scroll"]')!;
      const probe = window as unknown as { __waveformReads?: number };
      const readsBefore = probe.__waveformReads ?? 0;
      const deltas: number[] = [];
      let last = performance.now();
      let mounted = 0;
      let warmReads = 0;
      const previews = new Set<string>();
      await new Promise<void>((done) => {
        const tick = () => {
          const now = performance.now();
          deltas.push(now - last); last = now;
          if (scroll) el.scrollTop += 900;
          const rows = el.querySelectorAll<HTMLElement>('[role="row"][aria-selected]');
          mounted = Math.max(mounted, rows.length);
          // Virtual rows are positioned by transform. Count each preview slot once.
          for (const row of rows) {
            if (row.querySelector("canvas[data-preview-wave]")) previews.add(row.style.transform);
          }
          // The first 12 steps cover 450 rows inside the 600 prewarmed at rest.
          if (deltas.length === 12) warmReads = (probe.__waveformReads ?? 0) - readsBefore;
          if (deltas.length < 180) requestAnimationFrame(tick); else done();
        };
        requestAnimationFrame(tick);
      });
      deltas.sort((a, b) => a - b);
      return { median: deltas[90], p95: deltas[171], maxRows: mounted, travel: el.scrollTop, previews: previews.size, warmReads, waveformReads: (probe.__waveformReads ?? 0) - readsBefore };
    }, scroll);
  }
  // The table mounts 48 extra rows on each side, except at the ends.
  const rowHeight = (await list(page).locator('[role="row"][aria-selected]').first().boundingBox())!.height;
  const viewportRows = Math.ceil((await list(page).boundingBox())!.height / rowHeight);
  const still = await frames(false);
  const scrolling = await frames(true);
  await toggle(page, "Artwork");
  await toggle(page, "Preview waveform");
  await list(page).evaluate((el) => { el.scrollTop = 0; });
  const withoutMedia = await frames(true);
  console.log(JSON.stringify({ ticket: "rows-waveform-art", still, scrolling, withoutMedia }));
  await info.attach("scroll-measurement", { body: JSON.stringify({ still, scrolling, withoutMedia }), contentType: "application/json" });
  expect(still.maxRows).toBeLessThan(90);
  // At most one partially visible row beyond the rounded-up viewport.
  expect(scrolling.maxRows).toBeLessThanOrEqual(viewportRows + 2 * 48 + 1);
  expect(scrolling.travel).toBeGreaterThan(100000);
  // Scrolling draws new previews as they arrive. Cached rows should need
  // almost no reads, and the full pass at most one per distinct preview.
  expect(scrolling.warmReads).toBeLessThan(100);
  expect(scrolling.waveformReads).toBeGreaterThan(0);
  expect(scrolling.waveformReads).toBeLessThanOrEqual(scrolling.previews);
  expect(withoutMedia.waveformReads).toBe(0);
  // Wall-clock frame intervals are reported alongside the same list without
  // media. The shared overnight host cannot provide an absolute timing gate;
  // the deterministic bounds above catch eager work irrespective of contention.
});
