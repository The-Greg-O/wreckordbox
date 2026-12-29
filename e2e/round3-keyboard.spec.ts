/**
 * What the keyboard-first tester of round 3 tripped on, in the view shell:
 *
 * 9.  An Energy key never changes a track silently: it acts only while the
 *     track list has the keyboard, and then the status line names the track
 *     and the change with Undo. The keys are shown where a DJ looks.
 * 10. Down or Enter leaves the Track Filter's Text field for the list;
 *     Escape comes back and then clears. A confirmation's focused button
 *     is the one drawn as focused and the one Enter presses; removing
 *     tracks from a playlist does not ask.
 * 11. An intelligent playlist has its own glyph in the tree, shows its rule
 *     above its list with "Edit rule", and can be chosen for a Stick load.
 * 12. A Library Protection refusal stays in the status line until it is
 *     dismissed; the palette turns protection on and off; the colour
 *     dropdowns in Preferences are drawn by the window.
 *
 * `SHOTS_DIR` set, each test also saves a picture of its fixed state.
 */
import { expect, test, type Locator, type Page } from "@playwright/test";

import { open, player, seekTo, titles } from "./compactPlayer";

test.use({ viewport: { width: 1600, height: 1000 } });

const tab = (page: Page, name: string) => page.getByRole("tablist", { name: "Views" }).getByRole("tab", { name });
const status = (page: Page) => page.getByTestId("status-line");
const rows = (page: Page) => page.getByRole("row").filter({ has: page.getByRole("gridcell") });
const energyOf = (row: Locator) => row.getByRole("radiogroup").getAttribute("aria-label");
const treeItem = (page: Page, name: string) => page.getByTestId("shell-tree").getByRole("treeitem").filter({ hasText: name }).first();
const palette = (page: Page) => page.getByRole("dialog", { name: "Command palette" });
const dialog = (page: Page) => page.getByRole("alertdialog");

async function shot(page: Page, name: string): Promise<void> {
  if (process.env.SHOTS_DIR) await page.screenshot({ path: `${process.env.SHOTS_DIR}/${name}.png` });
}

async function openPalette(page: Page, query: string): Promise<void> {
  await page.keyboard.press("ControlOrMeta+Shift+P");
  await expect(palette(page)).toBeVisible();
  await palette(page).getByRole("combobox", { name: "Search actions" }).fill(query);
}

test.describe("9: Energy keys are never silent", () => {
  test("Shift+digit changes nothing after a press on the player, and says so; in the list it names the track and offers Undo", async ({ page }) => {
    await open(page, "?writable=1");
    await titles(page).nth(3).dblclick();
    await expect(player(page).getByRole("button", { name: "Play", exact: true })).toBeEnabled();
    const row = rows(page).nth(3);
    const title = (await titles(page).nth(3).innerText()).trim();
    const before = await energyOf(row);
    const to = before === "Energy 1 of 5" ? 2 : 1;

    // The DJ is at the player: the key is not the list's.
    await seekTo(page, 0.5);
    await page.keyboard.press(`Shift+Digit${to}`);
    await expect(status(page)).toContainText("Nothing was changed");
    expect(await energyOf(row)).toBe(before);
    await shot(page, "9-energy-key-refused-at-player");

    // In the list it acts, and says what it did and how to take it back.
    await titles(page).nth(3).click();
    await page.keyboard.press(`Shift+Digit${to}`);
    await expect(row.getByRole("radiogroup")).toHaveAttribute("aria-label", `Energy ${to} of 5`);
    await expect(status(page)).toContainText(`Energy ${to} set on “${title}”`);
    await expect(status(page)).toContainText(/(Ctrl|Cmd)\+Z undoes it/);
    await shot(page, "9-energy-key-said-with-undo");
    await status(page).getByTestId("status-undo").click();
    await expect(row.getByRole("radiogroup")).toHaveAttribute("aria-label", before!);
  });

  test("the Energy heading says its keys; a key a view holds is not printed against a hot cue", async ({ page }) => {
    await open(page, "?writable=1");
    await expect(page.getByRole("columnheader", { name: /^Energy/ })).toHaveAttribute("title", /Shift\+1 to Shift\+5/);
    await titles(page).nth(3).dblclick();
    await expect(page.getByRole("region", { name: "Detail waveform" })).toBeVisible();
    // 1 to 5 are the views' with the shell on, so the pads have no keys to say.
    await expect(page.getByTestId("drawer-pad-keys")).toHaveText("Hot cues have no keys");
    await tab(page, "Intake").click();
    const pads = player(page).getByRole("group", { name: "Hot cue pads" });
    await expect(pads.getByRole("button", { name: "Hot cue A", exact: true }).locator("kbd")).toHaveCount(0);
    await expect(pads.getByRole("button", { name: "Hot cue A", exact: true })).toHaveAttribute("title", /no key/);
    await expect(pads.getByRole("button", { name: "Hot cue E", exact: true })).toHaveAttribute("title", /no key/);
    await shot(page, "9-pad-keys");
    await openPalette(page, "hot cue a");
    await expect(palette(page).getByRole("option", { name: /Set Hot Cue A/ }).first().locator("kbd")).toHaveCount(0);
    await page.keyboard.press("Escape");
    await openPalette(page, "energy 5");
    await expect(palette(page).locator('[data-entry="library-energy5"]')).toContainText(/shift \+ 5/i);
  });
});

test.describe("10: no keyboard traps", () => {
  test("from the filter text, Down goes to the first track and Enter loads it; Escape closes the drawer, returns, then clears", async ({ page }) => {
    await open(page, "?writable=1");
    await page.getByTestId("shell-tree").getByRole("treeitem", { name: /^All Tracks/ }).click();
    const wanted = (await titles(page).nth(5).innerText()).trim();
    await page.keyboard.press("ControlOrMeta+f");
    const text = page.getByRole("textbox", { name: "Filter text" });
    await expect(text).toBeFocused();
    await page.keyboard.type(wanted);
    await expect(titles(page).first()).toHaveText(wanted);
    await page.keyboard.press("ArrowDown");
    await expect(text).not.toBeFocused();
    await expect(rows(page).first()).toHaveAttribute("aria-selected", "true");
    await shot(page, "10-down-from-filter-text");
    // A beat, as a hand takes: the deck learns the list's cursor on the next render.
    await page.waitForTimeout(250);
    await page.keyboard.press("Enter");
    await expect(player(page).getByTestId("compact-player-title")).toHaveText(wanted);
    // With the drawer open, Escape closes it before returning to the filter.
    await titles(page).first().click();
    await text.focus();
    await page.keyboard.press("Enter");
    await expect(text).not.toBeFocused();
    const drawer = page.getByRole("region", { name: "Detail waveform" });
    await expect(drawer).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(drawer).toHaveCount(0);
    await page.keyboard.press("Escape");
    await expect(text).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(text).toHaveValue("");
  });

  test("a confirmation draws the focus on the button Enter presses; Tab moves to the other; Escape cancels", async ({ page }) => {
    await open(page, "?writable=1&realConfirm");
    const ask = async () => {
      await treeItem(page, "Hardstyle").click({ button: "right" });
      await page.getByRole("menu").getByRole("menuitem", { name: "Delete Playlist", exact: true }).click();
      await expect(dialog(page)).toBeVisible();
    };
    const outlined = (button: Locator) => button.evaluate((el) => getComputedStyle(el).outlineStyle !== "none");
    await ask();
    const buttons = dialog(page).getByRole("button");
    const safe = buttons.first();
    const acts = buttons.last();
    await expect(safe).toBeFocused();
    expect(await outlined(safe)).toBe(true);
    expect(await outlined(acts)).toBe(false);
    // The two edges are the same colour: only the focus tells them apart.
    expect(await acts.evaluate((el) => getComputedStyle(el).borderTopColor))
      .not.toBe(await safe.evaluate((el) => getComputedStyle(el).borderTopColor));
    await shot(page, "10-confirm-focus-on-cancel");
    await page.keyboard.press("Enter");
    await expect(dialog(page)).toHaveCount(0);
    await expect(treeItem(page, "Hardstyle")).toBeVisible();

    await ask();
    await page.keyboard.press("Escape");
    await expect(dialog(page)).toHaveCount(0);
    await expect(treeItem(page, "Hardstyle")).toBeVisible();

    await ask();
    await page.keyboard.press("Tab");
    await expect(acts).toBeFocused();
    expect(await outlined(acts)).toBe(true);
    await shot(page, "10-confirm-focus-on-ok");
    await page.keyboard.press("Tab");
    await expect(safe).toBeFocused();
    await page.keyboard.press("Tab");
    await page.keyboard.press("Enter");
    await expect(dialog(page)).toHaveCount(0);
    await expect(page.getByTestId("shell-tree").getByRole("treeitem", { name: "Hardstyle", exact: true })).toHaveCount(0);
  });

  test("removing tracks from a playlist does not ask, and says that Undo brings them back", async ({ page }) => {
    await open(page, "?writable=1");
    await expect(page.getByTestId("browser-title")).toContainText("Melodic Vox");
    const grid = page.getByRole("grid");
    const before = Number(await grid.getAttribute("aria-rowcount"));
    await titles(page).nth(2).click();
    await page.keyboard.press("Backspace");
    await expect(dialog(page)).toHaveCount(0);
    await expect.poll(async () => Number(await grid.getAttribute("aria-rowcount"))).toBe(before - 1);
    await expect(status(page)).toContainText(/Removed 1 track from this playlist; it stays in All Tracks · (Ctrl|Cmd)\+Z undoes it/);
    await shot(page, "10-remove-without-asking");
    await status(page).getByTestId("status-undo").click();
    await expect.poll(async () => Number(await grid.getAttribute("aria-rowcount"))).toBe(before);
  });
});

test.describe("11: intelligent playlists", () => {
  test("the tree marks one, its list shows the rule with Edit rule, and the Stick picker offers it", async ({ page }) => {
    await open(page, "?writable=1");
    const smart = treeItem(page, "Fresh 128s");
    await expect(smart.locator("[data-smart-glyph]")).toBeVisible();
    await expect(treeItem(page, "Hardstyle").locator("[data-smart-glyph]")).toHaveCount(0);
    await smart.click();
    const rule = page.getByTestId("smart-rule");
    await expect(rule).toContainText("Intelligent playlist");
    await expect(rule).toContainText("Rule:");
    await shot(page, "11-smart-rule-line");
    await rule.getByRole("button", { name: "Edit rule" }).click();
    await expect(page.getByRole("dialog", { name: "Edit the Intelligent Playlist" })).toBeVisible();
    await page.keyboard.press("Escape");

    await tab(page, "Stick").click();
    const view = page.getByTestId("stick-view");
    const step = view.getByRole("region", { name: "Step 2: choose playlists" });
    await expect(step.getByRole("button", { name: /Choose playlists/ })).toHaveAttribute("aria-expanded", "true");
    const offered = step.getByTestId("stick-choose").locator("label").filter({ hasText: "Fresh 128s" });
    await expect(offered).toContainText("intelligent: its tracks now");
    await offered.getByRole("checkbox").check();
    await expect(view.getByTestId("stick-summary").locator('[data-change="playlists"]')).toHaveText(/^1\s*playlist created$/);
    await shot(page, "11-smart-in-stick-picker");
  });
});

test.describe("12: Library Protection feedback", () => {
  async function openProtected(page: Page): Promise<void> {
    await page.addInitScript(() => {
      if (sessionStorage.getItem("r3-seeded")) return;
      sessionStorage.setItem("r3-seeded", "1");
      localStorage.setItem("rbl.preferences", JSON.stringify({ advanced: { protectLibrary: true }, view: { viewShell: true } }));
    });
    await page.goto("/?writable=1");
    await expect(page.getByTestId("browser-title")).toContainText("Tracks)");
  }

  test("a refused Energy key says so at once and the message stays until dismissed", async ({ page }) => {
    test.setTimeout(60_000);
    await openProtected(page);
    await titles(page).nth(2).click();
    await page.keyboard.press("Shift+Digit3");
    const refused = status(page).getByRole("alert");
    await expect(refused).toContainText("Editing is locked by Library Protection. Turn it off in Preferences to edit.");
    await expect(refused.getByRole("button", { name: "Open Preferences" })).toBeVisible();
    await shot(page, "12-protection-refusal-stays");
    // It used to vanish after ten seconds, under the pointer.
    await page.waitForTimeout(11_000);
    await expect(refused.getByRole("button", { name: "Open Preferences" })).toBeVisible();
    await refused.getByRole("button", { name: "Dismiss this message" }).click();
    await expect(status(page).getByRole("alert")).toHaveCount(0);
  });

  test("the palette turns Library Protection off and on, found by protect, lock and read-only", async ({ page }) => {
    await openProtected(page);
    await expect(status(page).getByRole("button", { name: "Library read-only" })).toBeVisible();
    for (const word of ["protect", "lock", "read-only"]) {
      await openPalette(page, word);
      await expect(palette(page).getByRole("option", { name: /Library Protection: Turn Off/ }), word).toBeVisible();
      await page.keyboard.press("Escape");
    }
    // With no backup, turning it off is asked about in Preferences: the palette lands on the switch.
    await openPalette(page, "library protection turn off");
    await shot(page, "12-palette-protection");
    await palette(page).getByRole("option", { name: /Library Protection: Turn Off/ }).click();
    const prefs = page.getByRole("dialog", { name: "Preferences", exact: true });
    await expect(prefs.getByRole("region", { name: "Library Protection" })).toBeVisible();
    await prefs.getByRole("tab", { name: "Backups", exact: true }).click();
    await prefs.getByRole("button", { name: "Create backup", exact: true }).click();
    await expect(prefs.getByText("Backup created.")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(prefs).toHaveCount(0);
    // With one, it is one step.
    await openPalette(page, "library protection turn off");
    await palette(page).getByRole("option", { name: /Library Protection: Turn Off/ }).click();
    await expect(status(page).getByRole("button", { name: "Library read-only" })).toHaveCount(0);
    await openPalette(page, "library protection turn on");
    await palette(page).getByRole("option", { name: /Library Protection: Turn On/ }).click();
    await expect(status(page).getByRole("button", { name: "Library read-only" })).toBeVisible();
  });

  test("the Done and Problem colour dropdowns in Preferences are drawn by the window, in its colours", async ({ page }) => {
    await open(page, "?writable=1");
    await openPalette(page, "library protection");
    await palette(page).locator('[data-entry="library-protection"]').click();
    const prefs = page.getByRole("dialog", { name: "Preferences" });
    const select = prefs.getByRole("combobox", { name: "Done colour" });
    await expect(select).toBeVisible();
    const look = await select.evaluate((el) => {
      const style = getComputedStyle(el);
      return { appearance: style.appearance, background: style.backgroundColor, colour: style.color };
    });
    expect(look.appearance).toBe("none");
    expect(look.background).not.toBe("rgb(255, 255, 255)");
    expect(look.background).not.toBe(look.colour);
    await select.scrollIntoViewIfNeeded();
    await shot(page, "12-preferences-colour-dropdowns");
  });
});
