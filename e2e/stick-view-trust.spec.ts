import { expect, test, type Page } from "@playwright/test";
import { open } from "./compactPlayer";

const DJ = "/Volumes/DJ STICK";
const view = (page: Page) => page.getByTestId("stick-view");
const tab = (page: Page) => page.getByRole("tab", { name: "Stick", exact: false });
async function hook(page: Page, name: string, ...args: unknown[]) {
  return page.evaluate(([name, args]) => (window as unknown as Record<string, (...args: unknown[]) => unknown>)[name]!(...args), [name, args] as const);
}
async function ready(page: Page) {
  await tab(page).click();
  await expect(view(page).getByTestId("stick-name")).toHaveText("DJ STICK");
  await view(page).getByTestId("stick-choose").getByRole("checkbox", { name: "Melodic Vox", exact: true }).check();
  await view(page).getByRole("textbox", { name: "Type DJ STICK to unlock it" }).fill("DJ STICK");
  await view(page).getByRole("button", { name: "Unlock DJ STICK", exact: true }).click();
  await expect(view(page).getByTestId("stick-load")).toBeEnabled();
}
async function load(page: Page) {
  await view(page).getByTestId("stick-load").focus();
  await page.keyboard.down("l");
  await page.waitForTimeout(2200);
  await page.keyboard.up("l");
}

// Optional external artifact directory, never checked into the repository.
async function shot(page: Page, name: string) {
  if (process.env.STICK_SHOTS) await page.screenshot({ path: `${process.env.STICK_SHOTS}/${name}.png` });
}
test.use({ viewport: { width: 1600, height: 1000 }, deviceScaleFactor: 2 });

for (const origin of ["receipt", "tree"]) test(`a failed eject from the ${origin} refreshes every protection surface, preserves the receipt, and can be retried`, async ({ page }) => {
  await open(page);
  await ready(page);
  await load(page);
  await expect(view(page).getByTestId("stick-outcome")).toContainText("Loaded DJ STICK.");
  await hook(page, "__failStickEject", DJ, "Something went wrong inside wreckordbox. Device is busy.");
  if (origin === "receipt") await view(page).getByTestId("stick-eject").click();
  else await page.getByTestId("shell-tree").getByRole("button", { name: "Eject DJ STICK", exact: true }).click();
  await expect(view(page).getByTestId("stick-eject-failed")).toContainText("Loaded. DJ STICK could not be ejected: Device is busy.");
  await expect(view(page).getByTestId("stick-eject-failed")).toContainText("file manager before removing it");
  await expect(view(page).getByTestId("stick-protection")).toHaveText("Protected");
  await expect(page.getByTestId("shell-tree").getByRole("group", { name: "Stick DJ STICK" }).locator("[data-stick-protection]")).toHaveAttribute("data-stick-protection", "protected");
  await expect(page.getByRole("button", { name: "DJ STICK protected", exact: true })).toBeVisible();
  await expect(view(page).getByTestId("stick-safe-to-remove")).toHaveCount(0);
  await expect(view(page).getByTestId("stick-outcome")).toContainText("Loaded DJ STICK.");
  await shot(page, `failed-eject-${origin}`);
  await hook(page, "__failStickEject", DJ, null);
  await view(page).getByTestId("stick-eject-failed").getByRole("button", { name: "Retry eject", exact: true }).click();
  await expect(view(page).getByTestId("stick-safe-to-remove")).toHaveText("DJ STICK is safe to remove");
});

test("a marked folder finishes honestly without offering a physical eject", async ({ page }) => {
  await open(page);
  await hook(page, "__setStickFolder", DJ);
  await ready(page);
  await expect(view(page).getByTestId("stick-folder-destination")).toContainText("no physical device to eject");
  await load(page);
  await expect(view(page).getByTestId("stick-outcome")).toContainText(/in 1 playlist · 1 folder/);
  await expect(view(page).getByTestId("stick-folder-finished")).toContainText("no eject is needed");
  await expect(view(page).getByTestId("stick-protection")).toHaveText("Unlocked");
  await expect(view(page).getByTestId("stick-eject")).toHaveCount(0);
  await expect(view(page).getByTestId("stick-safe-to-remove")).toHaveCount(0);
  await shot(page, "folder-loaded");
});

test("existing Library playlists start checked; the preview explains keep, add and remove", async ({ page }) => {
  await open(page);
  const tracks = await hook(page, "__playlistTracks", "pl-0-0");
  await hook(page, "__setStickHolds", DJ, [{ id: "pl-0-0", name: "Melodic Vox", tracks }]);
  await tab(page).click();
  const chooser = view(page).getByTestId("stick-choose");
  await expect(chooser.getByRole("checkbox", { name: "Melodic Vox", exact: true })).toBeChecked();
  await expect(chooser.locator("label").filter({ hasText: "Melodic Vox" })).toContainText("on this Stick");
  await expect(view(page).getByTestId("stick-playlist-disposition")).toContainText("keep 1 already on this Stick · add 0 · remove 0");
  await chooser.getByRole("checkbox", { name: "Hardstyle", exact: true }).check();
  await expect(view(page).getByTestId("stick-playlist-disposition")).toContainText("keep 1 already on this Stick · add 1 · remove 0");
  await shot(page, "existing-playlists");
  await chooser.getByRole("checkbox", { name: "Melodic Vox", exact: true }).uncheck();
  await expect(view(page).getByTestId("stick-playlist-disposition")).toContainText("keep 0 already on this Stick · add 1 · remove 1");
  await expect(view(page).getByTestId("stick-summary")).toContainText("taken off the Stick: Melodic Vox");
  expect(await hook(page, "__stickWrites")).toEqual([]);
});

test("selecting a folder counts its playlists separately from folders", async ({ page }) => {
  await open(page);
  await tab(page).click();
  await view(page).getByTestId("stick-choose").getByRole("checkbox", { name: /folder: everything/ }).first().check();
  const chosen = await hook(page, "__stickLoadLastDryRun") as { playlists: string[] };
  expect(chosen.playlists).toHaveLength(1);
  await expect(view(page).getByRole("button", { name: /Choose playlists/ })).toContainText(/\([2-9] playlists · 1 folder\)/);
  await expect(view(page).getByTestId("stick-playlist-disposition")).toContainText(/keep 0 already on this Stick · add [2-9] · remove 0/);
});

for (const skin of ["system", "graphite", "midnight", "ember", "ultraviolet", "vinyl", "booth"]) {
  test(`copy progress stays readable with unknown and known totals in ${skin}`, async ({ page }) => {
    await open(page, "", { skin, loudStickLoad: true });
    await ready(page);
    await hook(page, "__holdStickLoads");
    await load(page);
    await hook(page, "__emitStickLoadTrack", DJ, 0, 0, "100003");
    const counter = view(page).getByTestId("stick-loud-percent");
    await expect(counter).toHaveText("In progress");
    await shot(page, `${skin}-unknown-progress`);
    await hook(page, "__emitStickLoadTrack", DJ, 12, 24, "100003");
    await expect(counter).toHaveText("50%");
    await expect(view(page).getByTestId("stick-loud")).toContainText("Copying 12 of 24");
    const colors = await counter.evaluate((el) => {
      const style = getComputedStyle(el);
      const rgb = (s: string) => s.match(/[\d.]+/g)!.slice(0, 3).map(Number).map((v) => { const n = v / 255; return n <= 0.04045 ? n / 12.92 : ((n + 0.055) / 1.055) ** 2.4; });
      const luminance = (s: string) => rgb(s).reduce((n, c, i) => n + c * [0.2126, 0.7152, 0.0722][i]!, 0);
      const a = luminance(style.color), b = luminance(style.backgroundColor);
      return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
    });
    expect(colors).toBeGreaterThanOrEqual(4.5);
    await shot(page, `${skin}-copy-progress`);
    await hook(page, "__releaseStickLoads");
  });
}
