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
  if (!query.includes("empty")) await expect(row(page, 100)).toBeVisible();
}

test("consecutive decisions suppress only our own changes and keep the count current", async ({ page }) => {
  await open(page);
  await hook(page, "__holdReviewReads");
  await row(page, 100).getByRole("button", { name: /^Accept / }).click();
  await row(page, 101).getByRole("button", { name: /^Reject / }).click();
  await hook(page, "__releaseReviewReads");
  await expect(page.getByTestId("shell-tab-count-review")).toHaveText("12");
  await expect(page.getByTestId("review-summary")).toContainText("12 suggestions");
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
  await expect(row(page, 100)).not.toHaveAttribute("data-ghost");
  await expect(page.getByTestId("shell-tab-count-review")).toHaveText("14");
  await expect(page.getByTestId("review-pending")).toHaveCount(0);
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

test("bulk reject takes only listed low confidence rows, including the ceiling", async ({ page }) => {
  await open(page);
  const filters = page.getByTestId("review-filters");
  await filters.getByRole("combobox").selectOption("energy");
  await filters.getByRole("spinbutton", { name: "Reject ceiling" }).fill("0.60");
  const reject = filters.getByRole("button", { name: /^Reject / });
  await expect(reject).toHaveText(/Reject \d+ Energy suggestions at 0.60 or below/);
  const expected = await view(page).locator('[role=row][data-fact]').evaluateAll(rows => rows
    .filter(r => Number(r.children[5]!.textContent.match(/\d\.\d\d/)![0]) <= 0.6).map(r => Number(r.getAttribute("data-fact"))));
  await reject.click();
  await page.getByRole("button", { name: "Confirm reject", exact: true }).click();
  await expect.poll(async () => (await hook<{ facts: number[] }[]>(page, "__reviewCalls"))[0]?.facts).toEqual(expected);
});

test("long comparisons wrap, differences are marked, and actions have safe spacing and key hints", async ({ page }) => {
  await page.setViewportSize({ width: 1600, height: 1000 });
  await open(page, "?writable&reviewLong");
  const proposal = "A Long Journey Through The Stars (Northern Observatory Extended Instrumental Remix)";
  const id = 114;
  await page.getByRole("combobox", { name: "Review field" }).selectOption("title");
  await page.mouse.move(0, 0);
  await expect(row(page, id)).toBeVisible();
  const value = row(page, id).getByRole("cell").nth(4);
  await expect(value).toHaveText(proposal);
  expect(await value.evaluate(el => ({ wrap: getComputedStyle(el).whiteSpace, fits: el.scrollWidth <= el.clientWidth + 1 }))).toEqual({ wrap: "pre-wrap", fits: true });
  await expect(value.locator("mark")).toHaveText("Extended");
  await expect(row(page, id).getByRole("cell").nth(3).locator("mark")).toHaveText("Radio");
  const listen = row(page, id).getByRole("button", { name: /^Listen / });
  const accept = row(page, id).getByRole("button", { name: /^Accept / });
  const reject = row(page, id).getByRole("button", { name: /^Reject / });
  await expect(listen).toHaveAttribute("title", /Space/);
  await expect(accept).toHaveAttribute("title", /Y/);
  await expect(reject).toHaveAttribute("title", /N/);
  const [a, b, c] = await Promise.all([listen.boundingBox(), accept.boundingBox(), reject.boundingBox()]);
  expect(b!.x - a!.x - a!.width).toBeGreaterThanOrEqual(24);
  expect(c!.x - b!.x - b!.width).toBeGreaterThanOrEqual(12);
  const beforeDecision = await row(page, id).boundingBox();
  await listen.click();
  await expect(listen).toBeFocused();
  await page.keyboard.press("n");
  await expect(row(page, id)).toHaveAttribute("data-ghost", "rejected");
  expect(await row(page, id).boundingBox()).toEqual(beforeDecision);
  await expect(page.getByRole("combobox", { name: "Review field" })).toHaveValue("title");
});

test("empty Review explains the purpose and deliberate source of suggestions in two lines", async ({ page }) => {
  await open(page, "?review=empty");
  const empty = page.getByTestId("review-empty");
  await expect(empty.locator("h3")).toContainText("compare and decide");
  await expect(empty.locator("p")).toContainText("An assistant or wreckordbox project");
  await expect(empty.locator("p")).toContainText("nothing arrives by itself");
});
