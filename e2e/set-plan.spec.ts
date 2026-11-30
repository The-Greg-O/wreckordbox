import { expect, test, type Page } from "@playwright/test";
import { mkdir } from "node:fs/promises";
import path from "node:path";

test.use({ deviceScaleFactor: 2 });

async function open(page: Page, query = "", skin = "graphite", planName?: string) {
  await page.addInitScript(skin => {
    if (localStorage.getItem("setplan-initialized")) return;
    localStorage.setItem("setplan-initialized", "1");
    localStorage.setItem("rbl.preferences", JSON.stringify({ advanced: { protectLibrary: true }, view: { viewShell: true, skin } }));
  }, skin);
  // Exercise the built mock bundle, including its on-demand view chunk.
  const port = Number(process.env.E2E_PORT || 1420) + 1;
  await page.goto(`http://localhost:${port}/?setPlanFixture=1&${query}`);
  if ((page.viewportSize()?.width ?? 1600) <= 800) await page.getByRole("button", { name: /^Open the tree:/ }).click();
  const target = planName ?? (query.includes("Error") ? "Set plans unavailable" : query.includes("Empty") ? "No Set plans yet" : "Friday · slow burn");
  await page.getByRole("treeitem", { name: target, exact: true }).click();
}
const view = (page: Page) => page.getByTestId("set-plan-view");
const rows = (page: Page) => view(page).locator("[data-plan-row]");

test("lanes select ordered rows, rows light lanes, and Enter/Space control playback", async ({ page }) => {
  await open(page);
  await expect(rows(page)).toHaveCount(12);
  await expect(view(page).getByTestId("set-plan-lanes")).toBeVisible();

  // Clicking a track block in the lanes selects the ordered row.
  await view(page).locator('[data-lane-track]').nth(6).click();
  await expect(rows(page).nth(6)).toHaveAttribute("aria-current", "true");
  await expect(view(page).getByTestId("lanes-telemetry")).toContainText("#7 Cold Start");
  // A click is a place in the set: the track under it plays from there, loaded or not.
  await expect(page.getByTestId("compact-player-title")).toContainText("Cold Start");
  const clicked = (await view(page).locator('[data-lane-track]').nth(6).boundingBox())!;
  await expect.poll(async () => (await view(page).getByTestId("lanes-playhead").boundingBox())?.x ?? 0).toBeGreaterThan(clicked.x + clicked.width * 0.4);
  expect((await view(page).getByTestId("lanes-playhead").boundingBox())!.x).toBeLessThan(clicked.x + clicked.width);

  // Clicking a row lights that track in the lanes.
  await rows(page).nth(1).click();
  await expect(view(page).locator('[data-lane-track]').nth(1)).toHaveAttribute("data-selected", "true");

  // Enter loads and plays into the Strip, showing the playhead across the lanes.
  await rows(page).nth(1).press("Enter");
  await expect(page.getByTestId("compact-player-title")).toContainText("Fernlight");
  const playerRegion = page.getByRole("region", { name: "Preview player" });
  await expect(playerRegion.getByRole("button", { name: "Pause", exact: true })).toBeVisible();
  await expect(rows(page).nth(1)).toHaveAttribute("data-playing", "true");
  await expect(view(page).getByTestId("lanes-playhead")).toBeVisible();

  // Space plays and pauses as elsewhere (never swallowed by Set plan).
  await rows(page).nth(1).press(" ");
  await expect(playerRegion.getByRole("button", { name: "Play", exact: true })).toBeVisible();
  await rows(page).nth(1).press(" ");
  await expect(playerRegion.getByRole("button", { name: "Pause", exact: true })).toBeVisible();

  // Clicking inside the loaded track's block seeks to that place in the track.
  const block = view(page).locator('[data-lane-track]').nth(1);
  const box = (await block.boundingBox())!;
  await page.mouse.click(box.x + box.width * 0.65, box.y + box.height / 2);
  await expect(view(page).getByTestId("lanes-playhead")).toBeVisible();

  // Missing Intensity curve stays honest, unrated Energy stays empty, mix points show.
  await expect(view(page)).toContainText("dashed placeholder");
  await expect(view(page)).toContainText("wreckordbox intensity measure");
  // One line a track: the transition's details are the Audition button's note.
  await expect(view(page).locator('[data-plan-trans][title*="Mix out 4:"]')).not.toHaveCount(0);
  await expect(view(page).locator("[data-plan-trans]").first()).toHaveText("Aud.");
  await expect(view(page).locator("[data-energy-empty]")).not.toHaveCount(0);
});

test("overlap, Intensity scale switch, zoom/pan and overview strip work and persist", async ({ page }) => {
  await open(page, "", "graphite", "Saturday · late room");
  await expect(rows(page)).toHaveCount(18);

  // A version 3 plan opens on the full 0.00–1.00 scale and toggles cleanly to the stretched one.
  const scaleBtn = view(page).getByTestId("intensity-scale-toggle");
  await expect(scaleBtn).toHaveText("0.00–1.00");
  await scaleBtn.click();
  await expect(scaleBtn).not.toHaveText("0.00–1.00");
  await scaleBtn.click();
  await expect(scaleBtn).toHaveText("0.00–1.00");
  // Its per-track summary is the track at its hardest, and is called that.
  await expect(view(page).getByTestId("set-plan-lanes")).toContainText("─ hardest");
  await expect(view(page).getByTestId("lanes-telemetry")).toContainText(/hardest 0\.\d\d/);
  await expect(view(page).getByTestId("set-plan-version-notice")).toHaveCount(0);
  await expect(view(page).getByTestId("set-plan-remeasure-notice")).toHaveCount(0);

  // Overlap defaults to 30s, updates running time live, and is remembered across reloads.
  await expect(view(page).getByTestId("overlap-value")).toHaveText("30s");
  const beforeHeader = await view(page).locator("header").innerText();
  await view(page).getByRole("button", { name: "60s", exact: true }).click();
  await expect(view(page).getByTestId("overlap-value")).toHaveText("60s");
  await expect(view(page).locator("header")).not.toHaveText(beforeHeader);
  await page.reload();
  await page.getByRole("treeitem", { name: "Saturday · late room", exact: true }).click();
  await expect(view(page).getByTestId("overlap-value")).toHaveText("60s");

  // Zoom in via button and keys shows overview strip; 0 / Fit returns to fit-all.
  await expect(view(page).getByTestId("lanes-overview")).toHaveCount(0);
  await view(page).getByRole("button", { name: "2x", exact: true }).click();
  await expect(view(page).getByTestId("lanes-overview")).toBeVisible();
  await expect(view(page).getByTestId("lanes-zoom-readout")).toContainText("2.0×");

  // Selecting a track further down the list pans the zoomed lanes to reveal it.
  await rows(page).nth(15).click();
  await expect(view(page).locator('[data-lane-track]').last()).toBeVisible();

  // Keyboard zoom: + zooms further, 0 resets to Fit.
  await rows(page).nth(15).press("+");
  await expect(view(page).getByTestId("lanes-zoom-readout")).not.toContainText("2.0×");
  await rows(page).nth(15).press("0");
  await expect(view(page).getByTestId("lanes-overview")).toHaveCount(0);
  await expect(view(page).getByTestId("lanes-zoom-readout")).toHaveText("Fit");
});

test("next/prev, Play in order switch and transition Audition work", async ({ page }) => {
  await open(page, "", "graphite", "Saturday · late room");
  await expect(rows(page)).toHaveCount(18);

  // Next / Prev step through tracks in the plan.
  await rows(page).nth(0).press("Enter");
  await expect(page.getByTestId("compact-player-title")).toContainText("Amber Drift");
  await view(page).getByRole("button", { name: "Next track in plan", exact: true }).click();
  await expect(page.getByTestId("compact-player-title")).toContainText("Cinder Hall");
  await view(page).getByRole("button", { name: "Previous track in plan", exact: true }).click();
  await expect(page.getByTestId("compact-player-title")).toContainText("Amber Drift");

  // Play in order switch toggles cleanly.
  const orderBtn = view(page).getByTestId("play-in-order-toggle");
  await expect(orderBtn).toHaveAttribute("aria-pressed", "true");
  await orderBtn.click();
  await expect(orderBtn).toHaveAttribute("aria-pressed", "false");
  await orderBtn.click();
  await expect(orderBtn).toHaveAttribute("aria-pressed", "true");

  // Audition starts outgoing track before mix-out and shows active audition badge.
  await view(page).getByRole("button", { name: "Audition transition 3 to 4", exact: true }).click();
  await expect(view(page).getByTestId("audition-status")).toContainText("Auditioning #3→#4");
  await expect(page.getByTestId("compact-player-title")).toContainText("Glass Meridian");
  await expect(page.getByRole("region", { name: "Preview player" }).getByRole("button", { name: "Pause", exact: true })).toBeVisible();
  // The playhead is where the Audition starts in the outgoing track, late in its block, not at its start.
  const outgoing = (await view(page).locator('[data-lane-track]').nth(2).boundingBox())!;
  await expect.poll(async () => (await view(page).getByTestId("lanes-playhead").boundingBox())?.x ?? 0).toBeGreaterThan(outgoing.x + outgoing.width * 0.5);

  // Clicking near the end of outgoing track's block crosses mix-out and cuts into incoming track #4.
  const block3 = view(page).locator('[data-lane-track]').nth(2);
  const box3 = (await block3.boundingBox())!;
  await page.mouse.click(box3.x + box3.width - 2, box3.y + box3.height / 2);
  await expect(page.getByTestId("compact-player-title")).toContainText("Night Ferry", { timeout: 5000 });
  await expect(view(page).getByTestId("audition-status")).toHaveCount(0);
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

for (const skin of ["graphite", "vinyl"]) for (const width of [1600, 436]) test(`${skin} at ${width}: lanes, transitions and controls fit`, async ({ page }) => {
  await page.setViewportSize({ width, height: 1000 });
  await open(page, "", skin);
  await expect(rows(page)).toHaveCount(12);
  await view(page).locator('[data-lane-track]').nth(6).click();
  await view(page).getByRole("button", { name: "Move selected track up" }).click();
  await expect(view(page).getByRole("status")).toContainText("not saved");
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  for (const button of await view(page).locator("button").all()) {
    if (!await button.isVisible()) continue;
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

test("a plan built under Intensity version 2 says so, keeps its values, and counts the tracks waiting to be re-measured", async ({ page }) => {
  await page.setViewportSize({ width: 1600, height: 1000 });
  await open(page, "setPlanOldVersion=1", "graphite", "Saturday · late room");
  await expect(rows(page)).toHaveCount(18);
  await expect(view(page).getByTestId("set-plan-version-notice")).toHaveText("Built with Intensity version 2. The Library is now measured by version 3, whose scale differs, so this plan shows the values it was built with. Build it again from a Recipe marked version = 3.");
  await expect(view(page).getByTestId("set-plan-remeasure-notice")).toHaveText("12 tracks waiting to be re-measured (Intensity version 2 → 3): wreckordbox intensity measure");
  // Its values are version 2's: the scale opens stretched and the summary is the mean.
  await expect(view(page).getByTestId("intensity-scale-toggle")).not.toHaveText("0.00–1.00");
  await expect(view(page).getByTestId("set-plan-lanes")).toContainText("─ mean");
  // A track already re-measured at version 3 keeps the value the plan was built with: no curve, and not "unmeasured".
  await expect(view(page).getByTestId("lanes-telemetry")).toContainText(/mean 0\.\d\d as built/);
  await expect(rows(page).nth(0)).not.toContainText("?");
  await expect(view(page)).not.toContainText("no measured Intensity");
  // One still at version 2 shows its curve's mean.
  await rows(page).nth(1).click();
  await expect(view(page).getByTestId("lanes-telemetry")).toContainText(/mean 0\.\d\d(?! as built)/);

  // A version 3 plan shows what it was built with for the tracks still waiting, and counts them.
  await page.getByRole("treeitem", { name: "Friday · slow burn", exact: true }).click();
  await expect(rows(page)).toHaveCount(12);
  await expect(view(page).getByTestId("set-plan-version-notice")).toHaveCount(0);
  await expect(view(page).getByTestId("set-plan-remeasure-notice")).toHaveText("2 tracks waiting to be re-measured (Intensity version 2 → 3): wreckordbox intensity measure");
  await expect(view(page).getByTestId("intensity-scale-toggle")).toHaveText("0.00–1.00");
});
