import { expect, test, type Page } from "@playwright/test";
import { seedShell } from "./compactPlayer";

const view = (page: Page) => page.getByTestId("review-view");
const row = (page: Page, id: number) => view(page).locator(`[role=row][data-fact="${id}"]`);
const hook = <T,>(page: Page, name: string, ...args: unknown[]) => page.evaluate(([n, a]) =>
  (window as unknown as Record<string, (...args: unknown[]) => T>)[n]!(...a), [name, args] as const);
async function open(page: Page, query = "?writable") {
  await seedShell(page);
  await page.goto(`/${query}`);
  await page.getByRole("tab", { name: /^Review/ }).click();
  await expect(view(page)).toBeVisible();
  if (query.includes("empty")) return;
  const queue = view(page).getByRole("listbox", { name: "Tracks with something proposed" });
  if (query.includes("reviewLong")) {
    await queue.getByRole("option", { name: /1 change: Title$/ }).click();
  } else {
    await queue.getByRole("option", { name: /8 changes:/ }).click();
    await expect(row(page, 100)).toBeVisible();
  }
}

test("consecutive decisions suppress only our own changes and keep the count current", async ({ page }) => {
  await open(page);
  await hook(page, "__holdReviewReads");
  await row(page, 100).getByRole("button", { name: /^Accept / }).click();
  await row(page, 101).getByRole("button", { name: /^Reject / }).click();
  await hook(page, "__releaseReviewReads");
  await expect(page.getByTestId("shell-tab-count-review")).toHaveText("14");
  await expect(page.getByTestId("review-summary")).toHaveText("14 tracks · 20 suggestions waiting");
  await expect(page.getByTestId("review-pending")).toHaveCount(0);
  await hook(page, "__reviewOtherReject", 102);
  await expect(page.getByTestId("review-pending")).toContainText("1 gone");
});

for (const verb of ["Accept", "Reject"]) test(`${verb} offers row Undo without moving the next controls`, async ({ page }) => {
  await open(page);
  const next = await row(page, 101).boundingBox();
  await row(page, 100).getByRole("button", { name: new RegExp(`^${verb} `) }).click();
  await expect(row(page, 100).getByRole("button", { name: "Undo" })).toBeVisible();
  expect(await row(page, 101).boundingBox()).toEqual(next);
  await row(page, 100).getByRole("button", { name: "Undo" }).click();
  await expect(row(page, 100).getByRole("button", { name: /^Accept / })).toBeEnabled();
  await expect(row(page, 100)).not.toHaveAttribute("data-ghost");
  await expect(page.getByTestId("review-summary")).toHaveText("14 tracks · 22 suggestions waiting");
  await expect(page.getByTestId("shell-tab-count-review")).toHaveText("14");
  await expect(page.getByTestId("review-pending")).toHaveCount(0);
});

test("deciding a line leaves its value the width it had, so tags never wrap", async ({ page }) => {
  await open(page);
  const value = row(page, 100).locator("dd");
  const before = (await value.boundingBox())!;
  await row(page, 100).getByRole("button", { name: /^Accept / }).click();
  await expect(row(page, 100).getByRole("button", { name: "Undo" })).toBeVisible();
  const after = (await value.boundingBox())!;
  expect(after.height).toBe(before.height);
  expect(Math.abs(after.width - before.width)).toBeLessThan(0.5);
});

test("a newer edit refuses accepted-row Undo instead of undoing something else", async ({ page }) => {
  await open(page);
  await row(page, 100).getByRole("button", { name: /^Accept / }).click();
  await expect(row(page, 100).getByRole("button", { name: "Undo" })).toBeVisible();
  const track = await row(page, 101).getAttribute("data-track");
  await hook(page, "__setPrepColour", track, 5);
  await row(page, 100).getByRole("button", { name: "Undo" }).click();
  await expect(page.getByTestId("review-outcome")).toContainText("newer edit");
});

test("long comparisons wrap, differences are marked, and actions have safe spacing", async ({ page }) => {
  await page.setViewportSize({ width: 1600, height: 1000 });
  await open(page, "?writable&reviewLong");
  const proposal = "A Long Journey Through The Stars (Northern Observatory Extended Instrumental Remix)";
  const title = view(page).getByRole("row");
  const value = title.locator("dd");
  const current = page.getByTestId("review-card-now").locator('[data-field="title"][data-changed] dd');
  await expect(value).toHaveText(proposal);
  await expect(current).toHaveText(proposal.replace("Extended", "Radio"));
  await expect(current).toHaveCSS("text-decoration-line", "line-through");
  await expect(title).toHaveAttribute("data-changed", "");
  for (const text of [current, value]) {
    expect(await text.evaluate(el => ({ wrap: getComputedStyle(el).whiteSpace, fits: el.scrollWidth <= el.clientWidth + 1 }))).toEqual({ wrap: "pre-wrap", fits: true });
  }
  const listen = page.getByTestId("review-track-bar").getByRole("button", { name: /Listen/ });
  const accept = title.getByRole("button", { name: /^Accept / });
  const reject = title.getByRole("button", { name: /^Reject / });
  const [a, b, c] = await Promise.all([listen.boundingBox(), accept.boundingBox(), reject.boundingBox()]);
  expect(a!.y - b!.y - b!.height).toBeGreaterThanOrEqual(24);
  expect(c!.x - b!.x - b!.width).toBeGreaterThanOrEqual(12);
});

test("Listen and the proposal buttons show key hints and N keeps the decided line in place", async ({ page }) => {
  await page.setViewportSize({ width: 1600, height: 1000 });
  await open(page, "?writable&reviewLong");
  // A second change keeps the same card selected after the title is rejected.
  const selected = view(page).getByRole("option", { selected: true });
  const track = await selected.getAttribute("data-track");
  await hook(page, "__reviewPropose", track, "artist", "New Artist");
  await expect(selected).toContainText("2 changes: Title, Artist");
  const title = view(page).locator('[role="row"][data-field="title"]');
  const listen = page.getByTestId("review-track-bar").getByRole("button", { name: /Listen/ });
  const accept = title.getByRole("button", { name: /^Accept / });
  const reject = title.getByRole("button", { name: /^Reject / });
  await expect(listen).toHaveAttribute("title", /Enter in the queue/);
  await expect(accept).toHaveAttribute("title", /Y/);
  await expect(reject).toHaveAttribute("title", /N/);
  await listen.click();
  await expect(listen).toBeFocused();
  await expect(page.getByTestId("review-in-player")).toHaveText("In the player");
  // Wait for the player's grid editor to take its space before measuring.
  await expect(page.getByRole("textbox", { name: "Grid BPM", exact: true })).toBeVisible();
  await reject.focus();
  const beforeDecision = await title.boundingBox();
  await page.keyboard.press("n");
  await expect(title).toHaveAttribute("data-ghost", "rejected");
  expect(await title.boundingBox()).toEqual(beforeDecision);
  await expect(selected).toHaveAttribute("data-track", track!);
  await expect(selected).toContainText("1 change:");
});

test("empty Review explains the purpose and deliberate source of suggestions in two lines", async ({ page }) => {
  await open(page, "?review=empty");
  const empty = page.getByTestId("review-empty");
  await expect(empty.locator("h3")).toContainText("compare and decide");
  await expect(empty.locator("p")).toContainText("An assistant or wreckordbox project");
  await expect(empty.locator("p")).toContainText("nothing arrives by itself");
});
