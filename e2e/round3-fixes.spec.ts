/**
 * What the third round of test users still tripped on, in the view shell
 * (each test is the reproduction of one finding, then its fix):
 *
 * 1. Grid controls that are off say why beside them, with the button that
 *    lifts the reason (a locked grid unlocks; Library Protection opens
 *    Preferences).
 * 2. Intake's "needs" names each missing thing, the grid can be marked
 *    checked, and a tag save says nothing about a Tag schema.
 * 3. A click on one of several selected rows, or a press that travels,
 *    never opens the title's editor.
 * 4. Controls the DJ is about to click do not move: the Stick's playlist
 *    checkboxes, Intake's proposals, the Track Filter's open choices.
 * 5. Review's Field menu keeps one order, and Why says who proposed what.
 * 6. The Track Filter's Energy levels: one click a level, a second a range,
 *    said in words, and a third click outside stretches it.
 * 7. "First beat" jumps to the grid's first downbeat, with its key on it.
 * 8. The whole-interface scale is found from the palette and Preferences.
 *
 * `SHOTS_DIR` set, each test also saves a picture of its fixed state.
 */
import { expect, test, type Locator, type Page } from "@playwright/test";

import { engine, FOURTH_ROW_ID, load, open, player, seedShell, seekTo, titles } from "./compactPlayer";

// The window the test users drove.
test.use({ viewport: { width: 1600, height: 1000 } });

const tab = (page: Page, name: string) => page.getByRole("tablist", { name: "Views" }).getByRole("tab", { name });
const drawer = (page: Page) => page.getByRole("region", { name: "Detail waveform" });
const gridGroup = (page: Page) => player(page).getByRole("group", { name: "Beat grid" });
const reason = (page: Page) => gridGroup(page).getByTestId("grid-off-reason");
const queue = (page: Page) => page.getByRole("listbox", { name: "Intake queue" });
const panel = (page: Page) => page.getByRole("region", { name: "Track" });
const bar = (page: Page) => page.getByRole("search", { name: "Track Filter" });
const hook = <T,>(page: Page, name: string, ...args: unknown[]) =>
  page.evaluate(([n, a]) => (window as unknown as Record<string, (...x: unknown[]) => T>)[n]!(...a), [name, args] as const);

async function shot(page: Page, name: string): Promise<void> {
  if (process.env.SHOTS_DIR) await page.screenshot({ path: `${process.env.SHOTS_DIR}/${name}.png` });
}

const top = async (target: Locator) => (await target.boundingBox())!.y;

test.describe("1: grid controls say why they are off", () => {
  test("a locked grid says so beside the controls and unlocks from there, in the drawer and in Intake", async ({ page }) => {
    await load(page, `?writable=1&grids=${FOURTH_ROW_ID}:locked`);
    await page.getByRole("button", { name: "Show detail waveform" }).click();
    const double = gridGroup(page).getByRole("button", { name: "Double grid BPM" });
    await expect(double).toBeDisabled();
    await expect(reason(page)).toContainText("Grid is checked and locked");
    await expect(double).toHaveAttribute("title", "Grid is checked and locked");
    await shot(page, "1-locked-grid-drawer");

    // The same row, and the same sentence, under Intake's large player.
    await tab(page, "Intake").click();
    await expect(reason(page)).toContainText("Grid is checked and locked");
    await shot(page, "1-locked-grid-intake");
    const bpm = gridGroup(page).getByTestId("intake-grid-bpm");
    const before = Number(await bpm.inputValue());
    await reason(page).getByRole("button", { name: "Unlock to edit" }).click();
    await expect(reason(page)).toHaveCount(0);
    await expect(double).toBeEnabled();
    await double.click();
    await expect.poll(async () => Number(await bpm.inputValue())).toBeCloseTo(before * 2, 1);
    await shot(page, "1-unlocked-and-doubled");
  });

  test("Library Protection is named, with the way to turn it off", async ({ page }) => {
    await page.addInitScript(() => localStorage.setItem("rbl.preferences", JSON.stringify({
      advanced: { protectLibrary: true }, view: { viewShell: true, libraryWaveformOpen: true },
    })));
    await page.goto("/?writable=1");
    await expect(page.getByTestId("browser-title")).toContainText("Tracks)");
    await titles(page).nth(3).dblclick();
    await expect(drawer(page)).toBeVisible();
    await expect(gridGroup(page).getByRole("button", { name: "Shift the grid later" })).toBeDisabled();
    await expect(reason(page)).toContainText("Library Protection is on");
    await shot(page, "1-library-protection");
    await reason(page).getByRole("button", { name: "Turn off in Preferences" }).click();
    await expect(page.getByRole("dialog", { name: "Preferences" })).toBeVisible();
  });

  test("with nothing loaded the row says so; a track without a grid says that", async ({ page }) => {
    await seedShell(page);
    await page.goto(`/?writable=1&grids=${FOURTH_ROW_ID}:none`);
    await expect(page.getByTestId("browser-title")).toContainText("Tracks)");
    await tab(page, "Intake").click();
    await expect(reason(page)).toContainText("No track is loaded");
    await tab(page, "Library").click();
    await titles(page).nth(3).dblclick();
    await tab(page, "Intake").click();
    await expect(reason(page)).toContainText("This track has no beat grid");
    await shot(page, "1-no-grid");
  });
});

test.describe("2: what Intake still needs", () => {
  async function openIntake(page: Page, query = "?writable=1"): Promise<void> {
    await seedShell(page);
    await page.goto(`/${query}`);
    await expect(page.getByTestId("shell")).toBeVisible({ timeout: 20_000 });
    await tab(page, "Intake").click();
    await expect(queue(page).getByRole("option").first()).toBeVisible();
  }

  test("each missing thing is named, the rule is said in one line, and the grid can be marked checked", async ({ page }) => {
    await openIntake(page);
    await queue(page).getByRole("option").first().click();
    const needs = panel(page).getByTestId("intake-panel-needs");
    await expect(needs).toHaveText(/^needs .*grid check$/);
    await expect(needs).not.toHaveText(/everything|\btags\b/);
    await expect(panel(page).getByTestId("intake-needs-rule")).toHaveText(/Energy, a tag in each ◆ column, a hot cue and a checked grid/);
    await shot(page, "2-needs-named");

    const checked = gridGroup(page).getByTestId("grid-checked");
    await expect(checked).toHaveText("Mark grid checked");
    await checked.click();
    await expect(checked).toHaveText("✓ Grid checked");
    await expect(checked).toHaveAttribute("aria-pressed", "true");
    await expect(needs).not.toHaveText(/grid check/);
    await shot(page, "2-grid-checked");
  });

  test("saving tags in a Library without a Tag schema says only that they are saved", async ({ page }) => {
    await openIntake(page);
    await queue(page).getByRole("option").first().click();
    const off = page.getByTestId("intake-tags").getByRole("group").first().locator('button[data-tag][aria-pressed="false"]').first();
    await off.click();
    await expect(page.getByTestId("status-line").getByText("Tags saved.", { exact: true })).toBeVisible();
    await expect(page.getByText(/Tag schema|separate record|No such file/)).toHaveCount(0);
    await shot(page, "2-tags-saved");
  });
});

test.describe("3: selecting is not editing", () => {
  const editor = (page: Page) => page.getByRole("grid").getByRole("textbox");

  test("a click on one of several selected rows chooses it and opens no editor; a click on the one selected row still edits", async ({ page }) => {
    await open(page, "?writable=1");
    await titles(page).nth(1).click();
    await titles(page).nth(4).click({ modifiers: ["Shift"] });
    await expect(page.locator('[role="row"][data-selected]')).toHaveCount(4);
    // An ordinary click on a selected title: the row is chosen, nothing is edited.
    await titles(page).nth(3).click();
    await expect(page.locator('[role="row"][data-selected]')).toHaveCount(1);
    await page.waitForTimeout(600);
    await expect(editor(page)).toHaveCount(0);
    await shot(page, "3-click-selects");
    // The deliberate gesture is unchanged: a click on the one selected row's title.
    await titles(page).nth(3).click();
    await expect(editor(page)).toBeVisible();
    await page.keyboard.press("Escape");
  });

  test("a press on the selected row's title that travels is a drag, never an edit", async ({ page }) => {
    await open(page, "?writable=1");
    await titles(page).nth(2).click();
    await page.waitForTimeout(450);
    // The click the real window delivers after its own (native) drag: down
    // here, up thirty pixels away, on the same cell.
    await titles(page).nth(2).evaluate((cell) => {
      const box = cell.getBoundingClientRect();
      const at = (type: string, dx: number) => new MouseEvent(type, {
        bubbles: true, cancelable: true, button: 0, detail: 1,
        clientX: box.left + 20 + dx, clientY: box.top + box.height / 2,
      });
      cell.dispatchEvent(at("mousedown", 0));
      cell.dispatchEvent(at("mouseup", 30));
      cell.dispatchEvent(at("click", 30));
    });
    await page.waitForTimeout(600);
    await expect(editor(page)).toHaveCount(0);
  });
});

test.describe("4: controls do not move under the pointer", () => {
  test("ticking a playlist in the Stick view leaves the other checkboxes where they were", async ({ page }) => {
    await open(page);
    await tab(page, "Stick").click();
    const view = page.getByTestId("stick-view");
    await expect(view.getByTestId("stick-name")).toBeVisible();
    await view.getByRole("button", { name: /^Choose playlists/ }).click();
    const rows = view.getByTestId("stick-choose").locator("label").filter({ hasNotText: "(folder" });
    const second = rows.nth(1).getByRole("checkbox");
    const before = await second.boundingBox();
    await rows.nth(0).getByRole("checkbox").check();
    // The preview has arrived, with its lines and notes.
    await expect(view.getByTestId("stick-summary")).toBeVisible();
    await expect(view.getByTestId("stick-playlist-disposition")).toBeVisible();
    expect(await second.boundingBox()).toEqual(before);
    await second.check();
    await expect(view.getByTestId("stick-selection-count")).toContainText("2 playlists");
    expect(await second.boundingBox()).toEqual(before);
    await shot(page, "4-stick-chooser-above-preview");
  });

  test("accepting a proposed title in Intake shows it at once and leaves the artist's proposal where it was", async ({ page }) => {
    await seedShell(page);
    await page.goto("/?proposals");
    await expect(page.getByTestId("shell")).toBeVisible({ timeout: 20_000 });
    await tab(page, "Intake").click();
    await queue(page).getByRole("option").first().click();
    const title = panel(page).getByRole("list", { name: "Proposed Title" }).getByRole("button").first();
    const artist = panel(page).getByRole("list", { name: "Proposed Artist" }).getByRole("button").first();
    await expect(title).toBeVisible();
    await expect(artist).toBeVisible();
    // The player above has drawn its control row (loaded on demand): the panel is where it stays.
    await expect(gridGroup(page)).toBeVisible();
    const proposed = (await title.locator("span").nth(1).innerText()).trim();
    const before = await artist.boundingBox();
    // The queue's next read is held: the field must not wait for it.
    await hook(page, "__holdIntakeReads");
    await title.click();
    await expect(panel(page).getByRole("textbox", { name: "Title" })).toHaveValue(proposed);
    await hook(page, "__releaseIntakeReads");
    await expect(panel(page).getByTestId("intake-proposal-settled-title")).toContainText("Accepted");
    await expect(panel(page).getByRole("textbox", { name: "Title" })).toHaveValue(proposed);
    expect(await artist.boundingBox()).toEqual(before);
    await shot(page, "4-intake-proposal-accepted");
  });

  test("picking in the Track Filter leaves the open choices where they were", async ({ page }) => {
    await open(page, "?writable=1&filterFixture=1");
    const situation = bar(page).getByRole("button", { name: /^Situation/ });
    await situation.click();
    const choices = bar(page).getByRole("group", { name: "Situation tags" }).getByRole("button");
    const second = choices.nth(1);
    const before = await top(second);
    // The first pick brings the summary line; the choices stay put.
    await choices.nth(0).click();
    await expect(bar(page).getByLabel("Chosen filters")).toContainText("Situation");
    expect(await top(second)).toBe(before);
    await shot(page, "4-filter-choices-stay");
  });
});

test.describe("5: Review", () => {
  async function openReview(page: Page): Promise<Locator> {
    await seedShell(page);
    await page.goto("/?writable&proposals");
    await page.getByRole("tab", { name: /^Review/ }).click();
    const view = page.getByTestId("review-view");
    await expect(view.locator("[role=row][data-fact]").first()).toBeVisible();
    return view;
  }
  const FIXED = ["Energy", "Prep colour", "Title", "Artist", "Tag"];
  const fields = async (page: Page) =>
    (await page.getByRole("combobox", { name: "Review field" }).locator("option").allInnerTexts()).slice(1);

  test("the Field menu lists its fields in one fixed order, before and after decisions", async ({ page }) => {
    const view = await openReview(page);
    const first = await fields(page);
    expect(first.length).toBeGreaterThan(1);
    expect(first).toEqual(FIXED.filter((name) => first.includes(name)));
    // Deciding the first rows changes which field comes first in the queue, not in the menu.
    for (let n = 0; n < 3; n += 1) {
      await view.locator("[role=row][data-fact]:not([data-ghost])").first().getByRole("button", { name: /^Reject / }).click();
    }
    const after = await fields(page);
    expect(after).toEqual(FIXED.filter((name) => after.includes(name)));
  });

  test("Why says who proposed the value, how sure, and what it replaces", async ({ page }) => {
    const view = await openReview(page);
    const why = view.locator("[role=row][data-fact]").first().locator("[role=cell]").nth(6);
    await expect(why).toHaveText(/^\S+ suggested this at \d\.\d\d · (your value is empty|replaces “.+”)/);
    await expect(view.getByText("waits for you")).toHaveCount(0);
    await shot(page, "5-review-why");
  });
});

test.describe("6: the Track Filter's Energy range", () => {
  test("one click is a level, a second a range, a third outside stretches it; the pick is said in words and Any resets", async ({ page }) => {
    await open(page, "?writable=1&filterFixture=1");
    const group = bar(page).getByRole("group", { name: "Energy filter", exact: true });
    const level = (n: number) => group.getByRole("button", { name: `Energy ${n}`, exact: true });
    const said = group.getByTestId("energy-range");
    const after = bar(page).getByRole("button", { name: /^Prep colour/ });
    const before = await after.boundingBox();
    await expect(said).toHaveText("");
    await level(1).click();
    await expect(said).toHaveText("1 only");
    await level(2).click();
    await expect(said).toHaveText("1 to 2");
    await level(3).click();
    await expect(said).toHaveText("1 to 3");
    for (const n of [1, 2, 3]) await expect(level(n)).toHaveAttribute("aria-pressed", "true");
    await expect(level(4)).toHaveAttribute("aria-pressed", "false");
    // The words take a slot of their own: nothing after them moved.
    expect(await after.boundingBox()).toEqual(before);
    await shot(page, "6-energy-range");
    await group.getByRole("button", { name: "Any Energy", exact: true }).click();
    await expect(said).toHaveText("");
    for (const n of [1, 2, 3]) await expect(level(n)).toHaveAttribute("aria-pressed", "false");
  });
});

test.describe("7: first beat", () => {
  test("First beat, by its button and its key, puts the head on the grid's first downbeat", async ({ page }) => {
    await load(page, "?writable=1");
    await page.getByRole("button", { name: "Show detail waveform" }).click();
    const first = gridGroup(page).getByTestId("grid-first-beat");
    await expect(first).toContainText("First beat");
    await expect(first.locator("kbd")).toHaveText("U");
    await seekTo(page, 0.5);
    await expect.poll(async () => (await engine(page)).a).toBeGreaterThan(5);
    await first.click();
    await expect.poll(async () => Math.abs((await engine(page)).a)).toBeLessThan(0.05);
    await shot(page, "7-first-beat");
    await seekTo(page, 0.4);
    await expect.poll(async () => (await engine(page)).a).toBeGreaterThan(5);
    await page.getByTestId("shell-player").getByRole("button", { name: "Cue", exact: true }).focus();
    await page.keyboard.press("u");
    await expect.poll(async () => Math.abs((await engine(page)).a)).toBeLessThan(0.05);
  });
});

test.describe("8: interface scale", () => {
  const palette = (page: Page) => page.getByRole("dialog", { name: "Command palette" });
  const results = (page: Page) => palette(page).getByRole("listbox", { name: "Actions" });

  test("the palette finds it by scale, zoom, size, bigger, smaller and text size, with its keys", async ({ page }) => {
    await open(page);
    await page.keyboard.press("ControlOrMeta+Shift+P");
    await expect(palette(page)).toBeVisible();
    const search = palette(page).getByRole("combobox", { name: "Search actions" });
    for (const word of ["scale", "zoom", "size", "text size", "bigger", "smaller"]) {
      await search.fill(word);
      await expect(results(page).getByRole("option", { name: /Interface scale/ }).first(), word).toBeVisible();
    }
    await search.fill("interface scale");
    await expect(results(page).getByRole("option", { name: /Interface scale: Larger/ })).toContainText(/(ctrl|command) \+ =/i);
    await expect(results(page).getByRole("option", { name: /Interface scale: Smaller/ })).toContainText(/(ctrl|command) \+ -/i);
    await shot(page, "8-palette-scale");
  });

  test("Preferences › View has an Interface scale control its search finds, and the keys are in the Keyboard pane", async ({ page }) => {
    await open(page);
    await hook(page, "__menu", "settings");
    const dialog = page.getByRole("dialog", { name: "Preferences" });
    await expect(dialog).toBeVisible();
    const section = dialog.getByRole("region", { name: "Interface scale" });
    await expect(section).toBeVisible();
    await expect(section.getByTestId("interface-scale-value")).toHaveText("100%");
    await section.getByRole("button", { name: "Larger", exact: true }).click();
    await expect(section.getByTestId("interface-scale-value")).toHaveText("110%");
    await section.getByRole("button", { name: "Reset to 100%", exact: true }).click();
    await expect(section.getByTestId("interface-scale-value")).toHaveText("100%");
    for (const word of ["scale", "zoom", "text size", "bigger"]) {
      await dialog.getByRole("searchbox", { name: "Search preferences" }).fill(word);
      await expect(section, word).toBeVisible();
    }
    await shot(page, "8-preferences-scale");
    // A search that matches nothing on the page says so.
    await dialog.getByRole("searchbox", { name: "Search preferences" }).fill("zzzz");
    await expect(dialog.getByTestId("preferences-nothing-found")).toBeVisible();
    await dialog.getByRole("searchbox", { name: "Search preferences" }).fill("");
    await dialog.getByRole("tab", { name: "Keyboard" }).click();
    await dialog.getByRole("button", { name: "View", exact: true }).click();
    await expect(dialog.getByText("Larger Interface")).toBeVisible();
    await expect(dialog.getByText("Smaller Interface")).toBeVisible();
  });
});
