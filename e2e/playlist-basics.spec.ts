import { expect, test, type Page } from "@playwright/test";
import { enableViewShell } from "./helpers";

test.use({ baseURL: `http://localhost:${Number(process.env.E2E_PORT || 1420) + 1}`, actionTimeout: 5000 });
const rows = (page: Page) => page.getByTestId("track-scroll").locator('[role="row"][aria-selected]');
const playlist = (page: Page, name: string) => page.getByTestId("shell-tree").getByRole("group", { name: "Playlists", exact: true }).getByRole("treeitem", { name, exact: true });
const target = (page: Page) => page.getByRole("region", { name: "Second list" });
const targetRows = (page: Page) => target(page).locator('[role="row"][aria-selected]');
const status = (page: Page) => page.getByRole("contentinfo");
async function open(page: Page) {
  await enableViewShell(page);
  await page.goto('/?writable=1&filterFixture=1&realConfirm=1');
  await page.getByTestId("shell-tree").getByRole("treeitem", { name: "All Tracks", exact: true }).click();
  await expect(rows(page).first()).toBeVisible();
}
async function palette(page: Page, query: string) {
  await page.getByRole("button", { name: "Command palette" }).click();
  await page.getByRole("combobox", { name: "Search actions" }).fill(query);
}
async function second(page: Page) {
  await rows(page).first().locator('[data-col="title"]').click();
  await page.keyboard.press('ControlOrMeta+Backslash');
  await expect(target(page)).toBeVisible();
  await target(page).getByRole('combobox').selectOption({ label: 'CURRENT / Melodic Vox' });
  await expect(targetRows(page)).toHaveCount(18);
}
async function undo(page: Page) {
  await page.evaluate(() => (window as unknown as { __menu: (id: string) => void }).__menu('undo'));
  await expect(status(page)).toContainText('Edit undone.');
}
/**
 * A removal from a playlist is not asked about in the view shell: it is
 * made at once, and the status line says how many went, that they stay in
 * All Tracks, and that Undo brings them back, with an Undo button.
 */
async function removedWithoutAsking(page: Page, count: number) {
  await expect(page.getByRole('alertdialog')).toHaveCount(0);
  const said = count === 1 ? 'Removed 1 track from this playlist; it stays in All Tracks' : `Removed ${count} tracks from this playlist; they stay in All Tracks`;
  await expect(status(page)).toContainText(said);
  await expect(status(page)).toContainText(/(Ctrl|Cmd)\+Z undoes it\./);
  await expect(status(page).getByRole('button', { name: 'Undo', exact: true })).toBeVisible();
}

test('F33: the advertised second-list shortcut also works while search has focus', async ({ page }) => {
  await open(page);
  await page.getByRole("textbox", { name: "Filter text" }).focus();
  await page.keyboard.press('ControlOrMeta+Backslash');
  await expect(target(page)).toBeVisible();
  await page.keyboard.press('ControlOrMeta+Backslash');
  await expect(target(page)).toHaveCount(0);
});
for (const how of ['Delete', 'Backspace', 'menu']) {
  test(`F32: target ${how} removes from the playlist only and Undo restores it`, async ({ page }) => {
    await open(page); await second(page);
    const row = targetRows(page).first();
    await row.click();
    if (how === 'menu') {
      await row.click({ button: 'right' });
      await page.getByRole('menuitem', { name: 'Remove from Playlist', exact: true }).click();
    } else await page.keyboard.press(how);
    await removedWithoutAsking(page, 1);
    await expect(targetRows(page)).toHaveCount(17);
    await expect(rows(page)).toHaveCount(30);
    await undo(page);
    await expect(targetRows(page)).toHaveCount(18);
  });
}
test('main playlist Delete and Backspace preserve All Tracks and can be undone', async ({ page }) => {
  await open(page); await playlist(page, 'Melodic Vox').click();
  for (const key of ['Delete', 'Backspace']) {
    await rows(page).first().locator('[data-col="title"]').click();
    await page.keyboard.press(key); await removedWithoutAsking(page, 1);
    await expect(rows(page)).toHaveCount(17); await undo(page);
    await expect(rows(page)).toHaveCount(18);
  }
  await page.getByTestId('shell-tree').getByRole('treeitem', { name: 'All Tracks', exact: true }).click();
  await expect(rows(page)).toHaveCount(30);
});
for (const kind of ['Playlist', 'Folder']) {
  test(`F26: new ${kind} starts selected inline rename; Enter saves and Escape keeps default`, async ({ page }) => {
    await open(page);
    for (const save of [true, false]) {
      await page.getByTestId('shell-tree-playlists-heading').click({ button: 'right' });
      await page.getByRole('menuitem', { name: `Create New ${kind}`, exact: true }).click();
      const field = page.getByRole('textbox', { name: `Rename New ${kind.toLowerCase()}` });
      await expect(field).toBeFocused();
      expect(await field.evaluate((el: HTMLInputElement) => el.value.slice(el.selectionStart ?? 0, el.selectionEnd ?? 0))).toBe(`New ${kind.toLowerCase()}`);
      await field.fill('Opening set');
      await field.press(save ? 'Enter' : 'Escape');
      await expect(playlist(page, save ? 'Opening set' : `New ${kind.toLowerCase()}`)).toBeVisible();
    }
  });
}
test('F6: Shift+digits set Energy for the selection, undo together, and pips edit one row', async ({ page }) => {
  await open(page);
  await rows(page).nth(0).locator('[data-col="title"]').click();
  await rows(page).nth(1).locator('[data-col="title"]').click({ modifiers: ['Shift'] });
  await page.keyboard.press('Shift+5');
  await expect(rows(page).nth(0).getByRole('radiogroup')).toHaveAttribute('aria-label', 'Energy 5 of 5');
  await expect(rows(page).nth(1).getByRole('radiogroup')).toHaveAttribute('aria-label', 'Energy 5 of 5');
  await undo(page);
  await expect(rows(page).nth(0).getByRole('radiogroup')).toHaveAttribute('aria-label', 'Energy not set');
  await rows(page).nth(0).getByRole('radio', { name: 'Energy 4', exact: true }).click();
  await expect(rows(page).nth(0).getByRole('radiogroup')).toHaveAttribute('aria-label', 'Energy 4 of 5');
  await rows(page).nth(0).locator('[data-col="title"]').click();
  await page.keyboard.press('Shift+0');
  await expect(rows(page).nth(0).getByRole('radiogroup')).toHaveAttribute('aria-label', 'Energy not set');
});
test('F6: rating, stars and energy find usable Library commands; track menu offers Energy', async ({ page }) => {
  await open(page); await rows(page).first().locator('[data-col="title"]').click();
  for (const query of ['rating', 'stars', 'energy']) {
    await palette(page, query);
    const choice = page.locator('[data-entry="library-energy5"]');
    await expect(choice).toBeVisible();
    await choice.click();
    await expect(rows(page).first().getByRole('radiogroup')).toHaveAttribute('aria-label', 'Energy 5 of 5');
  }
  await rows(page).first().click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Energy (star rating)', exact: true }).hover();
  await page.getByRole('menuitem', { name: 'Energy 2', exact: true }).click();
  await expect(rows(page).first().getByRole('radiogroup')).toHaveAttribute('aria-label', 'Energy 2 of 5');
});
test('F11: Show information opens a panel and Adjust BPM/BeatGrid opens waveform grid controls', async ({ page }) => {
  await open(page);
  await rows(page).first().locator('[data-col="title"]').dblclick();
  await rows(page).first().click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Show information', exact: true }).click();
  await expect(page.getByRole('complementary', { name: 'Track information', exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Close track information' }).click();
  await palette(page, 'Adjust BPM');
  await page.getByRole('option', { name: /Adjust BPM\/BeatGrid/ }).first().click();
  await expect(page.getByRole('region', { name: 'Detail waveform' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Shift the grid earlier', exact: true })).toBeVisible();
});
test('F34: duplicate Skip button activates by Enter and click, with labels inside borders', async ({ page }) => {
  await open(page); await rows(page).first().locator('[data-col="title"]').dblclick(); await second(page);
  for (const how of ['key', 'click']) {
    await rows(page).nth(3).locator('[data-col="title"]').click();
    await page.keyboard.press('Enter');
    const dialog = page.getByRole('alertdialog', { name: 'Duplicate tracks' });
    const skip = dialog.getByRole('button', { name: 'Skip duplicates' });
    await expect(skip).toBeFocused();
    const fits = await skip.evaluate(el => el.scrollHeight <= el.clientHeight && el.scrollWidth <= el.clientWidth);
    if (how === 'key') await page.keyboard.press('Enter'); else await skip.click();
    await expect(dialog).toHaveCount(0);
    expect(fits).toBe(true);
    await expect(targetRows(page)).toHaveCount(18);
  }
});
test('F34: focused OK confirms folder deletion with Enter', async ({ page }) => {
  await open(page);
  await rows(page).first().locator('[data-col="title"]').dblclick();
  await playlist(page, 'CURRENT').click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Delete Folder', exact: true }).click();
  // Deleting a folder is still asked about: OK given the keyboard, then Enter.
  const ok = page.getByRole('alertdialog').getByRole('button', { name: 'OK', exact: true });
  await ok.focus(); await page.keyboard.press('Enter');
  await expect(page.getByRole('alertdialog')).toHaveCount(0);
  await expect(playlist(page, 'CURRENT')).toHaveCount(0);
});
test('F36: Escape closes the track menu before it clears the search', async ({ page }) => {
  await open(page);
  await page.getByRole("textbox", { name: "Filter text" }).fill('Bar 03');
  await expect(rows(page)).toHaveCount(1);
  await rows(page).first().click({ button: 'right' });
  await expect(page.getByRole('menu', { name: 'Track', exact: true })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('menu', { name: 'Track', exact: true })).toHaveCount(0);
  await expect(page.getByRole("textbox", { name: "Filter text" })).toHaveValue('Bar 03');
});

test('selected target rows remove together, and Library Protection refuses removal and Energy edits', async ({ page }) => {
  await open(page); await second(page);
  await targetRows(page).nth(0).click();
  await targetRows(page).nth(2).click({ modifiers: ['Shift'] });
  await expect(target(page).locator('[aria-selected="true"]')).toHaveCount(3);
  await page.keyboard.press('Delete'); await removedWithoutAsking(page, 3);
  await expect(targetRows(page)).toHaveCount(15);
  // Nothing left the collection: All Tracks still lists every track.
  await expect(rows(page)).toHaveCount(30);
  await undo(page); await expect(targetRows(page)).toHaveCount(18);
  await page.evaluate(() => (window as unknown as { __turnLibraryProtection: (on: boolean) => void }).__turnLibraryProtection(true));
  await targetRows(page).first().click();
  await page.keyboard.press('Backspace');
  await expect(status(page)).toContainText('Library Protection');
  await expect(targetRows(page)).toHaveCount(18);
  await expect(page.getByRole('alertdialog')).toHaveCount(0);
  await targetRows(page).first().click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Remove from Playlist' }).click();
  await expect(targetRows(page)).toHaveCount(18);
  await rows(page).first().locator('[data-col="title"]').click();
  await page.keyboard.press('Shift+5');
  await expect(status(page)).toContainText('Library Protection');
  await expect(rows(page).first().getByRole('radiogroup')).toHaveAttribute('aria-label', 'Energy not set');
  await rows(page).first().getByRole('radio', { name: 'Energy 4', exact: true }).click();
  await expect(rows(page).first().getByRole('radiogroup')).toHaveAttribute('aria-label', 'Energy not set');
  await playlist(page, 'Melodic Vox').click();
  await rows(page).first().locator('[data-col="title"]').click();
  await page.keyboard.press('Delete');
  await expect(status(page)).toContainText('Library Protection');
  await expect(rows(page)).toHaveCount(18);
  await rows(page).first().click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Remove from Playlist', exact: true }).click();
  await expect(page.getByRole('alertdialog')).toHaveCount(0);
  await expect(status(page)).toContainText('Library Protection');
  await expect(rows(page)).toHaveCount(18);
});

test('Energy keys leave text fields and view switching alone; info does not load the deck', async ({ page }) => {
  await open(page);
  await rows(page).first().locator('[data-col="title"]').click();
  await page.getByRole("textbox", { name: "Filter text" }).focus();
  await page.keyboard.press('Shift+5');
  await expect(status(page)).not.toContainText('Rated 5');
  await page.getByRole("textbox", { name: "Filter text" }).fill('');
  await rows(page).first().click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Show information', exact: true }).click();
  await expect(page.getByRole('complementary', { name: 'Track information', exact: true })).toBeVisible();
  await expect(page.getByTestId('shell-player')).toContainText('No track loaded');
  await page.getByRole('button', { name: 'Close track information' }).click();
  await rows(page).first().locator('[data-col="title"]').click();
  await page.keyboard.press('2');
  await expect(page.getByRole('tab', { name: /^Intake/ })).toHaveAttribute('aria-selected', 'true');
});


test('creating inside a collapsed folder reveals the selected name editor', async ({ page }) => {
  await open(page);
  await page.getByRole('button', { name: 'Collapse CURRENT', exact: true }).click();
  await playlist(page, 'CURRENT').click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Create New Playlist', exact: true }).click();
  await expect(page.getByRole('textbox', { name: 'Rename New playlist' })).toBeFocused();
  await page.getByRole('textbox', { name: 'Rename New playlist' }).press('Escape');
  await expect(playlist(page, 'New playlist')).toBeFocused();
});

// Exercise physical key events: shifted digits have punctuation as their key
// and DigitN as their code, just as they do on the DJ's keyboard.
async function typeShortcutKeys(page: Page) {
  await page.keyboard.press('Shift+Digit5');
  await page.keyboard.press('Digit2');
  await page.keyboard.press('Digit3');
  await page.keyboard.press('Digit4');
  await page.keyboard.press('KeyT');
  await page.keyboard.press('Shift+KeyT');
  await page.keyboard.press('Backspace');
  await page.keyboard.press('Home');
  await page.keyboard.press('Delete');
}
const history = (page: Page) => page.evaluate(() =>
  (window as unknown as { __undoLabels: () => string[] }).__undoLabels());

test('search owns digits, shifted digits, T and deletion; Escape closes a filter panel before clearing text', async ({ page }) => {
  await open(page);
  await playlist(page, 'Melodic Vox').click();
  await rows(page).first().locator('[data-col="title"]').click();
  const before = await history(page);
  const search = page.getByRole('textbox', { name: 'Filter text' });
  await search.focus();
  await typeShortcutKeys(page);
  await expect(search).toHaveValue('234t');
  await expect(page.getByRole('tab', { name: /^Library/ })).toHaveAttribute('aria-selected', 'true');
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await expect(page.getByRole('alertdialog')).toHaveCount(0);
  expect(await history(page)).toEqual(before);

  await search.fill('Bar');
  const situation = page.getByRole('search', { name: 'Track Filter' }).getByRole('button', { name: 'Situation', exact: true });
  await situation.click();
  await search.focus();
  await page.keyboard.press('Escape');
  await expect(situation).toHaveAttribute('aria-expanded', 'false');
  await expect(search).toHaveValue('Bar');
  await expect(situation).toBeFocused();
  await search.focus();
  await page.keyboard.press('Escape');
  await expect(search).toHaveValue('');
  await expect(rows(page)).toHaveCount(18);
  await page.keyboard.press('Escape');
  await expect(search).not.toBeFocused();
  expect(await history(page)).toEqual(before);
});

test('the tag picker owns typing and Escape before the retained Library search', async ({ page }) => {
  await open(page);
  const search = page.getByRole('textbox', { name: 'Filter text' });
  await search.fill('Bar');
  await page.getByRole('tab', { name: /^Intake/ }).click();
  await page.getByRole('listbox', { name: 'Intake queue' }).getByRole('option').first().click();
  const opener = page.getByRole('button', { name: 'Find a tag T' });
  await expect(opener).toBeEnabled();
  await opener.focus();
  await page.keyboard.press('t');
  const picker = page.getByRole('dialog', { name: 'Tag the track' });
  const field = picker.getByRole('combobox', { name: 'Find a tag', exact: true });
  await expect(field).toBeFocused();
  const before = await history(page);
  await typeShortcutKeys(page);
  await expect(field).toHaveValue('234t');
  await expect(page.getByRole('tab', { name: /^Intake/ })).toHaveAttribute('aria-selected', 'true');
  await expect(page.getByRole('alertdialog')).toHaveCount(0);
  expect(await history(page)).toEqual(before);
  await page.keyboard.press('Escape');
  await expect(picker).toHaveCount(0);
  await expect(opener).toBeFocused();
  await page.getByRole('tab', { name: /^Library/ }).click();
  await expect(search).toHaveValue('Bar');
  expect(await history(page)).toEqual(before);
});
