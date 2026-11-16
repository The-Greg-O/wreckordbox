/**
 * Working on a copy of the Library (wbx-689), against the mock backend.
 *
 * - The first start (`?firstrun`) welcomes the DJ: what wreckordbox is, the
 *   Library's size and where the copy goes, the copy's rules in plain words,
 *   "Make a copy of my Library and start" and a quiet "Open my real Library
 *   instead (protected)".
 * - Copying shows its progress and can be cancelled; a failed copy says
 *   why and offers the choice again. Once the copy is open, "Open an
 *   assistant" is the next step, and the status line marks the copy.
 * - Opening the real Library instead leaves no marker and Protection on.
 * - With no rekordbox Library at all the welcome says so and offers to make
 *   one.
 * - The marker is always there while a copy is open; Preferences and the
 *   palette switch to the real Library (asked first), and "Make this copy
 *   my Library" is confirmed and takes the copy's rules away.
 */
import { expect, test, type Page } from "@playwright/test";

const welcome = (page: Page) => page.getByTestId("welcome");
const marker = (page: Page) => page.getByTestId("library-copy-marker");

/** Library Protection as Preferences shows it (Advanced › Browse), Preferences left as it was. */
async function protectionShown(page: Page): Promise<boolean> {
  const preferences = page.getByRole("dialog", { name: "Preferences" });
  if (await preferences.isVisible()) {
    await preferences.getByRole("tab", { name: "Advanced" }).click();
    await preferences.getByRole("tab", { name: "Browse", exact: true }).click();
    const protection = preferences.getByRole("switch", { name: "Protect library edit." });
    await expect(protection).toBeVisible();
    return protection.isChecked();
  }
  // The palette offers only the way it is not: "on" is greyed while it is on.
  await page.keyboard.press("ControlOrMeta+Shift+P");
  const palette = page.getByRole("dialog", { name: "Command palette" });
  await palette.getByRole("combobox", { name: "Search actions" }).fill("library protection");
  const on = palette.locator('[data-entry="library-protection-on"]');
  await expect(on).toBeVisible();
  const shown = (await on.getAttribute("aria-disabled")) === "true";
  await page.keyboard.press("Escape");
  await expect(palette).toHaveCount(0);
  return shown;
}

/** As `wreckordbox protection on|off` turns it, from outside the window. */
async function turnProtection(page: Page, on: boolean) {
  await page.waitForFunction(() => typeof (window as unknown as { __turnLibraryProtection?: unknown }).__turnLibraryProtection === "function");
  await page.evaluate((value) => (window as unknown as { __turnLibraryProtection: (on: boolean) => void }).__turnLibraryProtection(value), on);
}

async function open(page: Page, query: string, skin = "graphite") {
  page.on("pageerror", (error) => console.error(error.message));
  await page.addInitScript((skin) => {
    localStorage.setItem("rbl.preferences", JSON.stringify({ view: { viewShell: true, skin } }));
  }, skin);
  await page.goto(`/${query}`);
}

test("the first start offers a copy, shows its progress, opens it and offers an assistant", async ({ page }) => {
  await open(page, "?firstrun");
  await expect(welcome(page)).toBeVisible();
  await expect(welcome(page).getByRole("heading", { name: "Welcome to wreckordbox" })).toBeVisible();
  await expect(welcome(page)).toContainText("3.5 GB, in /Users/you/Library/Pioneer/rekordbox");
  await expect(welcome(page)).toContainText("/Users/you/Library/Application Support/wreckordbox/library-copy");
  await expect(welcome(page)).toContainText("Library Protection is off on the copy");
  await expect(welcome(page)).toContainText("Nothing outside the copy is written");
  await expect(welcome(page)).toContainText("use a spare stick");
  await expect(welcome(page).getByRole("button", { name: "Open my real Library instead (protected)" })).toBeVisible();
  // Escape does not dismiss it: nothing works before it is answered.
  await page.keyboard.press("Escape");
  await expect(welcome(page)).toBeVisible();

  await welcome(page).getByRole("button", { name: "Make a copy of my Library and start" }).click();
  await expect(welcome(page).getByRole("progressbar", { name: "Copying your Library" })).toBeVisible();
  await expect(page.getByTestId("welcome-progress")).toContainText(/of 3\.5 GB/);

  await expect(welcome(page).getByRole("button", { name: "Open an assistant" })).toBeVisible({ timeout: 10_000 });
  await expect(welcome(page)).toContainText("Your copy is open");
  await expect(marker(page)).toHaveText("Copy of your Library");
  await welcome(page).getByRole("button", { name: "Not now" }).click();
  await expect(welcome(page)).toHaveCount(0);
  await expect(page.getByTestId("shell")).toBeVisible();
  await expect(marker(page)).toBeVisible();
});

test("a cancelled copy goes back to the choice, and a failed one says why", async ({ page }) => {
  await open(page, "?firstrun&copyfails");
  const start = welcome(page).getByRole("button", { name: "Make a copy of my Library and start" });
  await start.click();
  await welcome(page).getByRole("button", { name: "Cancel" }).click();
  await expect(welcome(page).getByRole("alert")).toHaveText("The copy was cancelled. Nothing was kept.");
  await start.click();
  await expect(welcome(page).getByRole("alert")).toContainText("No space left on device", { timeout: 10_000 });
  await expect(start).toBeEnabled();
  await expect(marker(page)).toHaveCount(0);
});

test("opening the real Library instead shows no copy marker and turns its Protection on", async ({ page }) => {
  await open(page, "?firstrun");
  // The real Library's Protection was off from an earlier session.
  await turnProtection(page, false);
  await welcome(page).getByRole("button", { name: "Open my real Library instead (protected)" }).click();
  await expect(welcome(page)).toHaveCount(0);
  await expect(page.getByTestId("shell")).toBeVisible();
  await expect(marker(page)).toHaveCount(0);
  expect(await protectionShown(page)).toBe(true);
});

test("a chosen copy that is gone is never replaced by the real Library: the DJ is asked", async ({ page }) => {
  await open(page, "?copymissing");
  await expect(welcome(page).getByRole("heading", { name: "Your copy of the Library" })).toBeVisible();
  await expect(welcome(page)).toContainText("Your real Library was not opened in its place");
  await expect(welcome(page)).toContainText("/Users/you/Library/Application Support/wreckordbox/library-copy");
  await expect(welcome(page).getByRole("button", { name: "Make a new copy" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(welcome(page)).toBeVisible();
  await turnProtection(page, false);
  await welcome(page).getByRole("button", { name: "Open my real Library (protected)" }).click();
  await expect(welcome(page)).toHaveCount(0);
  await expect(page.getByTestId("shell")).toBeVisible();
  await expect(marker(page)).toHaveCount(0);
  expect(await protectionShown(page)).toBe(true);
});

test("a chosen copy that is gone can be made again", async ({ page }) => {
  await open(page, "?copymissing");
  await welcome(page).getByRole("button", { name: "Make a new copy" }).click();
  await expect(welcome(page).getByRole("button", { name: "Open an assistant" })).toBeVisible({ timeout: 10_000 });
  await expect(marker(page)).toHaveText("Copy of your Library");
});

test("the welcome names rekordboxAgent as safe to leave open", async ({ page }) => {
  await open(page, "?firstrun");
  await expect(welcome(page)).toContainText("rekordboxAgent, its helper in the menu bar, can stay open");
});

test("with no rekordbox Library the welcome says so and offers to make one", async ({ page }) => {
  await open(page, "?firstrun&nolibrary");
  await expect(welcome(page)).toContainText("There is no rekordbox Library on this computer");
  await welcome(page).getByRole("button", { name: "Create" }).click();
  await expect(welcome(page)).toHaveCount(0);
  await expect(page.getByTestId("shell")).toBeVisible();
});

test("an existing start is not welcomed", async ({ page }) => {
  await open(page, "");
  await expect(page.getByTestId("shell")).toBeVisible();
  await expect(welcome(page)).toHaveCount(0);
  await expect(marker(page)).toHaveCount(0);
});

test("the marker opens the copy's place in Preferences, and the palette switches to the real Library", async ({ page }) => {
  await open(page, "?librarycopy");
  await expect(marker(page)).toHaveText("Copy of your Library");
  await expect(marker(page)).toHaveAttribute("title", /Nothing outside the copy is written/);

  await page.keyboard.press("ControlOrMeta+Shift+P");
  const palette = page.getByRole("dialog", { name: "Command palette" });
  await palette.getByRole("combobox", { name: "Search actions" }).fill("switch to the copy");
  await expect(palette.getByRole("option", { name: /Switch to the copy/ })).toContainText("The copy is already open");
  await palette.getByRole("combobox", { name: "Search actions" }).fill("switch to my real");
  await page.keyboard.press("Enter");
  await expect.poll(() => page.evaluate(() => (window as unknown as { __confirmed?: string[] }).__confirmed ?? []))
    .toContainEqual(expect.stringContaining("Switch to your real Library?"));
  await expect(marker(page)).toHaveCount(0);
  expect(await protectionShown(page), "the real Library opens protected").toBe(true);
});

test("while the copy is open Database management switches nothing and says where to switch", async ({ page }) => {
  await open(page, "?librarycopy&drivelibrary");
  await marker(page).click();
  const preferences = page.getByRole("dialog", { name: "Preferences" });
  const database = preferences.getByRole("region", { name: "Database management" });
  await expect(database).toContainText("To work on your real Library, use “Switch to my real Library” above.");
  await expect(database.getByRole("combobox", { name: "Select a drive" })).toBeDisabled();
});

test("the old layout's status bar marks the copy too", async ({ page }) => {
  page.on("pageerror", (error) => console.error(error.message));
  await page.addInitScript(() => {
    localStorage.setItem("rbl.preferences", JSON.stringify({ view: { viewShell: false } }));
  });
  await page.goto("/?librarycopy");
  await expect(marker(page)).toHaveText("Copy of your Library");
  await marker(page).click();
  await expect(page.getByRole("dialog", { name: "Preferences" }).getByRole("region", { name: "Copy of your Library" })).toBeVisible();
});

test("Preferences shows the copy and makes it the DJ's Library once confirmed", async ({ page }) => {
  await open(page, "?librarycopy");
  await marker(page).click();
  const preferences = page.getByRole("dialog", { name: "Preferences" });
  const section = preferences.getByRole("region", { name: "Copy of your Library" });
  await expect(section).toBeVisible();
  await expect(section).toContainText("You are working on a copy of your Library");
  await expect(section).toContainText("use a spare stick");
  await expect(section.getByRole("button", { name: "Switch to my real Library" })).toBeVisible();

  await section.getByRole("button", { name: "Make this copy my Library…" }).click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __confirmed?: string[] }).__confirmed ?? []))
    .toContainEqual(expect.stringContaining("rekordbox does not see it"));
  await expect(section).toContainText("is yours now");
  await expect(section.getByRole("button", { name: "Switch to my rekordbox Library" })).toBeVisible();
  await expect(marker(page)).toHaveText("wreckordbox Library");
  await expect(marker(page)).toHaveAttribute("data-copy-rules", "off");
  expect(await protectionShown(page), "Protection is on once the copy is the DJ's").toBe(true);

  // Per Library: the real Library's turned off, then back to the copy, whose own stays on.
  await preferences.getByRole("tab", { name: "Advanced" }).click();
  await preferences.getByRole("tab", { name: "Database", exact: true }).click();
  await section.getByRole("button", { name: "Switch to my rekordbox Library" }).click();
  await expect(marker(page)).toHaveCount(0);
  await turnProtection(page, false);
  await section.getByRole("button", { name: "Switch to the wreckordbox Library" }).click();
  await expect(marker(page)).toHaveText("wreckordbox Library");
  expect(await protectionShown(page), "the copy keeps its own Protection").toBe(true);
});
