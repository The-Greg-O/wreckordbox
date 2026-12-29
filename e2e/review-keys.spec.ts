/**
 * Y and N in the Review view:
 * Y accepts and N rejects the ONE row the keyboard focus is in, bound to
 * that row's token exactly as its ✓ and ✕ are; never the whole track,
 * never a key's repeat or a key held from before the row had focus, never
 * a row that arrived, moved or changed since it took focus (the view says
 * why it did nothing), never from a text field, the palette or a dialog,
 * and never reaching the deck.
 *
 * Mock backend: `src/ipc/mock-review.ts` (see `review-view.spec.ts`).
 */
import { expect, test, type Locator, type Page } from "@playwright/test";
import { elapsedSeconds, pauseButton, seedShell } from "./compactPlayer";

interface Call { command: string; facts: number[]; rows?: { fact: number; token: string }[]; source: { kind: string } }

const tab = (page: Page, name: string) => page.getByRole("tablist", { name: "Views" }).getByRole("tab", { name });
const view = (page: Page) => page.getByTestId("review-view");
const queue = (page: Page) => view(page).getByRole("listbox", { name: "Tracks with something proposed" });
const rows = (page: Page) => view(page).getByTestId("review-card-proposed").getByRole("row");
const accept = (r: Locator) => r.getByRole("button", { name: /^Accept / });
const reject = (r: Locator) => r.getByRole("button", { name: /^Reject / });
const hook = <T,>(page: Page, name: string, ...args: unknown[]) =>
  page.evaluate(([n, a]) => (window as unknown as Record<string, (...x: unknown[]) => T>)[n]!(...(a)), [name, args] as const);
const calls = (page: Page) => hook<Call[]>(page, "__reviewCalls");
const refusal = (page: Page) => view(page).getByTestId("review-key-refused");
const factOf = async (r: Locator) => Number(await r.getAttribute("data-fact"));

async function openReview(page: Page, query = "?writable"): Promise<void> {
  await seedShell(page);
  await page.goto(`/${query}`);
  // The first page of a run waits on the dev server compiling the app.
  await expect(page.getByTestId("shell")).toBeVisible({ timeout: 20_000 });
  await tab(page, "Review").click();
  await expect(view(page)).toBeVisible();
  await expect(queue(page).getByRole("option")).toHaveCount(14);
  await queue(page).getByRole("option", { name: /8 changes:/ }).click();
  await expect(rows(page)).toHaveCount(8);
}

/** Keyboard focus into a row: Tab from the control before it, as the DJ would. */
async function tabInto(page: Page, r: Locator): Promise<void> {
  const button = await accept(r).isEnabled() ? accept(r) : reject(r);
  await button.focus();
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Tab");
  await expect(button).toBeFocused();
}

/** Nothing more is asked of the service for a moment. */
async function nothingAsked(page: Page, before = 0): Promise<void> {
  await page.waitForTimeout(300);
  expect(await calls(page)).toHaveLength(before);
}

test("Y accepts the focused row and N rejects the focused row, each with that row's own token, as its buttons do", async ({ page }) => {
  await openReview(page);
  const first = rows(page).first();
  const fact = await factOf(first);
  await tabInto(page, first);
  await page.keyboard.press("y");
  await expect(view(page).getByTestId("review-outcome")).toContainText("Accepted 1 suggestion");
  expect(await calls(page)).toEqual([{ command: "review.accept", facts: [fact], rows: [{ fact, token: `r${fact}.0` }], source: { kind: "dj" } }]);

  const other = rows(page).nth(1);
  const rejected = await factOf(other);
  await tabInto(page, other);
  await page.keyboard.press("n");
  await expect(view(page).getByTestId("review-outcome")).toContainText("Rejected 1 suggestion");
  const asked = await calls(page);
  expect(asked).toHaveLength(2);
  expect(asked[1]).toMatchObject({ command: "review.reject", facts: [rejected], source: { kind: "dj" } });
});

test("Y on one of the selected track's proposals decides that row only", async ({ page }) => {
  await openReview(page);
  const bulk = view(page).getByTestId("review-accept-all");
  await expect(bulk).toHaveText("✓ Accept all 8");
  const focused = rows(page).nth(1);
  const fact = await factOf(focused);
  await tabInto(page, focused);
  await page.keyboard.press("y");
  await expect(view(page).getByTestId("review-outcome")).toContainText("Accepted 1 suggestion");
  expect((await calls(page)).map((c) => c.facts)).toEqual([[fact]]);
  await expect(bulk).toHaveText("✓ Accept all 7");
});

test("a held Y decides once; its repeats do nothing", async ({ page }) => {
  await openReview(page);
  const first = rows(page).first();
  await tabInto(page, first);
  await page.keyboard.down("y");
  for (let i = 0; i < 5; i += 1) await page.keyboard.down("y");
  await page.keyboard.up("y");
  await expect(view(page).getByTestId("review-outcome")).toContainText("Accepted 1 suggestion");
  await nothingAsked(page, 1);
});

test("a Y held from before the row had focus does nothing, says why, and a fresh press then acts", async ({ page }) => {
  await openReview(page);
  const first = rows(page).first();
  const fact = await factOf(first);
  // Down on the row before, then the focus moves on with the key still held.
  const before = rows(page).nth(1);
  await tabInto(page, before);
  await page.keyboard.down("y");
  await expect.poll(async () => (await calls(page)).length).toBe(1);
  await accept(first).focus();
  for (let i = 0; i < 3; i += 1) await page.keyboard.down("y");
  await expect(refusal(page)).toContainText("already held down");
  await page.keyboard.up("y");
  await nothingAsked(page, 1);
  // Released and pressed again on the focused row: it acts.
  await page.keyboard.press("y");
  await expect.poll(async () => (await calls(page)).length).toBe(2);
  expect((await calls(page))[1]!.facts).toEqual([fact]);
});

/**
 * An engine whose auto-repeat does not mark the repeats (`repeat` false,
 * no keyup between them): the key is still known to be down.
 */
async function unmarkedDown(page: Page, key: string): Promise<void> {
  await page.evaluate((k) => {
    const at = document.activeElement ?? document.body;
    at.dispatchEvent(new KeyboardEvent("keydown", { key: k, code: `Key${k.toUpperCase()}`, bubbles: true, cancelable: true, repeat: false }));
  }, key);
}
async function unmarkedUp(page: Page, key: string): Promise<void> {
  await page.evaluate((k) => {
    const at = document.activeElement ?? document.body;
    at.dispatchEvent(new KeyboardEvent("keyup", { key: k, code: `Key${k.toUpperCase()}`, bubbles: true, cancelable: true }));
  }, key);
}

test("a held Y whose repeats the engine does not mark still decides once", async ({ page }) => {
  await openReview(page);
  await tabInto(page, rows(page).first());
  for (let i = 0; i < 5; i += 1) await unmarkedDown(page, "y");
  await expect(view(page).getByTestId("review-outcome")).toContainText("Accepted 1 suggestion");
  await nothingAsked(page, 1);
  await unmarkedUp(page, "y");
});

test("a Y held from before the row had focus, with unmarked repeats, does nothing and says why", async ({ page }) => {
  await openReview(page);
  const first = rows(page).first();
  const fact = await factOf(first);
  // Start outside the row and move into it with Y still down.
  await queue(page).focus();
  await unmarkedDown(page, "y");
  await tabInto(page, first);
  for (let i = 0; i < 3; i += 1) await unmarkedDown(page, "y");
  await expect(refusal(page)).toContainText("already held down");
  await nothingAsked(page);
  await unmarkedUp(page, "y");
  await unmarkedDown(page, "y");
  await expect.poll(async () => (await calls(page)).map((c) => c.facts)).toEqual([[fact]]);
});

test("a row that changed since it took focus is not decided, and the view says why", async ({ page }) => {
  await openReview(page);
  const first = rows(page).filter({ has: page.getByRole("cell", { name: "Energy", exact: true }) });
  const fact = await factOf(first);
  // Leaving the decision buttons releases live updates while focus stays put.
  await accept(first).hover();
  await accept(first).focus();
  await page.mouse.move(2, 2);
  await hook(page, "__reviewChange", fact, 5);
  await expect(first.locator("dd")).toHaveText("5");
  await expect(accept(first)).toBeFocused();
  await page.keyboard.press("y");
  await expect(refusal(page)).toContainText("changed since");
  await nothingAsked(page);
  await page.keyboard.press("n");
  await expect(refusal(page)).toContainText("changed since");
  await nothingAsked(page);
  // Focus off the row and back: it is the row as it is now, and Y acts on
  // it with its new token.
  await page.keyboard.press("Shift+Tab");
  await expect(accept(first)).not.toBeFocused();
  await page.keyboard.press("Tab");
  await expect(accept(first)).toBeFocused();
  await page.keyboard.press("y");
  await expect.poll(async () => (await calls(page)).length).toBe(1);
  expect((await calls(page))[0]!.rows).toEqual([{ fact, token: `r${fact}.1` }]);
});

test("a row that moved since it took focus is not decided, and the view says why", async ({ page }) => {
  await openReview(page);
  const tagging = rows(page);
  const second = view(page).locator(`[role="row"][data-fact="${await factOf(tagging.nth(1))}"]`);
  const above = await factOf(tagging.first());
  await accept(second).hover();
  await accept(second).focus();
  await page.mouse.move(2, 2);
  // Another client rejects the row above: the focused one moves up.
  await hook(page, "__reviewOtherReject", above);
  await expect(view(page).locator(`[role="row"][data-fact="${above}"]`)).toHaveCount(0);
  await expect(accept(second)).toBeFocused();
  await page.keyboard.press("y");
  await expect(refusal(page)).toContainText("moved since");
  await nothingAsked(page);
});

test("Y and N do nothing from the Grid BPM field or the command palette", async ({ page }) => {
  await openReview(page);
  await queue(page).press("Enter");
  await expect(pauseButton(page)).toBeVisible();
  await page.getByRole("textbox", { name: "Grid BPM", exact: true }).focus();
  await page.keyboard.press("y");
  await page.keyboard.press("n");
  await nothingAsked(page);
  // The palette opened over a focused row: the keys are typed into it.
  await tabInto(page, rows(page).first());
  await page.keyboard.press("ControlOrMeta+Shift+P");
  const palette = page.getByRole("dialog", { name: "Command palette" });
  await expect(palette).toBeVisible();
  await page.keyboard.press("y");
  await page.keyboard.press("n");
  await expect(palette.getByRole("combobox").or(palette.getByRole("textbox")).first()).toHaveValue("yn");
  await nothingAsked(page);
});

test("Y says why it did nothing while Library Protection is on, and N still rejects", async ({ page }) => {
  await openReview(page);
  await hook(page, "__turnLibraryProtection", true);
  await expect(view(page).getByTestId("review-protected")).toBeVisible();
  const first = rows(page).first();
  await tabInto(page, first);
  await page.keyboard.press("y");
  await expect(refusal(page)).toContainText("Library Protection is on");
  await nothingAsked(page);
  await page.keyboard.press("n");
  await expect.poll(async () => (await calls(page)).map((c) => c.command)).toEqual(["review.reject"]);
});

test("N on a row never reaches the deck (it is the deck's Next memory cue)", async ({ page }) => {
  await openReview(page);
  await queue(page).press("Enter");
  await expect(pauseButton(page)).toBeVisible();
  await pauseButton(page).click();
  await page.waitForTimeout(200);
  const at = await elapsedSeconds(page);
  // A decision button takes N even when the deck has memory cues.
  const target = rows(page).first();
  await tabInto(page, target);
  await page.keyboard.press("Tab");
  await expect(reject(target)).toBeFocused();
  await page.keyboard.press("n");
  await expect(view(page).getByTestId("review-outcome")).toContainText("Rejected 1 suggestion");
  await page.waitForTimeout(300);
  expect(await elapsedSeconds(page)).toBe(at);
});
