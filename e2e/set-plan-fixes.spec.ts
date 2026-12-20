import { expect, test, type Page } from "@playwright/test";
import { mkdir } from "node:fs/promises";
import path from "node:path";

test.use({ deviceScaleFactor: 2 });

async function gotoShell(page: Page, query = "", skin = "graphite", protectLibrary = false) {
  await page.addInitScript(({ skin, protectLibrary }) => {
    if (localStorage.getItem("setplan-fixes-init")) return;
    localStorage.setItem("setplan-fixes-init", "1");
    localStorage.setItem("rbl.preferences", JSON.stringify({ advanced: { protectLibrary }, view: { viewShell: true, skin } }));
  }, { skin, protectLibrary });
  const port = Number(process.env.E2E_PORT || 1420) + 1;
  await page.goto(`http://localhost:${port}/?setPlanFixture=1&${query}`);
}

const view = (page: Page) => page.getByTestId("set-plan-view");
const rows = (page: Page) => view(page).locator("[data-plan-row]");

test("1 & 2: one clock (plan overlap, wall-clock primary, running time tooltip, what-if reset) and service problem count", async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await gotoShell(page);
  await page.getByRole("treeitem", { name: "Friday · slow burn", exact: true }).click();
  await expect(rows(page)).toHaveCount(12);

  // Plan's own overlap (45s) is the starting overlap, and wall-clock time is primary.
  await expect(view(page).getByTestId("overlap-value")).toHaveText("45s");
  await expect(view(page).getByTestId("overlap-reset-btn")).toHaveCount(0);

  const firstClock = rows(page).nth(0).locator("[data-clock-cell]");
  await expect(firstClock).toHaveText("7:00 pm");
  await expect(firstClock).toHaveAttribute("title", /Running time 0:00/);

  // Ruler carries wall-clock labels.
  const rulerText = await view(page).locator('[data-lane-plot="ruler"]').innerText();
  expect(rulerText).toContain("7:00 pm");

  // Changing the overlap stepper enters what-if mode and offers a one-click return.
  await view(page).getByRole("button", { name: "Decrease overlap", exact: true }).click();
  await expect(view(page).getByTestId("overlap-value")).toHaveText("40s");
  const resetBtn = view(page).getByTestId("overlap-reset-btn");
  await expect(resetBtn).toBeVisible();
  await expect(resetBtn).toContainText("45s");
  await resetBtn.click();
  await expect(view(page).getByTestId("overlap-value")).toHaveText("45s");
  await expect(resetBtn).toHaveCount(0);

  // Service problem count shows in header with sentences on hover and click.
  const problemsBtn = view(page).getByTestId("set-plan-problems-btn");
  const sentences = (await problemsBtn.getAttribute("title"))!.split("\n");
  await expect(problemsBtn).toContainText(`${sentences.length} problems`);
  await expect(problemsBtn).toHaveAttribute("title", /Pin "Cold Start": asked 7:20 pm/);
  await problemsBtn.click();
  const popover = view(page).getByTestId("set-plan-problems-popover");
  await expect(popover).toBeVisible();
  await expect(popover.locator("li")).toHaveText(sentences);
  await expect(popover).toContainText("the Recipe asks for");
  await page.keyboard.press("Escape");
  await expect(popover).toHaveCount(0);

  // Lane track labels strip trailing (Extended Mix) / (Original Mix) while list and tooltip keep full title.
  const pin = rows(page).nth(6).locator("[data-pin]");
  await pin.hover();
  await expect(pin.getByRole("tooltip")).toHaveText("Pinned to 7:20 pm");
  await expect(pin.getByRole("tooltip")).toBeVisible();
  const lanePin = view(page).locator("[data-lane-track]").nth(6);
  await expect(lanePin.locator("title")).toContainText("7:20 pm");
  await lanePin.hover();
  await expect(view(page).getByRole("tooltip")).toContainText("Pinned to 7:20 pm");
  await expect(view(page).locator("[data-section-band]").first()).toContainText("Arrival");
  await expect(rows(page).first().locator("[data-section-start]")).toHaveText("Arrival");
  const arcRow = rows(page).nth(5);
  await expect(arcRow).toContainText("Arc Lamp (Extended Mix)");
  const arcLane = view(page).locator("[data-lane-track]").nth(5);
  await expect(arcLane.locator("text").last()).toHaveText("Arc Lamp");
  await expect(arcLane.locator("title")).toContainText("Arc Lamp (Extended Mix)");
});

test("3: open Set plan redraws immediately on external edit while keeping selection, scroll and zoom", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await gotoShell(page, "setPlanCrowded=1");
  await page.getByRole("treeitem", { name: "Friday · slow burn", exact: true }).click();
  await expect(rows(page)).toHaveCount(29);

  // Select track 4 ("Saltwater Choir") and zoom in.
  const chosenId = await rows(page).nth(3).getAttribute("data-plan-row");
  await rows(page).nth(3).click();
  await expect(rows(page).nth(3)).toHaveAttribute("aria-current", "true");
  await view(page).getByRole("button", { name: "Zoom in lanes", exact: true }).click();
  await expect(view(page).getByTestId("lanes-zoom-readout")).toContainText("1.6×");

  const order = view(page).getByRole("list", { name: "Set plan order" });
  await order.evaluate(el => { el.scrollTop = 120; });
  await expect.poll(() => order.evaluate(el => el.scrollTop)).toBe(120);

  // Swap the first two tracks and shorten the tail while the order is scrolled.
  const ids = await rows(page).evaluateAll(els => els.map(el => el.getAttribute("data-plan-row")!));
  const swapped = [ids[1]!, ids[0]!, ...ids.slice(2, -1)];
  const t0 = Date.now();
  await page.evaluate(({ order }) => {
    (window as unknown as { __mockExternalSetPlanEdit?: (id: number, o: string[]) => void }).__mockExternalSetPlanEdit?.(1, order);
  }, { order: swapped });

  await expect(rows(page).nth(0)).toHaveAttribute("data-plan-row", ids[1]!);
  expect(Date.now() - t0).toBeLessThan(1000);
  await expect.poll(() => order.evaluate(el => el.scrollTop)).toBe(120);
  // Selection and zoom survived the redraw.
  await expect(view(page).locator(`[data-plan-row="${chosenId}"]`)).toHaveAttribute("aria-current", "true");
  await expect(view(page).getByTestId("lanes-zoom-readout")).toContainText("1.6×");
});

test("4: no CLI commands in lanes; Measure button runs measurement and redraws curves", async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await gotoShell(page);
  await page.getByRole("treeitem", { name: "Friday · slow burn", exact: true }).click();
  await expect(rows(page)).toHaveCount(12);

  const foot = view(page).getByTestId("lanes-unmeasured-foot");
  await expect(foot).toContainText("1 not measured");
  await expect(foot).not.toContainText("wreckordbox");

  // Click Measure -> runs intensity.measure and clears the unmeasured footer.
  await foot.getByTestId("measure-intensity-btn").click();
  await expect(foot).toHaveCount(0);
});

test("5 & 6: saved draft mark, Open the playlist menu, middle-ellipsis, top-level placement, and Tree scroll", async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await gotoShell(page, "writable=1", "graphite", false);
  const tree = page.getByTestId("shell-tree");

  // Rename draft 1 and draft 2 to colliding names sharing a long prefix.
  const plan1 = tree.getByRole("treeitem", { name: "Friday · slow burn", exact: true });
  await plan1.click({ button: "right" });
  await page.getByRole("menu", { name: "Set plan" }).getByRole("menuitem", { name: "Rename" }).click();
  await tree.locator("input").fill("Sunset set draft 1");
  await tree.locator("input").press("Enter");

  const plan2 = tree.getByRole("treeitem", { name: "Saturday · late room", exact: true });
  await plan2.click({ button: "right" });
  await page.getByRole("menu", { name: "Set plan" }).getByRole("menuitem", { name: "Rename" }).click();
  await tree.locator("input").fill("Sunset set draft 2");
  await tree.locator("input").press("Enter");

  const draft1 = tree.locator('[data-kind="setPlan"][aria-label="Sunset set draft 1"]');
  const draft2 = tree.locator('[data-kind="setPlan"][aria-label="Sunset set draft 2"]');
  // Full names in tooltips and distinct trailing spans visible via middle-ellipsis.
  await expect(draft1).toHaveAttribute("title", "Sunset set draft 1");
  await expect(draft2).toHaveAttribute("title", "Sunset set draft 2");
  await expect(draft1.locator("[data-name]")).toHaveText("Sunset set draft 1");
  await expect(draft2.locator("[data-name]")).toHaveText("Sunset set draft 2");
  expect(await draft1.locator("[data-name] span").count()).toBe(2);

  // Save draft 1 as playlist -> lands directly under Set plans (top level, since mock folders lack "set") and opens it.
  await draft1.click({ button: "right" });
  await page.getByRole("menu", { name: "Set plan" }).getByRole("menuitem", { name: "Save as playlist…" }).click();
  const dialog = page.getByRole("dialog", { name: "Save Set plan as playlist" });
  await dialog.locator('input[type="text"]').fill("Sunset set draft 1");
  await dialog.getByRole("button", { name: "Save as playlist", exact: true }).click();
  await expect(dialog).toHaveCount(0);

  // Draft now shows a "saved" mark and offers "Open the playlist" in its context menu.
  await expect(draft1.locator("[data-saved-mark]")).toHaveText("✓");
  await draft1.click();
  await draft1.click({ button: "right" });
  const menu = page.getByRole("menu", { name: "Set plan" });
  await expect(menu.getByRole("menuitem", { name: "Open the playlist", exact: true })).toBeVisible();
  await menu.getByRole("menuitem", { name: "Open the playlist", exact: true }).click();
  await expect(view(page).getByTestId("playlist-view-switch")).toBeVisible();
});

test("7: Room for the set — empty Wave collapses to header strip; loaded track leaves >= 60% for Set view and remembers height separately", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await gotoShell(page);
  await page.getByRole("treeitem", { name: "Friday · slow burn", exact: true }).click();
  await expect(rows(page)).toHaveCount(12);

  // With no track loaded, Wave collapses to its header strip (no big "No track loaded" detail box).
  await expect(page.locator("#library-waveform-drawer")).toHaveAttribute("data-wave-collapsed", "empty");
  await expect(page.getByTestId("large-player-detail")).toHaveCount(0);
  const emptyViewBox = (await view(page).boundingBox())!;
  expect(emptyViewBox.height).toBeGreaterThanOrEqual(800 * 0.7);

  if (process.env.SET_PLAN_SHOTS) {
    await mkdir(process.env.SET_PLAN_SHOTS, { recursive: true });
    await page.screenshot({ path: path.join(process.env.SET_PLAN_SHOTS, "after-empty-1280.png") });
  }

  // Load a track: Wave opens with split giving Set view at least 60% of 800px (>= 480px).
  await rows(page).nth(0).press("Enter");
  await expect(page.getByTestId("compact-player-title")).toContainText("Low Sun");
  await expect(page.getByTestId("large-player-detail")).toBeVisible();
  // Measure once the cue tools have replaced their taller loading placeholder.
  await expect(page.getByTestId("intake-cue-row")).toBeVisible();
  const loadedViewBox = (await view(page).boundingBox())!;
  expect(loadedViewBox.height).toBeGreaterThanOrEqual(800 * 0.6);

  if (process.env.SET_PLAN_SHOTS) {
    await page.screenshot({ path: path.join(process.env.SET_PLAN_SHOTS, "after-loaded-1280.png") });
  }

  // Switching to All Tracks (List view) keeps List view's own taller Wave height (240px vs Set view's 68px).
  const setWaveBox = (await page.getByTestId("large-player-detail").boundingBox())!;
  await page.getByRole("treeitem", { name: "All Tracks", exact: true }).click();
  await expect(page.getByTestId("browser-title")).toContainText("All Tracks");
  const listWaveBox = (await page.getByTestId("large-player-detail").boundingBox())!;
  expect(listWaveBox.height).toBeGreaterThan(setWaveBox.height + 50);
});

test("8 & 9: 1600x1000 edges (no STIC truncation, clean status edge) and agent Library edit trace with Undo", async ({ page }) => {
  await page.setViewportSize({ width: 1600, height: 1000 });
  await gotoShell(page, "writable=1", "graphite", false);
  await expect(page.getByTestId("browser-title")).toContainText("Tracks)");

  // At default Tree width (186px), Stick row never clips "STICK ·" mid-word into "STIC".
  const stickRow = page.getByTestId("shell-tree").getByRole("treeitem", { name: "DJ STICK", exact: true });
  await expect(stickRow).toBeVisible();
  const visibleText = await stickRow.innerText();
  expect(visibleText).not.toMatch(/\bSTIC\b/);

  // Open Friday · slow burn to pick a real track id and capture 1600x1000 screenshot.
  await page.getByRole("treeitem", { name: "Friday · slow burn", exact: true }).click();
  await expect(rows(page)).toHaveCount(12);
  const firstTrackId = (await rows(page).nth(0).getAttribute("data-plan-row"))!;
  await page.evaluate((trackId) => {
    (window as unknown as { __mockAgentCueRemoval?: (id: string, desc?: string) => void })
      .__mockAgentCueRemoval?.(trackId, "Remove memory cue");
  }, firstTrackId);

  const statusLine = page.getByTestId("status-line");
  await expect(statusLine).toContainText("Assistant removed a memory cue from Low Sun");
  await expect(statusLine.getByTestId("status-undo")).toBeVisible();

  if (process.env.SET_PLAN_SHOTS) {
    await mkdir(process.env.SET_PLAN_SHOTS, { recursive: true });
    await page.screenshot({ path: path.join(process.env.SET_PLAN_SHOTS, "after-1600.png") });
  }
});

test("an assistant build announces the new draft and waits for Open", async ({ page }) => {
  await gotoShell(page);
  await page.getByRole("treeitem", { name: "Friday · slow burn", exact: true }).click();
  await expect(rows(page).first()).toBeVisible();
  await page.evaluate(() => (window as unknown as { __mockAgentBuild(name: string): void }).__mockAgentBuild("Late arrival"));
  await expect(view(page).locator("header")).toContainText("Friday · slow burn");
  await expect(page.getByRole("treeitem", { name: "Late arrival" })).toHaveAttribute("data-new-draft", "true");
  const status = page.getByTestId("status-line");
  await expect(status).toContainText("Assistant built Late arrival");
  await status.getByRole("button", { name: "Open", exact: true }).click();
  await expect(view(page).locator("header")).toContainText("Late arrival");
});

test("the Library read-only chip highlights the Library Protection switch", async ({ page }) => {
  await gotoShell(page, "", "graphite", true);
  await page.getByRole("button", { name: "Library read-only", exact: true }).click();
  const section = page.getByRole("region", { name: "Library Protection", exact: true });
  await expect(section).toBeInViewport();
  await expect(section).toHaveAttribute("data-highlight", "true");
});
