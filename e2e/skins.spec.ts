/**
 * Skins (wbx-k5r): the window's colour roles as a named set, chosen in
 * Preferences > View > Color or from the command palette, applied at once
 * and kept. What is read back is the role custom properties as the shell's
 * root resolves them, and the grounds actually painted.
 */
import { expect, test, type Page } from "@playwright/test";

import { load, open } from "./compactPlayer";
import { audit, shortfalls } from "./lightAudit";
import { TOKYO_NIGHT, announce, rgb } from "./lightPalettes";
import { SKIN_IDS, SKINS } from "../src/lib/skins";

const shell = (page: Page) => page.getByTestId("shell");
const palette = (page: Page) => page.getByRole("dialog", { name: "Command palette" });

/** A role as the shell's root resolves it. */
const role = (page: Page, name: string) =>
  shell(page).evaluate((el, property) => getComputedStyle(el).getPropertyValue(property).trim().toLowerCase(), name);
const ground = (page: Page, testId: string) =>
  page.getByTestId(testId).evaluate((el) => getComputedStyle(el).backgroundColor);
const stored = (page: Page) =>
  page.evaluate(() => (JSON.parse(localStorage.getItem("rbl.preferences") ?? "{}") as { view?: { skin?: string } }).view?.skin);

async function runEntry(page: Page, query: string, name: string): Promise<void> {
  await page.keyboard.press("ControlOrMeta+Shift+P");
  await expect(palette(page)).toBeVisible();
  await palette(page).getByRole("combobox", { name: "Search actions" }).fill(query);
  await expect(palette(page).getByRole("listbox", { name: "Actions" }).getByRole("option").first()).toHaveAccessibleName(new RegExp(`^${name}`));
  await page.keyboard.press("Enter");
  await expect(palette(page)).toHaveCount(0);
}

async function preferencesColor(page: Page) {
  await runEntry(page, "Preferences", "Preferences");
  const dialog = page.getByRole("dialog", { name: "Preferences" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("tab", { name: "Color" }).click();
  return dialog;
}

test("with no skin chosen the shell is drawn as before: the stylesheet's own roles, no skin mark", async ({ page }) => {
  await open(page);
  await expect(page.locator("html")).not.toHaveAttribute("data-skin");
  expect(await role(page, "--role-working")).toBe("#1e1e1e");
  expect(await stored(page)).toBeUndefined();
});

test("a skin chosen in Preferences recolours the shell at once, is kept over a reload, and System gives the theme back", async ({ page }) => {
  await open(page);
  const dialog = await preferencesColor(page);
  const skins = dialog.getByRole("radiogroup", { name: "Skin" });
  await expect(skins.getByRole("radio")).toHaveCount(7);
  await expect(skins.getByRole("radio", { name: "System" })).toBeChecked();
  // Each skin shows a swatch of its own colours.
  await expect(skins.locator('[data-skin-choice="midnight"] [aria-hidden]').first()).toHaveCSS("background-color", rgb(SKINS.midnight.roles.working));

  await skins.getByRole("radio", { name: "Midnight" }).check({ force: true });
  // At once, behind the open window.
  await expect(page.locator("html")).toHaveAttribute("data-skin", "midnight");
  expect(await role(page, "--role-working")).toBe(SKINS.midnight.roles.working);
  expect(await role(page, "--role-accent")).toBe(SKINS.midnight.roles.accent);
  expect(await stored(page)).toBe("midnight");
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  expect(await ground(page, "shell-tree")).toBe(rgb(SKINS.midnight.roles.working));
  expect(await ground(page, "shell-top-bar")).toBe(rgb(SKINS.midnight.roles.panel));

  await page.reload();
  await expect(page.getByTestId("browser-title")).toContainText("Tracks)");
  await expect(page.locator("html")).toHaveAttribute("data-skin", "midnight");
  expect(await role(page, "--role-working")).toBe(SKINS.midnight.roles.working);

  const again = await preferencesColor(page);
  await expect(again.getByRole("radiogroup", { name: "Skin" }).getByRole("radio", { name: "Midnight" })).toBeChecked();
  await again.getByRole("radiogroup", { name: "Skin" }).getByRole("radio", { name: "System" }).check({ force: true });
  await expect(page.locator("html")).not.toHaveAttribute("data-skin");
  expect(await role(page, "--role-working")).toBe("#1e1e1e");
});

test("the palette has an entry per skin; choosing one applies it, and the one in force is greyed", async ({ page }) => {
  await open(page);
  await runEntry(page, "Skin: Ember", "Skin: Ember");
  await expect(page.locator("html")).toHaveAttribute("data-skin", "ember");
  expect(await role(page, "--role-working")).toBe(SKINS.ember.roles.working);
  expect(await stored(page)).toBe("ember");

  await runEntry(page, "Skin: Booth", "Skin: Booth");
  expect(await role(page, "--role-working")).toBe(SKINS.booth.roles.working);
  expect(await role(page, "--role-text")).toBe(SKINS.booth.roles.text);

  // The skin in force cannot be chosen again, and says why.
  await page.keyboard.press("ControlOrMeta+Shift+P");
  await palette(page).getByRole("combobox", { name: "Search actions" }).fill("Skin:");
  const options = palette(page).getByRole("listbox", { name: "Actions" }).getByRole("option");
  await expect(options).toHaveCount(7);
  await expect(options.filter({ hasText: "Skin: Booth" })).toHaveAttribute("aria-disabled", "true");
  await expect(options.filter({ hasText: "Skin: Booth" })).toContainText("Already the skin");
  await page.keyboard.press("Escape");

  await runEntry(page, "Skin: System", "Skin: System");
  await expect(page.locator("html")).not.toHaveAttribute("data-skin");
});

test("a light skin turns the shell light with readable ink; a skin stands over the desktop theme and System returns to it", async ({ page }) => {
  await open(page);
  await announce(page, { roles: TOKYO_NIGHT, font: null });
  expect(await role(page, "--role-working")).toBe(TOKYO_NIGHT.working);

  await runEntry(page, "Skin: Vinyl", "Skin: Vinyl");
  await expect(page.locator("html")).toHaveAttribute("data-theme-mode", "light");
  expect(await role(page, "--role-working")).toBe(SKINS.vinyl.roles.working);
  expect(await ground(page, "shell-tree")).toBe(rgb(SKINS.vinyl.roles.working));
  // The theme changing underneath does not show through the skin.
  await announce(page, { roles: { ...TOKYO_NIGHT, working: "#202020" }, font: null });
  expect(await role(page, "--role-working")).toBe(SKINS.vinyl.roles.working);

  await runEntry(page, "Skin: System", "Skin: System");
  await expect(page.locator("html")).toHaveAttribute("data-theme-mode", "dark");
  expect(await role(page, "--role-working")).toBe("#202020");
});

test("meaning colours are the same under every skin", async ({ page }) => {
  await open(page);
  const MEANING = [
    "--c-wave-low", "--c-wave-mid", "--c-wave-high", "--c-phrase-intro", "--c-cue-hot", "--c-comment-pink",
    "--c-comment-green", "--c-energy-0", "--c-energy-1", "--c-energy-3", "--c-energy-5", "--c-playhead",
  ];
  const read = () => shell(page).evaluate((el, names) => {
    const probe = document.createElement("i");
    el.append(probe);
    const found = names.map((name) => {
      probe.style.color = `var(${name})`;
      return getComputedStyle(probe).color;
    });
    probe.remove();
    return found;
  }, MEANING);
  const before = await read();
  for (const name of Object.values(SKINS).map((skin) => skin.name)) {
    await runEntry(page, `Skin: ${name}`, `Skin: ${name}`);
    expect(await read(), name).toEqual(before);
  }
});

const VIEWS = ["Library", "Intake", "Review", "Stick"] as const;

async function showView(page: Page, view: (typeof VIEWS)[number]): Promise<void> {
  const tab = page.getByRole("tablist", { name: "Views" }).getByRole("tab", { name: view });
  await tab.click();
  await expect(tab).toHaveAttribute("aria-selected", "true");
  if (view === "Intake") {
    const first = page.getByRole("listbox", { name: "Intake queue" }).getByRole("option").first();
    await expect(first).toBeVisible();
    if (await first.getAttribute("aria-selected") !== "true") await first.click();
    await expect(page.getByRole("region", { name: "Tags" }).getByRole("group").first()).toBeVisible();
  }
  if (view === "Review") {
    const review = page.getByTestId("review-view");
    await review.locator('[role="option"][data-low]').first().click();
    await expect(review.locator('[role="row"][data-low]').first()).toBeVisible();
  }
  if (view === "Stick") await expect(page.getByTestId("stick-view").getByTestId("stick-name")).toBeVisible();
}

for (const id of SKIN_IDS) {
  test(`under ${SKINS[id].name} every view's text and icons can be read on the ground behind them`, async ({ page }) => {
    test.setTimeout(120_000);
    await load(page, "", 3, { skin: id });
    await expect(page.locator("html")).toHaveAttribute("data-skin", id);
    await page.locator('[role="gridcell"][data-col="title"]').nth(1).click();
    for (const view of VIEWS) {
      await showView(page, view);
      const { seen } = await audit(shell(page));
      expect(seen.length, view).toBeGreaterThan(10);
      expect([...new Set(shortfalls(seen))], `${id} ${view}`).toEqual([]);
    }
  });
}
