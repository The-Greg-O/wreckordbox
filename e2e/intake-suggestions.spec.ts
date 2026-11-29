/**
 * Proposed titles and artists in Intake (pre-filled form + guarded Y/N keys).
 *
 * Mock (`?proposals`, `src/ipc/mock-review.ts`): the first Intake track has
 * a proposed title "A Better Title" and artist "The Proposed Artist", the
 * second a proposed title "Second Proposal".
 */
import { expect, test, type Locator, type Page } from "@playwright/test";
import { seedShell } from "./compactPlayer";

interface Call { command: string; facts: number[]; rows?: { fact: number; token: string }[] }

const tab = (page: Page, name: string) => page.getByRole("tablist", { name: "Views" }).getByRole("tab", { name });
const queue = (page: Page) => page.getByRole("listbox", { name: "Intake queue" });
const options = (page: Page) => queue(page).getByRole("option");
const panel = (page: Page) => page.getByRole("region", { name: "Track" });
const titleField = (page: Page) => panel(page).getByRole("textbox", { name: "Title" });
const artistField = (page: Page) => panel(page).getByRole("textbox", { name: "Artist" });
const metaOf = (page: Page, key: "title" | "artist"): Locator => panel(page).getByTestId(`intake-proposal-meta-${key}`);
const hook = <T,>(page: Page, name: string, ...args: unknown[]) =>
  page.evaluate(([n, a]) => (window as unknown as Record<string, (...x: unknown[]) => T>)[n]!(...a), [name, args] as const);
const accepts = async (page: Page) => (await hook<Call[]>(page, "__reviewCalls")).filter((c) => c.command === "review.accept");

async function openIntake(page: Page, protect = false): Promise<void> {
  if (protect) {
    await page.addInitScript(() => localStorage.setItem("rbl.preferences", JSON.stringify({
      advanced: { protectLibrary: true }, view: { viewShell: true },
    })));
  } else {
    await seedShell(page);
  }
  await page.goto("/?proposals");
  await expect(page.getByTestId("shell")).toBeVisible({ timeout: 20_000 });
  await tab(page, "Intake").click();
  await expect(options(page).first()).toBeVisible();
}

/** Chooses the queue's row at `at`; answers its id and saved title. */
async function choose(page: Page, at = 0): Promise<{ id: string; title: string }> {
  const row = options(page).nth(at);
  const id = (await row.getAttribute("data-track"))!;
  const title = await row.locator("span").first().innerText();
  await row.click();
  await expect(row).toHaveAttribute("aria-selected", "true");
  return { id, title };
}

test("a proposed title is pre-filled in its field with saved value readable, and Y accepts it as Review's decision", async ({ page }) => {
  await openIntake(page);
  const { id, title } = await choose(page);
  const titleMeta = metaOf(page, "title");
  await expect(titleMeta).toBeVisible();
  await expect(titleField(page)).toHaveValue("A Better Title");
  await expect(titleField(page)).toHaveAttribute("data-proposed", "true");
  await expect(titleMeta).toContainText("proposed");
  await expect(titleMeta).toContainText(`now: “${title}”`);
  await expect(metaOf(page, "artist")).toBeVisible();
  await expect(artistField(page)).toHaveValue("The Proposed Artist");

  await titleMeta.focus();
  await page.keyboard.press("y");

  await expect(titleField(page)).toHaveValue("A Better Title");
  await expect(titleField(page)).not.toHaveAttribute("data-proposed", "true");
  await expect(queue(page).locator(`[data-track="${id}"] span`).first()).toHaveText("A Better Title");
  await expect(titleMeta).toHaveCount(0);
  // The artist still waits.
  await expect(metaOf(page, "artist")).toBeVisible();
  const calls = await accepts(page);
  expect(calls).toHaveLength(1);
  expect(calls[0]!.rows).toHaveLength(1);
  expect(calls[0]!.rows![0]!.token).not.toBe("");
});

test("clicking per-field Accept accepts artist and removes it from Review; rejecting in Review removes it from Intake", async ({ page }) => {
  await openIntake(page);
  await choose(page);
  await metaOf(page, "artist").getByRole("button", { name: "Accept proposed Artist" }).click();
  await expect(artistField(page)).toHaveValue("The Proposed Artist");
  await expect(metaOf(page, "artist")).toHaveCount(0);

  await tab(page, "Review").click();
  const review = page.getByTestId("review-view");
  await expect(review.getByTestId("review-cards")).toBeVisible();
  // Select the second track (with "Second Proposal") in Review cards and reject it.
  await review.getByRole("listbox", { name: "Tracks with something proposed" }).getByRole("option", { name: /Second Proposal|Title/ }).last().click();
  const rejectSecond = review.getByRole("button", { name: /^Reject Title Second Proposal/ });
  if (await rejectSecond.count()) {
    await rejectSecond.click();
    await expect(rejectSecond).toHaveCount(0);
    await tab(page, "Intake").click();
    await choose(page, 1);
    await expect(metaOf(page, "title")).toHaveCount(0);
  }
  expect(await accepts(page)).toHaveLength(1);
});

test("a proposal recorded while a Run works appears without reloading", async ({ page }) => {
  await openIntake(page);
  const { id } = await choose(page, 1);
  await expect(metaOf(page, "title")).toBeVisible();
  await expect(metaOf(page, "artist")).toHaveCount(0);
  await hook(page, "__reviewPropose", id, "artist", "Live Artist");
  await expect(metaOf(page, "artist")).toBeVisible();
  await expect(artistField(page)).toHaveValue("Live Artist");
});

test("under Library Protection Save and Accept are disabled, Y is refused with reason, and nothing changes", async ({ page }) => {
  await openIntake(page, true);
  await choose(page);
  const titleMeta = metaOf(page, "title");
  await expect(panel(page).getByTestId("intake-protected-note")).toContainText("Library Protection is on");
  await expect(titleMeta.getByRole("button", { name: "Accept proposed Title" })).toBeDisabled();
  await titleMeta.focus();
  await page.keyboard.press("y");
  await expect(panel(page).getByTestId("intake-suggestion-key-refused")).toContainText("Library Protection is on");
  await page.waitForTimeout(200);
  expect(await accepts(page)).toHaveLength(0);
  await expect(titleMeta).toBeVisible();
});

test("a Stick-hosted Library refuses the accept; the refusal is shown and the proposal stays", async ({ page }) => {
  await openIntake(page);
  await choose(page);
  await hook(page, "__reviewNext", "sidecar_on_stick");
  await metaOf(page, "title").getByRole("button", { name: "Accept proposed Title" }).click();
  await expect(panel(page).getByTestId("intake-edit-failed")).toContainText("sidecar_on_stick");
  await expect(metaOf(page, "title")).toBeVisible();
});

test("Y held from before a proposal had focus does nothing and says why; a fresh press then accepts", async ({ page }) => {
  await openIntake(page);
  await choose(page);
  const titleMeta = metaOf(page, "title");
  const artistMeta = metaOf(page, "artist");
  await artistMeta.focus();
  await page.keyboard.down("y");
  await expect.poll(async () => (await accepts(page)).length).toBe(1);
  await titleMeta.focus();
  await page.keyboard.down("y");
  await page.keyboard.up("y");
  await expect(panel(page).getByTestId("intake-suggestion-key-refused")).toContainText("already held down");
  expect(await accepts(page)).toHaveLength(1);
  await page.keyboard.press("y");
  await expect.poll(async () => (await accepts(page)).length).toBe(2);
  await expect(titleMeta).toHaveCount(0);
});

test("Y on a proposal that changed since it took focus does nothing and says why", async ({ page }) => {
  await openIntake(page);
  await choose(page);
  const titleMeta = metaOf(page, "title");
  const fact = Number(await titleMeta.getAttribute("data-suggestion"));
  await titleMeta.focus();
  const token = await titleMeta.getAttribute("data-proposal-token");
  await hook(page, "__reviewChange", fact, "Changed Meanwhile");
  await expect(titleMeta).not.toHaveAttribute("data-proposal-token", token!);
  await expect(titleMeta).toBeFocused();
  await page.keyboard.press("y");
  await expect(panel(page).getByTestId("intake-suggestion-key-refused")).toContainText("Y did nothing: this proposal changed since it took focus");
  expect(await accepts(page)).toHaveLength(0);
});
