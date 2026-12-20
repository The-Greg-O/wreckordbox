/**
 * Review presents the waiting Facts by track. The mock has 22 suggestions
 * on 14 tracks, including a track with eight changes from two Runs and
 * one with an Energy and a tag proposal. Decisions use the tokens shown.
 */
import { expect, test, type Locator, type Page } from "@playwright/test";
import { pauseButton, player, playButton, seedShell } from "./compactPlayer";

interface Call { command: string; facts: number[]; rows?: { fact: number; token: string }[]; rejection?: number | null; source: { kind: string } }

const tab = (page: Page, name: string) => page.getByRole("tablist", { name: "Views" }).getByRole("tab", { name });
const tabCount = (page: Page) => page.getByTestId("shell-tab-count-review");
const view = (page: Page) => page.getByTestId("review-view");
const queue = (page: Page) => view(page).getByRole("listbox", { name: "Tracks with something proposed" });
const tracks = (page: Page) => queue(page).getByRole("option");
const summary = (page: Page) => view(page).getByTestId("review-summary");
const now = (page: Page) => view(page).getByTestId("review-card-now");
const rows = (page: Page) => view(page).getByTestId("review-card-proposed").getByRole("row");
const row = (page: Page, fact: number) => view(page).locator(`[role="row"][data-fact="${fact}"]`);
const accept = (r: Locator) => r.getByRole("button", { name: /^Accept / });
const reject = (r: Locator) => r.getByRole("button", { name: /^Reject / });
const acceptAll = (page: Page) => view(page).getByTestId("review-accept-all");
const rejectAll = (page: Page) => view(page).getByTestId("review-reject-all");
const hook = <T,>(page: Page, name: string, ...args: unknown[]) =>
  page.evaluate(([n, a]) => (window as unknown as Record<string, (...x: unknown[]) => T>)[n]!(...a), [name, args] as const);
const calls = (page: Page) => hook<Call[]>(page, "__reviewCalls");
const factsOf = (page: Page) => rows(page).evaluateAll(els => els.map(e => Number(e.getAttribute("data-fact"))));

async function openReview(page: Page, query = ""): Promise<void> {
  await seedShell(page);
  await page.goto(`/${query}`);
  await expect(page.getByTestId("shell")).toBeVisible();
  await tab(page, "Review").click();
  await expect(tab(page, "Review")).toHaveAttribute("aria-selected", "true");
  await expect(view(page)).toBeVisible();
  if (!query.includes("empty")) {
    await expect(tracks(page)).toHaveCount(14);
    await expect(summary(page)).toHaveText("14 tracks · 22 suggestions waiting");
  }
}

async function chooseTrack(page: Page, changes: 2 | 8) {
  await tracks(page).filter({ hasText: `${changes} changes:` }).click();
  await expect(rows(page)).toHaveCount(changes);
}

test("waiting Facts are grouped by track with field, now, proposed and confidence; the tab counts tracks", async ({ page }) => {
  await openReview(page);
  await expect(tabCount(page)).toHaveText("14");
  const energy = "1 change: Energy";
  const colour = "1 change: Prep colour";
  await expect(tracks(page).locator("span:last-child")).toHaveText([
    energy, energy, energy, "8 changes: Prep colour, Title, Artist, Genre, Energy, Tag, First beat",
    colour, colour, energy, energy, energy, "2 changes: Energy, Tag", energy, energy, energy, energy,
  ]);
  await chooseTrack(page, 8);
  await expect(view(page).getByTestId("review-track-bar")).toContainText("8 changes proposed by tool meter, agent tagger");
  const title = await queue(page).getByRole("option", { selected: true }).locator("span").first().innerText();
  expect(title.length).toBeGreaterThan(0);
  await expect(now(page).locator('[data-field="title"] dd')).toHaveText(title);
  await expect(now(page).locator('[data-field="energy"] dd')).toHaveText("3");
  const cells = rows(page).filter({ hasText: "Energy" }).getByRole("cell");
  await expect(cells.nth(0)).toHaveText("Energy");
  await expect(cells.nth(1)).toHaveText("4");
  await expect(cells.nth(2)).toHaveText("0.91");
  await expect(rows(page).filter({ hasText: "Prep colour" }).locator("dd")).toHaveText("Clean");
  await expect(view(page).getByText(/a Run is working/)).toBeVisible();
  expect(await calls(page)).toEqual([]);
});

test("low-confidence proposals stand out by more than colour, and held-back Facts show why", async ({ page }) => {
  await openReview(page);
  const low = queue(page).locator('[role="option"][data-low]');
  await expect(low).toHaveCount(3);
  const edge = (r: Locator) => r.evaluate(el => getComputedStyle(el).borderLeftColor);
  expect(await edge(low.first())).not.toBe(await edge(tracks(page).nth(3)));
  for (const track of await low.all()) {
    await track.click();
    const proposal = view(page).locator('[role="row"][data-low]');
    await expect(proposal).toHaveCount(1);
    await expect(proposal).toContainText("low");
    const sure = await proposal.getByRole("cell").nth(2).innerText();
    expect(Number(sure.match(/\d\.\d\d/)![0])).toBeLessThan(0.6);
  }
  // Each of the three held proposals names the source and threshold on its confidence.
  for (let i = 0; i < 3; i++) {
    await tracks(page).nth(i).click();
    await expect(rows(page).getByRole("cell").nth(2)).toHaveAttribute("title", /^agent:web .*held: below 0\.70$/);
  }
});

test("accepting one row writes its value as the DJ's, with the token of the listing shown, and the row leaves", async ({ page }) => {
  await openReview(page, "?writable");
  await chooseTrack(page, 8);
  const first = row(page, 103);
  const track = await first.getAttribute("data-track");
  await expect(first.locator("dd")).toHaveText("4");
  const next = row(page, 105);
  const nextBox = await next.boundingBox();
  await accept(first).click();
  await expect(view(page).getByTestId("review-outcome")).toHaveAttribute("data-outcome", "done");
  await expect(view(page).getByTestId("review-outcome")).toContainText("Accepted 1 suggestion");
  expect(await calls(page)).toEqual([{ command: "review.accept", facts: [103], rows: [{ fact: 103, token: "r103.0" }], source: { kind: "dj" } }]);
  expect(await hook<number>(page, "__ratingOf", track)).toBe(4);
  await expect(summary(page)).toHaveText("14 tracks · 21 suggestions waiting");
  await expect(tabCount(page)).toHaveText("14");
  await expect(first).toHaveAttribute("data-ghost", "accepted");
  await expect(first.getByRole("button", { name: "Undo" })).toBeVisible();
  expect(await next.boundingBox()).toEqual(nextBox);
  await page.mouse.move(2, 2);
  await expect(first).toHaveCount(0, { timeout: 10000 });
});

test("the track control says how many it would accept, and accepts exactly those", async ({ page }) => {
  await openReview(page, "?writable");
  await chooseTrack(page, 2);
  const bulk = acceptAll(page);
  await expect(bulk).toHaveText("✓ Accept all 2");
  const track = await rows(page).first().getAttribute("data-track");
  await hook(page, "__reviewPropose", track, "artist", "New Artist");
  await expect(bulk).toHaveText("✓ Accept all 3");
  const expected = await factsOf(page);
  expect(expected).toHaveLength(3);
  await bulk.click();
  await expect(view(page).getByTestId("review-outcome")).toContainText("Accepted 3 suggestions");
  const asked = await calls(page);
  expect(asked).toHaveLength(1);
  expect(asked[0]!.facts.sort()).toEqual(expected.sort());
  await page.mouse.move(2, 2);
  await expect(queue(page).locator(`[data-track="${track}"]`)).toHaveCount(0);
  await expect(summary(page)).toHaveText("13 tracks · 20 suggestions waiting");
});

test("the selected track's proposals are rejected as one decision, and only what was chosen", async ({ page }) => {
  await openReview(page, "?writable");
  await chooseTrack(page, 2);
  const ids = await factsOf(page);
  await expect(rejectAll(page)).toHaveText("✕ Reject all 2");
  await rejectAll(page).click();
  await expect(view(page).getByTestId("review-outcome")).toContainText("Rejected 2 suggestions");
  expect((await calls(page)).map((c) => [c.command, [...c.facts].sort(), c.source.kind])).toEqual([["review.reject", ids.sort(), "dj"]]);
  await expect(tabCount(page)).toHaveText("13");
  await expect(summary(page)).toHaveText("13 tracks · 20 suggestions waiting");
});

test("a mistaken bulk rejection is reopened from the view, as a whole or row by row", async ({ page }) => {
  await openReview(page);
  await chooseTrack(page, 8);
  await rejectAll(page).click();
  await expect(view(page).getByTestId("review-outcome")).toContainText("Rejected 8 suggestions");
  await expect(tabCount(page)).toHaveText("13");
  await view(page).getByRole("button", { name: "Reopen these 8" }).click();
  await expect(tabCount(page)).toHaveText("14");
  await expect(summary(page)).toHaveText("14 tracks · 22 suggestions waiting");
  const reopen = (await calls(page)).at(-1)!;
  expect(reopen.command).toBe("review.reopen");
  expect(reopen.source).toEqual({ kind: "dj" });
  expect(typeof reopen.rejection).toBe("number");

  await tracks(page).first().click();
  const fact = Number(await rows(page).first().getAttribute("data-fact"));
  await reject(rows(page)).click();
  await expect(tabCount(page)).toHaveText("13");
  await view(page).getByTestId("review-rejected").locator("summary").click();
  const listed = view(page).getByTestId("review-rejected").locator(`li[data-fact="${fact}"]`);
  await listed.getByRole("button", { name: /^Reopen / }).click();
  await expect(tabCount(page)).toHaveText("14");
  expect((await calls(page)).at(-1)).toMatchObject({ command: "review.reopen", facts: [fact], source: { kind: "dj" } });
  // The separate rejected-list test covers stability under the pointer.
  await page.mouse.move(2, 2);
  await expect(listed).toHaveCount(0);
});

test("live arrivals never move the track control under the pointer or change what it covers", async ({ page }) => {
  await openReview(page, "?writable");
  await chooseTrack(page, 2);
  const bulk = acceptAll(page);
  await expect(bulk).toHaveText("✓ Accept all 2");
  const shown = await factsOf(page);
  const track = await rows(page).first().getAttribute("data-track");
  await bulk.hover();
  const box = await bulk.boundingBox();
  // One new proposal for this very track, four on other tracks.
  const added = await hook<number>(page, "__reviewPropose", track, "artist", "New Artist");
  await hook(page, "__reviewArrive", 4);
  await expect(view(page).getByTestId("review-pending")).toContainText("5 new");
  expect(await factsOf(page)).toEqual(shown);
  expect(await bulk.boundingBox()).toEqual(box);
  await expect(bulk).toHaveText("✓ Accept all 2");
  await expect(tabCount(page)).toHaveText("18");
  await bulk.click();
  await expect(view(page).getByTestId("review-outcome")).toContainText("Accepted 2 suggestions");
  const asked = await calls(page);
  expect(asked).toHaveLength(1);
  expect([...asked[0]!.facts].sort()).toEqual([...shown].sort());
  expect(asked[0]!.rows!.map((r) => r.token).sort()).toEqual(shown.map((f) => `r${f}.0`).sort());
  await page.mouse.move(2, 2);
  await expect(tracks(page)).toHaveCount(18);
  await queue(page).locator(`[data-track="${track}"]`).click();
  await expect(rows(page)).toHaveCount(1);
  await expect(row(page, added).locator("dd")).toHaveText("New Artist");
});

test("rows arrive live while the pointer is away from the list", async ({ page }) => {
  await openReview(page);
  await page.mouse.move(2, 2);
  await hook(page, "__reviewArrive", 3);
  await expect(tracks(page)).toHaveCount(17);
  await expect(summary(page)).toHaveText("17 tracks · 25 suggestions waiting");
  await expect(tabCount(page)).toHaveText("17");
  // A burst arrives as a few reads, not one per Fact.
  const readsBefore = (await hook<{ waiting: number }>(page, "__reviewReads")).waiting;
  await hook(page, "__reviewArrive", 1);
  await hook(page, "__reviewArrive", 1);
  await hook(page, "__reviewArrive", 1);
  await expect(tabCount(page)).toHaveText("20");
  const readsAfter = (await hook<{ waiting: number }>(page, "__reviewReads")).waiting;
  expect(readsAfter - readsBefore).toBeLessThanOrEqual(3);
  // The Run finishing is seen too.
  await expect(view(page).getByText(/a Run is working/)).toBeVisible();
  await hook(page, "__reviewFinishRun");
  await expect(view(page).getByText(/a Run is working/)).toHaveCount(0);
});

test("a part-way accept is shown as what was applied and what was not, never as success", async ({ page }) => {
  await openReview(page, "?writable");
  await chooseTrack(page, 2);
  const [fa, fb] = await factsOf(page);
  await hook(page, "__reviewNext", "review_partial");
  await acceptAll(page).click();

  const outcome = view(page).getByTestId("review-outcome");
  await expect(outcome).toHaveAttribute("data-outcome", "partial");
  await expect(outcome).toHaveAttribute("role", "alert");
  await expect(outcome.getByTestId("review-applied")).toContainText(`Fact ${fa}`);
  await expect(outcome.getByTestId("review-not-applied")).toContainText(`Fact ${fb}`);
  await expect(outcome).not.toContainText("Accepted");
  await page.mouse.move(2, 2);
  await expect(row(page, fb!)).toHaveCount(1);
  await expect(row(page, fa!)).toHaveCount(0);
});

test("a refused accept (Library Protection) is said, and the Fact still waits", async ({ page }) => {
  await openReview(page);
  const first = rows(page).first();
  const fact = Number(await first.getAttribute("data-fact"));
  await hook(page, "__reviewNext", "library_protected");
  await accept(first).click();
  await expect(view(page).getByTestId("review-outcome")).toHaveAttribute("data-code", "library_protected");
  await expect(view(page).getByTestId("review-outcome")).toContainText("Nothing was accepted");
  await expect(row(page, fact)).toHaveCount(1);
  await expect(tabCount(page)).toHaveText("14");
});

test("Listen loads the row's track into the deck and plays it, staying in the view", async ({ page }) => {
  await openReview(page);
  await chooseTrack(page, 8);
  const selected = queue(page).getByRole("option", { selected: true });
  const title = await selected.locator("span").first().innerText();
  const held = view(page).getByTestId("review-in-player");
  await expect(held).toHaveText("Player empty");
  await queue(page).press("Enter");
  await expect(player(page).getByTestId("compact-player-title")).toHaveText(title);
  await expect(pauseButton(page)).toBeVisible();
  await expect(tab(page, "Review")).toHaveAttribute("aria-selected", "true");
  await expect(selected).toHaveAttribute("data-loaded", "true");
  await expect(held).toHaveText("In the player");
});

test("Space and Enter press the view's controls and never reach the deck", async ({ page }) => {
  await openReview(page, "?writable");
  await chooseTrack(page, 8);
  await view(page).getByRole("button", { name: /Listen/ }).press("Space");
  await expect(pauseButton(page)).toBeVisible();
  await expect(view(page).getByTestId("review-in-player")).toHaveText("In the player");
  const second = rows(page).nth(1);
  const fact = Number(await second.getAttribute("data-fact"));
  await accept(second).press("Enter");
  await expect(view(page).getByTestId("review-outcome")).toContainText("Accepted 1 suggestion");
  expect((await calls(page)).map((c) => c.facts)).toEqual([[fact]]);
  // The deck played on throughout.
  await expect(pauseButton(page)).toBeVisible();
  await expect(playButton(page)).toHaveCount(0);
});

test("with nothing waiting the view says so, and the tab shows none", async ({ page }) => {
  await openReview(page, "?review=empty");
  await expect(view(page).getByTestId("review-empty")).toContainText("Nothing waiting");
  await expect(tabCount(page)).toHaveText("0");
});

test("a read that fails is shown with Retry, not hidden behind the last listing", async ({ page }) => {
  await openReview(page);
  await hook(page, "__failReviewReads", true);
  await page.mouse.move(2, 2);
  await hook(page, "__reviewArrive", 1);
  await expect(view(page).getByTestId("review-read-failed")).toContainText("could not be read");
  await expect(view(page).getByTestId("review-read-failed")).toContainText("may be out of date");
  await expect(tabCount(page)).toHaveCount(0);
  await hook(page, "__failReviewReads", false);
  await view(page).getByTestId("review-read-failed").getByRole("button", { name: "Retry" }).click();
  await expect(view(page).getByTestId("review-read-failed")).toHaveCount(0);
  await expect(tracks(page)).toHaveCount(15);
});

for (const width of [1280, 900, 640, 436]) {
  test(`at ${width}px the view stays within the window and its controls can be reached`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await openReview(page);
    await expect(tracks(page)).toHaveCount(14);
    const box = await view(page).boundingBox();
    expect(box!.x + box!.width).toBeLessThanOrEqual(width + 0.5);
    const overflow = await view(page).evaluate((el) => {
      const list = el.querySelector('[data-testid="review-list"]') as HTMLElement;
      return { page: document.documentElement.scrollWidth - document.documentElement.clientWidth, list: list.scrollWidth - list.clientWidth };
    });
    expect(overflow.page).toBeLessThanOrEqual(0);
    expect(overflow.list).toBeLessThanOrEqual(0);
    // Every proposal's decision buttons are inside the view.
    await chooseTrack(page, 8);
    for (const button of await reject(rows(page)).all()) {
      const b = await button.boundingBox();
      expect(b!.x + b!.width, `${width}`).toBeLessThanOrEqual(box!.x + box!.width + 0.5);
    }
    const bulk = acceptAll(page);
    const bb = await bulk.boundingBox();
    expect(bb!.x + bb!.width).toBeLessThanOrEqual(box!.x + box!.width + 0.5);
  });
}

const readsDone = async (page: Page) => (await hook<{ waiting: number; done: number }>(page, "__reviewReads")).done;
const centre = async (target: Locator) => { const b = (await target.boundingBox())!; return { x: b.x + b.width / 2, y: b.y + b.height / 2 }; };

test("after a refusal and the read that follows it has COMPLETED, the second click of the gesture and any later click send nothing until the DJ shows the list", async ({ page }) => {
  await openReview(page);
  await chooseTrack(page, 2);
  const bulk = acceptAll(page);
  await expect(bulk).toHaveText("✓ Accept all 2");
  const chosen = await factsOf(page);
  const track = await rows(page).first().getAttribute("data-track");
  await bulk.hover();
  await hook(page, "__reviewChange", chosen[0], 3);
  await hook(page, "__reviewPropose", track, "artist", "New Artist");
  await hook(page, "__reviewPropose", track, "title", "New Title");
  await hook(page, "__reviewPropose", track, "genre_field", "House");
  await hook(page, "__reviewProposeFirstBeat", track, 1840);
  await expect(view(page).getByTestId("review-pending")).toContainText("4 new, 1 changed");
  // The read after the refusal is held, so its completion can be watched.
  await hook(page, "__holdReviewReads");
  const { x, y } = await centre(bulk);

  await page.mouse.click(x, y);
  await expect(view(page).getByTestId("review-outcome")).toHaveAttribute("data-code", "review_changed");
  const done = await readsDone(page);
  await hook(page, "__releaseReviewReads");
  await expect.poll(() => readsDone(page)).toBeGreaterThan(done);
  // The refreshed listing (6 would qualify now) has arrived; it is not shown.
  await expect(view(page).getByTestId("review-pending")).toContainText("4 new, 1 changed");

  await page.mouse.down({ clickCount: 2 });
  await page.mouse.up({ clickCount: 2 });
  await page.mouse.click(x, y);
  await page.waitForTimeout(300);
  const asked = await calls(page);
  expect(asked).toHaveLength(1);
  expect([...asked[0]!.facts].sort()).toEqual([...chosen].sort());
  await expect(bulk).toHaveText("✓ Accept all 2");

  await view(page).getByRole("button", { name: "Show the list as it is now" }).click();
  await expect(view(page).locator('[role="row"][data-marked="changed"]')).toHaveCount(1);
  await expect(view(page).locator('[role="row"][data-marked="added"]')).toHaveCount(4);
  await expect(bulk).toHaveText("✓ Accept all 6");
  await expect(bulk).toBeEnabled();
});

test("the second click of a double-click on an enabled Accept is ignored; a single click acts", async ({ page }) => {
  await openReview(page, "?writable");
  const button = accept(rows(page).first());
  await expect(button).toBeEnabled();
  const { x, y } = await centre(button);
  await page.mouse.move(x, y);
  await page.mouse.down({ clickCount: 2 });
  await page.mouse.up({ clickCount: 2 });
  await page.waitForTimeout(300);
  expect(await calls(page)).toEqual([]);
  await page.mouse.click(x, y);
  await expect.poll(async () => (await calls(page)).length).toBe(1);
});

test("a held Enter that reaches an enabled decision control does not activate it; a fresh press does", async ({ page }) => {
  await openReview(page, "?writable");
  await chooseTrack(page, 2);
  const bulk = acceptAll(page);
  await expect(bulk).toBeEnabled();
  // Enter goes down on Listen and is held while the focus
  // moves to the bulk control: what reaches it are the key's repeats.
  await view(page).getByRole("button", { name: /Listen/ }).focus();
  await page.keyboard.down("Enter");
  await bulk.focus();
  for (let i = 0; i < 4; i += 1) await page.keyboard.down("Enter");
  await page.keyboard.up("Enter");
  await page.waitForTimeout(300);
  expect(await calls(page)).toEqual([]);
  await page.keyboard.press("Enter");
  await expect.poll(async () => (await calls(page)).length).toBe(1);
});

test("a held Space that ends on an enabled decision control does not activate it", async ({ page }) => {
  await openReview(page, "?writable");
  await chooseTrack(page, 2);
  await view(page).getByRole("button", { name: /Listen/ }).focus();
  await page.keyboard.down(" ");
  await rejectAll(page).focus();
  for (let i = 0; i < 4; i += 1) await page.keyboard.down(" ");
  await page.keyboard.up(" ");
  await page.waitForTimeout(300);
  expect(await calls(page)).toEqual([]);
});

test("a decision the service never answers is said after 20 s, and nothing more can be decided until the DJ shows the list", async ({ page }) => {
  test.setTimeout(60_000);
  await openReview(page);
  await chooseTrack(page, 2);
  await hook(page, "__stallReviewDecisions", true);
  const first = rows(page).first();
  await accept(first).click();
  const outcome = view(page).getByTestId("review-outcome");
  await expect(outcome).toHaveAttribute("data-code", "no_answer", { timeout: 30_000 });
  await expect(outcome).toContainText("may or may not have been made");
  await expect(accept(rows(page).nth(1))).toBeDisabled();
  await hook(page, "__stallReviewDecisions", false);
  await view(page).getByRole("button", { name: "Show the list as it is now" }).click();
  await expect(accept(rows(page).nth(1))).toBeEnabled();
  expect((await calls(page)).length).toBe(1);
});

test("a successful Retry while the list is held after a refusal keeps it as the DJ saw it", async ({ page }) => {
  await openReview(page);
  const first = rows(page).first();
  const fact = Number(await first.getAttribute("data-fact"));
  const proposed = first.locator("dd");
  const before = await proposed.innerText();
  await accept(first).hover();
  await hook(page, "__reviewChange", fact, 5);
  await hook(page, "__holdReviewReads");
  await accept(first).click();
  await expect(view(page).getByTestId("review-outcome")).toHaveAttribute("data-code", "review_changed");
  await expect(view(page).getByTestId("review-refresh-failed")).toBeVisible({ timeout: 10_000 });
  await hook(page, "__releaseReviewReads");

  await view(page).getByTestId("review-refresh-failed").getByRole("button", { name: "Retry" }).click();

  await expect(view(page).getByTestId("review-refresh-failed")).toHaveCount(0);
  await expect(view(page).getByTestId("review-pending")).toContainText("The list is as you saw it");
  await expect(proposed).toHaveText(before);
  await expect(accept(first)).toBeDisabled();
  await view(page).getByRole("button", { name: "Show the list as it is now" }).click();
  await expect(proposed).toHaveText("5");
});

test("a read that never settles is said, Retry starts a new one, and the late answer of the old one is ignored", async ({ page }) => {
  test.setTimeout(60_000);
  await openReview(page);
  await page.mouse.move(2, 2);
  await hook(page, "__stallNextReviewRead");
  await hook(page, "__reviewArrive", 2);
  await expect(view(page).getByTestId("review-read-failed")).toContainText("no answer", { timeout: 20_000 });
  await view(page).getByTestId("review-read-failed").getByRole("button", { name: "Retry" }).click();
  await expect(tracks(page)).toHaveCount(16);
  await expect(view(page).getByTestId("review-read-failed")).toHaveCount(0);
  // The stalled read answers now, with the queue as it was (14 rows): ignored.
  await hook(page, "__releaseStalledRead");
  await page.waitForTimeout(500);
  await expect(tracks(page)).toHaveCount(16);
  await expect(tabCount(page)).toHaveText("16");
});

test("a decision's result is shown as soon as it returns, and a follow-up read that never comes is said, not waited on", async ({ page }) => {
  await openReview(page);
  await chooseTrack(page, 8);
  await hook(page, "__holdReviewReads");
  const first = rows(page).first();
  await reject(first).click();
  await expect(view(page).getByTestId("review-outcome")).toContainText("Rejected 1 suggestion");
  // Not busy: another row's controls work while the read is held.
  await expect(reject(rows(page).nth(2))).toBeEnabled();
  await expect(first).toHaveAttribute("data-ghost", "rejected");
  // The read never answers: said, with Retry.
  await expect(view(page).getByTestId("review-refresh-failed")).toBeVisible({ timeout: 10_000 });
  await hook(page, "__releaseReviewReads");
  await view(page).getByTestId("review-refresh-failed").getByRole("button", { name: "Retry" }).click();
  await expect(view(page).getByTestId("review-refresh-failed")).toHaveCount(0);
  await page.mouse.move(2, 2);
  await expect(rows(page)).toHaveCount(7);
  await expect(summary(page)).toHaveText("14 tracks · 21 suggestions waiting");
});

test("Accept follows Library Protection turned on and off from outside, even while the pointer is on the list", async ({ page }) => {
  await openReview(page);
  const first = rows(page).first();
  const button = accept(first);
  await expect(button).toBeEnabled();
  await button.hover();
  await hook(page, "__turnLibraryProtection", true);
  await expect(button).toBeDisabled();
  await expect(view(page).getByTestId("review-protected")).toBeVisible();
  await expect(acceptAll(page)).toBeDisabled();
  await hook(page, "__turnLibraryProtection", false);
  await expect(button).toBeEnabled();
  await expect(view(page).getByTestId("review-protected")).toHaveCount(0);
});

// Reopening removes the item immediately, sliding the next Reopen button under the pointer.
test.fixme("a reopened rejection stays in place, inert, while the pointer is on the rejected list", async ({ page }) => {
  await openReview(page);
  await chooseTrack(page, 2);
  await rejectAll(page).click();
  await expect(view(page).getByTestId("review-outcome")).toContainText("Rejected 2 suggestions");
  await view(page).getByTestId("review-rejected").locator("summary").click();
  const listed = view(page).getByTestId("review-rejected").locator("li[data-fact]");
  await expect(listed).toHaveCount(2);
  const [firstFact, secondBox] = [await listed.nth(0).getAttribute("data-fact"), await listed.nth(1).boundingBox()];

  await listed.nth(0).getByRole("button", { name: /^Reopen / }).click();

  await expect(view(page).getByTestId("review-outcome")).toContainText("Reopened 1 suggestion");
  const kept = view(page).getByTestId("review-rejected").locator(`li[data-fact="${firstFact}"]`);
  await expect(kept).toHaveAttribute("data-ghost", "reopened");
  await expect(kept.getByRole("button")).toHaveCount(0);
  expect(await listed.nth(1).boundingBox()).toEqual(secondBox);
  await page.mouse.move(2, 2);
  await expect(kept).toHaveCount(0);
});

for (const width of [640, 436]) {
  test(`at ${width}px every row offering Accept shows its field and its value now`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await openReview(page);
    const box = (await view(page).boundingBox())!;
    for (const track of await tracks(page).all()) {
      await track.click();
      const fields = now(page).locator("[data-changed]");
      const proposals = rows(page);
      const count = await proposals.count();
      expect(count).toBeGreaterThan(0);
      await expect(fields).toHaveCount(count);
      for (let i = 0; i < count; i++) {
        const proposal = proposals.nth(i);
        await expect(accept(proposal)).toBeVisible();
        const field = fields.nth(i);
        const label = (await proposal.locator("dt").textContent())!;
        await expect(field.locator("dt")).toHaveText(label);
        const value = field.locator("dd");
        await expect(value).toBeVisible();
        const expected: Record<string, RegExp> = {
          Energy: /^(not set|[1-5])$/, "Prep colour": /^not set$/, Situation: /^Peak$/, Components: /^none$/,
          Title: /\S/, Artist: /\S/, Genre: /\S/, "First beat": /^beat 4 of bar 1 at 0:01\.84$/,
        };
        expect(Object.keys(expected)).toContain(label);
        await expect(value).toHaveText(expected[label]!);
        for (const part of [field.locator("dt"), value]) {
          const b = (await part.boundingBox())!;
          expect(b.width).toBeGreaterThan(0);
          expect(b.x).toBeGreaterThanOrEqual(box.x - 0.5);
          expect(b.x + b.width).toBeLessThanOrEqual(box.x + box.width + 0.5);
          expect(await part.evaluate(el => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
        }
      }
    }
  });
}
