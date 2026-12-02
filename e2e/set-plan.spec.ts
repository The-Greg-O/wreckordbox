import { expect, test, type Page } from "@playwright/test";
import { mkdir } from "node:fs/promises";
import path from "node:path";

test.use({ deviceScaleFactor: 2 });

async function gotoShell(page: Page, query = "", skin = "graphite", protectLibrary = true) {
  await page.addInitScript(({ skin, protectLibrary }) => {
    if (localStorage.getItem("setplan-initialized")) return;
    localStorage.setItem("setplan-initialized", "1");
    localStorage.setItem("rbl.preferences", JSON.stringify({ advanced: { protectLibrary }, view: { viewShell: true, skin } }));
  }, { skin, protectLibrary });
  // Exercise the built mock bundle, including its on-demand view chunk.
  const port = Number(process.env.E2E_PORT || 1420) + 1;
  await page.goto(`http://localhost:${port}/?setPlanFixture=1&${query}`);
  if ((page.viewportSize()?.width ?? 1600) <= 800) await page.getByRole("button", { name: /^Open the tree:/ }).click();
}

async function open(page: Page, query = "", skin = "graphite", planName?: string, protectLibrary = true) {
  await gotoShell(page, query, skin, protectLibrary);
  const target = planName ?? (query.includes("Error") ? "Set plans unavailable" : "Friday · slow burn");
  await page.getByRole("treeitem", { name: target, exact: true }).click();
}

const view = (page: Page) => page.getByTestId("set-plan-view");
const rows = (page: Page) => view(page).locator("[data-plan-row]");

test("quiet view drops noisy chrome while keeping controls, lanes, and playback working", async ({ page }) => {
  await open(page);
  await expect(rows(page)).toHaveCount(12);
  await expect(view(page).getByTestId("set-plan-lanes")).toBeVisible();

  // Dropped busy texts are gone.
  const fullText = await view(page).innerText();
  for (const dropped of [
    "No known broken-rule transitions",
    "0 tracks moved",
    "As built",
    "steady (0.0%)",
    "unrated",
    "Drag rows",
    "What-if edits stay",
    "Mix points show only",
    "━ curve",
  ]) {
    expect(fullText).not.toContain(dropped);
  }
  // Telemetry strip is empty until something is hovered or selected.
  await expect(view(page).getByTestId("lanes-telemetry")).toHaveText("");

  // Clicking a track block in the lanes selects the ordered row and populates telemetry.
  await view(page).locator("[data-lane-track]").nth(6).click();
  await expect(rows(page).nth(6)).toHaveAttribute("aria-current", "true");
  await expect(view(page).getByTestId("lanes-telemetry")).toContainText("#7 Cold Start");
  await expect(page.getByTestId("compact-player-title")).toContainText("Cold Start");
  const clicked = (await view(page).locator("[data-lane-track]").nth(6).boundingBox())!;
  await expect.poll(async () => (await view(page).getByTestId("lanes-playhead").boundingBox())?.x ?? 0).toBeGreaterThan(clicked.x + clicked.width * 0.4);
  expect((await view(page).getByTestId("lanes-playhead").boundingBox())!.x).toBeLessThan(clicked.x + clicked.width);

  // Clicking a row lights that track in the lanes.
  await rows(page).nth(1).click();
  await expect(view(page).locator("[data-lane-track]").nth(1)).toHaveAttribute("data-selected", "true");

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

  // Missing Intensity curve stays honest (no CLI command), unrated Energy stays empty, mix points show.
  await expect(view(page)).toContainText("1 not measured");
  await expect(view(page)).not.toContainText("wreckordbox intensity measure");
  await expect(view(page).getByTestId("measure-intensity-btn")).toBeVisible();
  await expect(view(page).locator('[data-plan-trans][title*="Mix out 4:"]')).not.toHaveCount(0);
  await expect(view(page).locator("[data-plan-trans]").first()).toHaveText("Aud.");
  await expect(view(page).locator("[data-energy-empty]")).not.toHaveCount(0);
});

test("overlap stepper, Intensity scale switch, and compact zoom respect the stored plan", async ({ page }) => {
  await open(page, "", "graphite", "Saturday · late room");
  await expect(rows(page)).toHaveCount(18);

  // Version 3 plan opens on full scale and toggles cleanly to stretched.
  const scaleBtn = view(page).getByTestId("intensity-scale-toggle");
  await expect(scaleBtn).toHaveAttribute("data-scale-mode", "full");
  await scaleBtn.click();
  await expect(scaleBtn).toHaveAttribute("data-scale-mode", "stretched");
  await scaleBtn.click();
  await expect(scaleBtn).toHaveAttribute("data-scale-mode", "full");
  await expect(view(page).locator('[data-summary="hardest"]')).toHaveCount(1);
  await expect(view(page).getByTestId("set-plan-version-notice")).toHaveCount(0);
  await expect(view(page).getByTestId("set-plan-remeasure-notice")).toHaveCount(0);

  // Overlap uses compact stepper (− 30s +), no preset row, updates Running time until the Set plan reopens.
  await expect(view(page).getByTestId("overlap-value")).toHaveText("30s");
  await expect(view(page).getByRole("button", { name: "60s", exact: true })).toHaveCount(0);
  const beforeHeader = await view(page).locator("header").innerText();
  const incOverlap = view(page).getByRole("button", { name: "Increase overlap", exact: true });
  for (let i = 0; i < 6; i += 1) await incOverlap.click();
  await expect(view(page).getByTestId("overlap-value")).toHaveText("60s");
  await expect(view(page).locator("header")).not.toHaveText(beforeHeader);
  await page.reload();
  await page.getByRole("treeitem", { name: "Saturday · late room", exact: true }).click();
  await expect(view(page).getByTestId("overlap-value")).toHaveText("30s");

  // Zoom uses − Fit + only (no 2x/4x, no second Fit).
  await expect(view(page).getByRole("button", { name: "2x", exact: true })).toHaveCount(0);
  await expect(view(page).getByRole("button", { name: "4x", exact: true })).toHaveCount(0);
  await expect(view(page).getByTestId("lanes-overview")).toHaveCount(0);
  await view(page).getByRole("button", { name: "Zoom in lanes", exact: true }).click();
  await expect(view(page).getByTestId("lanes-overview")).toBeVisible();
  await expect(view(page).getByTestId("lanes-zoom-readout")).toContainText("1.6×");

  // Clicking Fit readout returns to fit-all; keyboard + and 0 work.
  await view(page).getByTestId("lanes-zoom-readout").click();
  await expect(view(page).getByTestId("lanes-overview")).toHaveCount(0);
  await expect(view(page).getByTestId("lanes-zoom-readout")).toHaveText("Fit");
  await rows(page).nth(15).click();
  await rows(page).nth(15).press("+");
  await expect(view(page).getByTestId("lanes-overview")).toBeVisible();
  await rows(page).nth(15).press("0");
  await expect(view(page).getByTestId("lanes-zoom-readout")).toHaveText("Fit");
});

test("icon transport (Prev/Next/Play in order) and Audition work", async ({ page }) => {
  await open(page, "", "graphite", "Saturday · late room");
  await expect(rows(page)).toHaveCount(18);

  await rows(page).nth(0).press("Enter");
  await expect(page.getByTestId("compact-player-title")).toContainText("Amber Drift");
  await view(page).getByRole("button", { name: "Next track in plan", exact: true }).click();
  await expect(page.getByTestId("compact-player-title")).toContainText("Cinder Hall");
  await view(page).getByRole("button", { name: "Previous track in plan", exact: true }).click();
  await expect(page.getByTestId("compact-player-title")).toContainText("Amber Drift");

  const orderBtn = view(page).getByTestId("play-in-order-toggle");
  await expect(orderBtn).toHaveAttribute("aria-pressed", "true");
  await orderBtn.click();
  await expect(orderBtn).toHaveAttribute("aria-pressed", "false");
  await orderBtn.click();
  await expect(orderBtn).toHaveAttribute("aria-pressed", "true");

  await view(page).getByRole("button", { name: "Audition transition 3 to 4", exact: true }).click();
  await expect(view(page).getByTestId("audition-status")).toContainText("#3→#4");
  await expect(page.getByTestId("compact-player-title")).toContainText("Glass Meridian");

  const block3 = view(page).locator("[data-lane-track]").nth(2);
  const box3 = (await block3.boundingBox())!;
  await page.mouse.click(box3.x + box3.width - 2, box3.y + box3.height / 2);
  await expect(page.getByTestId("compact-player-title")).toContainText("Night Ferry", { timeout: 5000 });
  await expect(view(page).getByTestId("audition-status")).toHaveCount(0);
});

test("Set plan reorder saves via setplans.edit with one-level Undo, and falls back to local what-if when unavailable", async ({ page }) => {
  // 1. Supported backend: reorder saves immediately (no "not saved") and supports Undo.
  await open(page);
  await rows(page).nth(6).click();
  await rows(page).nth(6).press("Alt+ArrowUp");
  await expect(rows(page).nth(5)).toContainText("Cold Start");
  await expect(view(page).getByRole("status")).not.toContainText("not saved");
  await expect(view(page).getByRole("button", { name: "Undo last reorder", exact: true })).toBeVisible();
  // Undo restores original position and saves it back.
  await view(page).getByRole("button", { name: "Undo last reorder", exact: true }).click();
  await expect(rows(page).nth(6)).toContainText("Cold Start");
  await expect(view(page).getByRole("button", { name: "Undo last reorder", exact: true })).toHaveCount(0);

  // 2. Fallback when backend lacks setplans.edit: local what-if with "not saved" and Reset order.
  await open(page, "setPlanNoEdit=1");
  await rows(page).nth(6).click();
  await rows(page).nth(6).press("Alt+ArrowUp");
  await expect(rows(page).nth(5)).toContainText("Cold Start");
  await expect(view(page).getByRole("status")).toContainText("2 moved");
  await expect(view(page).getByRole("status")).toContainText("not saved");
  await page.getByRole("tab", { name: "Intake", exact: false }).click();
  await page.getByRole("tab", { name: "Library", exact: true }).click();
  await expect(view(page).getByRole("status")).toContainText("2 moved");
  await view(page).getByRole("button", { name: "Reset order", exact: true }).click();
  await expect(rows(page).nth(6)).toContainText("Cold Start");
  await expect(view(page).getByRole("status")).not.toContainText("not saved");
});

test("swap exchanges positions or replaces from the Recipe pool", async ({ page }) => {
  await open(page);
  await rows(page).nth(0).click();
  await view(page).getByRole("button", { name: "Swap…", exact: true }).click();
  await page.getByRole("region", { name: "Swap track", exact: true }).getByRole("button", { name: /Fernlight/ }).click();
  await expect(rows(page).nth(0)).toContainText("Fernlight");
  await view(page).getByRole("button", { name: "Swap…", exact: true }).click();
  await page.getByRole("region", { name: "Swap track", exact: true }).getByRole("button", { name: /Tidal Memory/ }).click();
  await expect(rows(page)).toHaveCount(12);
  await expect(rows(page).nth(1)).toContainText("Tidal Memory");
});

test("Set view on a playlist and back: List/Set switch, session memory, keyboard shortcut, and exclusions", async ({ page }) => {
  await gotoShell(page, "", "graphite", true);
  const playlistsGroup = page.getByTestId("shell-tree").getByRole("group", { name: "Playlists", exact: true });

  // All Tracks and intelligent playlists do NOT get the List | Set switch.
  await page.getByRole("treeitem", { name: "All Tracks", exact: true }).click();
  await expect(page.getByTestId("playlist-view-switch")).toHaveCount(0);
  await playlistsGroup.getByRole("treeitem", { name: "Fresh 128s", exact: true }).click();
  await expect(page.getByTestId("playlist-view-switch")).toHaveCount(0);

  // Ordinary playlist gets List | Set switch in its heading.
  await playlistsGroup.getByRole("treeitem", { name: "Melodic Vox", exact: true }).click();
  const switcher = page.getByTestId("playlist-view-switch");
  await expect(switcher).toBeVisible();
  await expect(switcher.getByRole("button", { name: "List", exact: true })).toHaveAttribute("aria-pressed", "true");

  // Switch to Set view: lanes + order list render with no Recipe violations.
  await switcher.getByRole("button", { name: "Set", exact: true }).click();
  await expect(view(page)).toBeVisible();
  await expect(view(page).locator("header h2")).toHaveText("Melodic Vox");
  await expect(view(page).getByTestId("set-plan-lanes")).toBeVisible();
  await expect(view(page)).not.toContainText("breaks the Recipe");
  await expect(rows(page)).not.toHaveCount(0);

  // Mode is remembered per playlist for the session.
  await playlistsGroup.getByRole("treeitem", { name: "Hardstyle", exact: true }).click();
  await expect(page.getByTestId("playlist-view-switch").getByRole("button", { name: "List", exact: true })).toHaveAttribute("aria-pressed", "true");
  await playlistsGroup.getByRole("treeitem", { name: "Melodic Vox", exact: true }).click();
  await expect(view(page)).toBeVisible();

  // Switching back to List via button restores the track table.
  await view(page).getByTestId("playlist-view-switch").getByRole("button", { name: "List", exact: true }).click();
  await expect(view(page)).toHaveCount(0);
  await expect(page.getByTestId("browser-title")).toContainText("Melodic Vox");

  // Command palette toggles between List and Set view.
  await page.getByRole("button", { name: "Command palette", exact: true }).click();
  const palette = page.getByRole("dialog", { name: "Command palette" });
  await palette.getByRole("combobox", { name: "Search actions" }).fill("Set View");
  await palette.getByRole("option", { name: /Switch Playlist Between List and Set View/ }).click();
  await expect(view(page)).toBeVisible();
});

test("playlist Set view reorder is refused when Library Protection is on", async ({ page }) => {
  await gotoShell(page, "", "graphite", true);
  const playlistsGroup = page.getByTestId("shell-tree").getByRole("group", { name: "Playlists", exact: true });
  await playlistsGroup.getByRole("treeitem", { name: "Melodic Vox", exact: true }).click();
  await page.getByTestId("playlist-view-switch").getByRole("button", { name: "Set", exact: true }).click();
  await expect(rows(page).first()).toBeVisible();
  const firstBefore = await rows(page).nth(0).locator("strong").innerText();
  const secondBefore = await rows(page).nth(1).locator("strong").innerText();
  await rows(page).nth(1).click();
  await rows(page).nth(1).press("Alt+ArrowUp");
  await expect(page.getByTestId("shell-status")).toContainText(/Library Protection/i);
  await expect(rows(page).nth(0).locator("strong")).toHaveText(firstBefore);
  await expect(rows(page).nth(1).locator("strong")).toHaveText(secondBefore);
});

test("playlist Set view reorder updates the playlist and persists back to List view when Library Protection is off", async ({ page }) => {
  await gotoShell(page, "writable=1", "graphite", false);
  const playlistsGroup = page.getByTestId("shell-tree").getByRole("group", { name: "Playlists", exact: true });
  await playlistsGroup.getByRole("treeitem", { name: "Melodic Vox", exact: true }).click();
  await page.getByTestId("playlist-view-switch").getByRole("button", { name: "Set", exact: true }).click();
  await expect(rows(page).first()).toBeVisible();
  const t0 = await rows(page).nth(0).locator("strong").innerText();
  const t1 = await rows(page).nth(1).locator("strong").innerText();
  await rows(page).nth(1).click();
  await rows(page).nth(1).press("Alt+ArrowUp");
  await expect(rows(page).nth(0).locator("strong")).toHaveText(t1);
  await expect(rows(page).nth(1).locator("strong")).toHaveText(t0);
  // Switch back to List view and verify the reordered first row stayed.
  await view(page).getByTestId("playlist-view-switch").getByRole("button", { name: "List", exact: true }).click();
  await expect(page.locator('[role="row"] [data-col="title"]').first()).toHaveText(t1);
});

test("Tree home: collapsible Set plans at top of Playlists, hidden when empty, context menu Rename/Delete/Save as playlist, and Plan from playlist", async ({ page }) => {
  // Empty state: Set plans group is hidden completely.
  await gotoShell(page, "setPlanEmpty=1", "graphite", false);
  await expect(page.getByTestId("shell-tree").getByRole("treeitem", { name: "Set plans", exact: true })).toHaveCount(0);

  // Error state still shows unavailable row.
  await gotoShell(page, "setPlanError=1", "graphite", false);
  await page.getByRole("treeitem", { name: "Set plans unavailable", exact: true }).click();
  await expect(page.getByRole("tabpanel")).toContainText("service unavailable");

  // Normal state: collapsible group at top of Playlists with draft marks & counts.
  await page.evaluate(() => { localStorage.removeItem("setplan-initialized"); });
  await gotoShell(page, "writable=1", "graphite", false);
  const tree = page.getByTestId("shell-tree");
  const groupRow = tree.getByRole("treeitem", { name: "Set plans", exact: true });
  await expect(groupRow).toHaveAttribute("aria-expanded", "true");
  const plan1 = tree.getByRole("treeitem", { name: "Friday · slow burn", exact: true });
  await expect(plan1.locator("[data-draft-mark]")).toHaveCount(1);

  // Collapsing Set plans hides its drafts and is remembered across reload.
  await groupRow.click();
  await expect(groupRow).toHaveAttribute("aria-expanded", "false");
  await expect(plan1).toHaveCount(0);
  await page.reload();
  await expect(tree.getByRole("treeitem", { name: "Set plans", exact: true })).toHaveAttribute("aria-expanded", "false");
  await tree.getByRole("treeitem", { name: "Set plans", exact: true }).click();
  await expect(plan1).toBeVisible();

  // Context menu: Rename
  await plan1.click({ button: "right" });
  const menu = page.getByRole("menu", { name: "Set plan" });
  await expect(menu.getByRole("menuitem", { name: "Rename" })).toBeVisible();
  await expect(menu.getByRole("menuitem", { name: "Save as playlist…" })).toBeVisible();
  await expect(menu.getByRole("menuitem", { name: "Delete" })).toBeVisible();
  await menu.getByRole("menuitem", { name: "Rename" }).click();
  const renameInput = tree.locator("input");
  await renameInput.fill("Friday · renamed");
  await renameInput.press("Enter");
  const renamed = tree.getByRole("treeitem", { name: "Friday · renamed", exact: true });
  await expect(renamed).toBeVisible();

  // Context menu: Save as playlist… -> creates marked playlist and opens it in Set view.
  await renamed.click({ button: "right" });
  await page.getByRole("menu", { name: "Set plan" }).getByRole("menuitem", { name: "Save as playlist…" }).click();
  const dialog = page.getByRole("dialog", { name: "Save Set plan as playlist" });
  await dialog.locator('input[type="text"]').fill("Friday Gig Set");
  await dialog.getByRole("button", { name: "Save as playlist", exact: true }).click();
  await expect(dialog).toHaveCount(0);
  await expect(view(page).locator("header h2")).toHaveText("Friday Gig Set");
  const savedPlaylistRow = tree.getByRole("treeitem", { name: "Friday Gig Set", exact: true });
  await expect(savedPlaylistRow.locator("[data-from-plan]")).toHaveCount(1);

  // Plan from playlist -> creates new Set plan draft and opens it.
  await view(page).getByTestId("plan-from-playlist-btn").click();
  await expect(tree.locator('[data-kind="setPlan"]')).toHaveCount(3);

  // Context menu: Delete asks for confirmation (declining keeps it, accepting deletes it).
  await page.evaluate(() => { (window as unknown as { __confirmAnswer?: boolean; __confirmed?: string[] }).__confirmAnswer = false; });
  await renamed.click({ button: "right" });
  await page.getByRole("menu", { name: "Set plan" }).getByRole("menuitem", { name: "Delete" }).click();
  await expect(renamed).toBeVisible();
  await page.evaluate(() => { (window as unknown as { __confirmAnswer?: boolean }).__confirmAnswer = true; });
  await renamed.click({ button: "right" });
  await page.getByRole("menu", { name: "Set plan" }).getByRole("menuitem", { name: "Delete" }).click();
  await expect(renamed).toHaveCount(0);
  const asked = await page.evaluate(() => (window as unknown as { __confirmed?: string[] }).__confirmed ?? []);
  expect(asked.some(q => q.includes("Delete Set plan “Friday · renamed”"))).toBe(true);

  // Graceful "Not available in this build" when backend does not support change commands yet.
  await gotoShell(page, "setPlanNoChanges=1", "graphite", false);
  const firstPlan = tree.getByRole("treeitem", { name: "Friday · slow burn", exact: true });
  await firstPlan.click({ button: "right" });
  await page.getByRole("menu", { name: "Set plan" }).getByRole("menuitem", { name: "Delete" }).click();
  await expect(page.getByTestId("shell-status")).toContainText("Not available in this build");
});

for (const skin of ["graphite", "vinyl"]) for (const width of [1600, 436]) test(`${skin} at ${width}: lanes, transitions and controls fit`, async ({ page }) => {
  await page.setViewportSize({ width, height: 1000 });
  await open(page, "", skin);
  await expect(rows(page)).toHaveCount(12);
  await view(page).locator("[data-lane-track]").nth(6).click();
  await view(page).getByRole("button", { name: "Move selected track up" }).click();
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

test("the command palette offers Set plan edits even with Library Protection on", async ({ page }) => {
  await open(page, "setPlanNoEdit=1");
  await rows(page).nth(4).click();
  await rows(page).nth(4).press("Alt+ArrowUp");
  await expect(view(page).getByRole("status")).toContainText("2 moved");
  await page.getByRole("button", { name: "Command palette", exact: true }).click();
  const palette = page.getByRole("dialog", { name: "Command palette" });
  await palette.getByRole("combobox", { name: "Search actions" }).fill("Set plan: reset");
  await palette.getByRole("option", { name: /Set plan: reset what-if order/ }).click();
  await expect(view(page).getByRole("status")).not.toContainText("moved");
  await page.getByRole("tab", { name: "Review", exact: false }).click();
  await page.getByRole("button", { name: "Command palette", exact: true }).click();
  await palette.getByRole("combobox", { name: "Search actions" }).fill("Set plan: swap");
  await expect(palette.getByRole("option", { name: /Set plan: swap selected track/ })).toHaveAttribute("aria-disabled", "true");
});

test("an Intensity not yet checked against the audio is shown quietly until settled", async ({ page }) => {
  await page.setViewportSize({ width: 1600, height: 1000 });
  await open(page, "setPlanUnchecked=1");
  await expect(rows(page)).toHaveCount(12);
  const header = view(page).locator("header");
  await expect(header).toContainText("4 unchecked");
  await expect(header).not.toContainText("unchecked", { timeout: 15_000 });
});

test("a plan built under Intensity version 2 says so, keeps its values, and counts the tracks waiting to be re-measured", async ({ page }) => {
  await page.setViewportSize({ width: 1600, height: 1000 });
  await open(page, "setPlanOldVersion=1", "graphite", "Saturday · late room");
  await expect(rows(page)).toHaveCount(18);
  await expect(view(page).getByTestId("set-plan-version-notice")).toHaveText("Built with Intensity version 2. The Library is now measured by version 3, whose scale differs, so this plan shows the values it was built with. Build it again from a Recipe marked version = 3.");
  await expect(view(page).getByTestId("set-plan-remeasure-notice")).toContainText("12 tracks waiting to be re-measured (Intensity version 2 → 3)");
  await expect(view(page).getByTestId("set-plan-remeasure-notice")).not.toContainText("wreckordbox intensity measure");
  await expect(view(page).getByTestId("intensity-scale-toggle")).toHaveAttribute("data-scale-mode", "stretched");
  await expect(view(page).locator('[data-summary="mean"]')).toHaveCount(1);
  // Selecting track 0 (already re-measured at v3) shows its "as built" mean in telemetry.
  await rows(page).nth(0).click();
  await expect(view(page).getByTestId("lanes-telemetry")).toContainText(/mean 0\.\d\d as built/);
  await expect(view(page)).not.toContainText("not measured");
  // Selecting track 1 (still at v2) does not say "as built".
  await rows(page).nth(1).click();
  await expect(view(page).getByTestId("lanes-telemetry")).not.toContainText("as built");

  // Version 3 plan shows full scale and counts waiting tracks.
  await page.getByRole("treeitem", { name: "Friday · slow burn", exact: true }).click();
  await expect(rows(page)).toHaveCount(12);
  await expect(view(page).getByTestId("set-plan-version-notice")).toHaveCount(0);
  await expect(view(page).getByTestId("set-plan-remeasure-notice")).toContainText("2 tracks waiting to be re-measured (Intensity version 2 → 3)");
  await expect(view(page).getByTestId("set-plan-remeasure-notice")).not.toContainText("wreckordbox intensity measure");
  await expect(view(page).getByTestId("intensity-scale-toggle")).toHaveAttribute("data-scale-mode", "full");
});
