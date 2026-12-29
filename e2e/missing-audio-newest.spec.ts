import { expect, test, type Page } from "@playwright/test";
import { FOURTH_ROW_ID, load, open, titles } from "./compactPlayer";

/**
 * A shell row's `!` follows the newest look at the track's file (review
 * finding 3.1): a deck load this session does not hide a file that went
 * away since, nor keep the `!` on one relocated since. `?missing=7` takes
 * the files of the mock's tracks 100001, 100008, …
 */

const rows = (page: Page) => page.getByRole("tabpanel").locator('[role="row"][aria-selected]');
const marker = (row: ReturnType<typeof rows>) => row.getByRole("img", { name: "File is Missing" });

test("a track played this session gains the ! once its file goes and its row is picked again", async ({ page }) => {
  // The fourth row is a track whose file is there; loading it says so.
  await load(page, "?missing=7");
  const played = rows(page).nth(3);
  await expect(marker(played)).toHaveCount(0);

  // The drive goes away under the cached row; picking another row and then
  // this one again looks at the disk for it.
  await page.evaluate((id) => {
    (window as unknown as { __setFileMissing: (id: string, missing: boolean) => void }).__setFileMissing(id, true);
  }, FOURTH_ROW_ID);
  await titles(page).nth(0).click();
  await titles(page).nth(3).click();
  await expect(marker(played)).toHaveCount(1);
});

test("a track that failed to load loses the ! once it is relocated", async ({ page }) => {
  await open(page, "?missing=7&writable=1");
  const gone = rows(page).filter({ has: page.getByRole("img", { name: "File is Missing" }) }).first();
  const title = await gone.locator('[data-col="title"]').innerText();
  await gone.locator('[data-col="title"]').dblclick();
  await expect(page.getByRole("alert")).toContainText("file could not be found");
  const row = rows(page).filter({ hasText: title }).first();
  await expect(marker(row)).toHaveCount(1);

  // Relocated in the Missing File Manager: the chooser finds its file, and
  // the others in the same folder with it.
  await page.evaluate(() => (window as unknown as { __menu: (id: string) => void }).__menu("missing"));
  const manager = page.getByRole("dialog", { name: "Missing File Manager" });
  await expect(manager).toContainText("286 Track");
  await manager.getByRole("button", { name: "Relocate", exact: true }).click();
  await expect(manager.locator("[aria-live=polite]")).toHaveText("0 Track");
  await manager.getByRole("button", { name: "OK", exact: true }).click();

  await expect(marker(row)).toHaveCount(0);
});
