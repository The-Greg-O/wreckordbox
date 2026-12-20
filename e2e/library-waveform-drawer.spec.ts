import { expect, test } from "@playwright/test";
import { load, engine, seekTo, playButton, pauseButton, titles } from "./compactPlayer";

const drawer = (page: import("@playwright/test").Page) => page.getByRole("region", { name: "Detail waveform" });

test("Library drawer pushes the list down, zooms, seeks, resizes and remembers its preferences", async ({ page }) => {
  await load(page);
  await expect(drawer(page)).toBeVisible();
  await page.getByRole("button", { name: "Hide detail waveform" }).click();
  await expect(drawer(page)).toHaveCount(0);
  const before = (await page.getByTestId("shell-working").boundingBox())!.y;
  await page.getByRole("button", { name: "Show detail waveform" }).click();
  await expect(drawer(page)).toBeVisible();
  expect((await page.getByTestId("shell-working").boundingBox())!.y).toBeGreaterThan(before + 200);
  await expect(drawer(page).locator('[data-phrase]').first()).toBeVisible();
  await expect(drawer(page).getByTestId("beat-grid-marker").first()).toBeAttached();
  await drawer(page).getByRole("group", { name: "Saved cues" }).getByRole("button", { name: /A Hot cue A/ }).click();
  await expect(drawer(page).locator('[data-cue="A"] b')).toBeVisible();
  await expect(drawer(page).getByRole("group", { name: "Saved cues" })).toBeVisible();
  await page.getByRole("button", { name: "Zoom in", exact: true }).click();
  await expect(page.getByTestId("drawer-zoom")).toHaveText("8 bars");
  await page.getByRole("button", { name: "Zoom out", exact: true }).click();
  await expect(page.getByTestId("drawer-zoom")).toHaveText("12 bars");
  await seekTo(page, 0.3);
  const at = (await engine(page)).a;
  const wave = page.getByTestId("large-player-detail");
  const box = (await wave.boundingBox())!;
  await wave.click({ position: { x: box.width * 0.75, y: 60 } });
  await expect.poll(async () => (await engine(page)).a).toBeGreaterThan(at + 0.5);
  const resize = page.getByRole("separator", { name: "Waveform height" });
  await resize.focus();
  await page.keyboard.press("ArrowDown");
  await expect(resize).toHaveAttribute("aria-valuenow", "260");
  await page.reload();
  // The open preference survives, but an empty deck collapses the detail well.
  await expect(page.getByRole("button", { name: "Hide detail waveform" })).toHaveAttribute("aria-expanded", "true");
  await expect(drawer(page)).toHaveAttribute("data-wave-collapsed", "empty");
  await titles(page).nth(3).dblclick();
  await expect(drawer(page)).toBeVisible();
  await expect(resize).toHaveAttribute("aria-valuenow", "260");
  await page.keyboard.press("Escape");
  await expect(drawer(page)).toHaveCount(0);
  await page.keyboard.press("Alt+w");
  await expect(drawer(page)).toBeVisible();
  await page.getByRole("tab", { name: "Intake" }).click();
  await expect(drawer(page)).toHaveCount(0);
  await page.getByRole("tab", { name: "Library" }).click();
  await expect(drawer(page)).toBeVisible();
});

test("tree width supports dragging, keys, reset and persistence", async ({ page }) => {
  await load(page);
  const edge = page.getByRole("separator", { name: "Tree width" });
  await edge.focus();
  await page.keyboard.press("End");
  await expect(edge).toHaveAttribute("aria-valuenow", "420");
  await page.keyboard.press("ArrowLeft");
  await expect(edge).toHaveAttribute("aria-valuenow", "400");
  await page.reload();
  await expect(edge).toHaveAttribute("aria-valuenow", "400");
  await edge.dblclick();
  await expect(edge).toHaveAttribute("aria-valuenow", "186");
  const box = (await edge.boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + 50);
  await page.mouse.down();
  await page.mouse.move(box.x + 120, box.y + 50);
  await page.mouse.up();
  expect(Number(await edge.getAttribute("aria-valuenow"))).toBeGreaterThan(280);
  await page.setViewportSize({ width: 640, height: 800 });
  await expect(edge).toBeHidden();
});

test("visible deck controls hold CUE to preview and keep playback across drawer toggles", async ({ page }) => {
  await load(page);
  const cue = page.getByRole("button", { name: "Cue", exact: true });
  expect((await cue.boundingBox())!.height).toBeGreaterThanOrEqual(40);
  await cue.focus();
  await page.keyboard.press("Enter");
  await page.keyboard.down("Enter");
  await expect(pauseButton(page)).toBeVisible();
  await page.keyboard.up("Enter");
  await expect(playButton(page)).toBeVisible();
  await page.getByRole("button", { name: "Hide detail waveform" }).click();
  await playButton(page).click();
  await page.getByRole("button", { name: "Show detail waveform" }).click();
  await expect(pauseButton(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(pauseButton(page)).toBeVisible();
});

test("drawer drag scrubs, grid edits use the shared path, and protection still refuses them", async ({ page }) => {
  await load(page, "?writable=1");
  await expect(drawer(page)).toBeVisible();
  await seekTo(page, 0.3);
  const before = (await engine(page)).a;
  const box = (await page.getByTestId("large-player-detail").boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + 80);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width / 2 + 120, box.y + 80, { steps: 8 });
  await page.mouse.up();
  await expect.poll(async () => (await engine(page)).a).toBeLessThan(before - 0.5);
  const later = drawer(page).getByRole("button", { name: "Shift the grid later" });
  await expect(later).toBeEnabled();
  const writes = () => page.evaluate(() => (window as unknown as { __gridWrites: () => number }).__gridWrites());
  const written = await writes();
  await later.click();
  await expect.poll(writes).toBeGreaterThan(written);
  await page.evaluate(() => {
    const p = JSON.parse(localStorage.getItem("rbl.preferences")!);
    p.advanced.protectLibrary = true;
    localStorage.setItem("rbl.preferences", JSON.stringify(p));
  });
  await page.reload();
  await titles(page).nth(3).dblclick();
  await expect(later).toBeDisabled();
});

test("drawer stays within a narrow window and its shortcut leaves search alone", async ({ page }) => {
  await page.setViewportSize({ width: 436, height: 700 });
  await load(page);
  await expect(drawer(page)).toBeVisible();
  const wave = (await page.getByTestId("large-player-detail").boundingBox())!;
  expect(wave.x + wave.width).toBeLessThanOrEqual(437);
  await expect(titles(page).first()).toBeInViewport();
  await expect(page.getByRole("button", { name: "Hide detail waveform" })).toBeInViewport();
  await expect(drawer(page).getByRole("button", { name: "Shift the grid later" })).toBeInViewport();
  const search = page.getByRole("textbox", { name: "Filter text" });
  await search.focus();
  await page.keyboard.press("Alt+w");
  await expect(drawer(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(drawer(page)).toBeVisible();
});
