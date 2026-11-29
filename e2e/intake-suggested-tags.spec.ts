/**
 * Proposed tags in Intake (pre-filled editable dimension columns).
 *
 * Mock (`?tagSchema=five&tagProposals`): the first Intake track has a
 * proposed Situation "Warm-up" (dimension "setting", confidence 0.84) while
 * already carrying "Peak". Proposed additions are dashed and pre-selected;
 * clicking takes them off before saving; per-field ✓ / Y accepts via
 * `review.accept`; ✕ / N rejects via `review.reject`.
 */
import { expect, test, type Locator, type Page } from "@playwright/test";
import { seedShell } from "./compactPlayer";
import { announce, LATTE, rgb } from "./lightPalettes";

interface Call { command: string; facts: number[]; rows?: { fact: number; token: string }[] }

const tab = (page: Page, name: string) => page.getByRole("tablist", { name: "Views" }).getByRole("tab", { name });
const options = (page: Page) => page.getByRole("listbox", { name: "Intake queue" }).getByRole("option");
const panel = (page: Page) => page.getByRole("region", { name: "Track" });
const tags = (page: Page) => page.getByRole("region", { name: "Tags" });
const situation = (page: Page) => tags(page).getByRole("group", { name: "Situation", exact: true });
const tagBtn = (scope: Locator, id: string) => scope.locator(`button[data-tag="${id}"]`);
const hook = <T,>(page: Page, name: string, ...args: unknown[]) =>
  page.evaluate(([n, a]) => (window as unknown as Record<string, (...x: unknown[]) => T>)[n]!(...a), [name, args] as const);
const accepts = async (page: Page) => (await hook<Call[]>(page, "__reviewCalls")).filter((c) => c.command === "review.accept");
const myTags = (page: Page, id: string) => hook<string[]>(page, "__myTagsOf", id);

async function openIntake(page: Page, query = "?tagSchema=five&tagProposals", protect = false): Promise<void> {
  if (protect) {
    await page.addInitScript(() => localStorage.setItem("rbl.preferences", JSON.stringify({
      advanced: { protectLibrary: true }, view: { viewShell: true },
    })));
  } else {
    await seedShell(page);
  }
  await page.goto(`/${query}`);
  await expect(page.getByTestId("shell")).toBeVisible({ timeout: 20_000 });
  await tab(page, "Intake").click();
  await expect(options(page).first()).toBeVisible();
}

async function choose(page: Page, at = 0): Promise<{ id: string; title: string }> {
  const row = options(page).nth(at);
  const id = (await row.getAttribute("data-track"))!;
  const title = await row.locator("span").first().innerText();
  await row.click();
  await expect(tags(page)).toHaveAttribute("data-track", id);
  await expect(situation(page)).toBeVisible();
  return { id, title };
}

test("a proposed tag is dashed and pre-selected, and per-field Accept accepts it via Review's decision", async ({ page }) => {
  await openIntake(page);
  const { id } = await choose(page);
  const warm = tagBtn(situation(page), "warm-up");
  await expect(warm).toBeVisible();
  await expect(warm).toContainText("proposed");
  await expect(warm).toHaveAttribute("aria-pressed", "true");
  await expect(warm).toHaveAttribute("data-state", "proposed");
  const dashed = await warm.evaluate((el) => getComputedStyle(el).borderTopStyle);
  expect(dashed).toBe("dashed");
  // Nothing written until accepted!
  expect(await myTags(page, id)).not.toContain("Warm-up");
  expect(await myTags(page, id)).toContain("Peak");

  await panel(page).getByTestId("intake-proposal-meta-tag:setting").getByRole("button", { name: "Accept proposed Situation" }).click();

  await expect(warm).toHaveAttribute("data-state", "set");
  await expect(warm).toHaveAttribute("aria-pressed", "true");
  expect(await myTags(page, id)).toContain("Warm-up");
  expect(await myTags(page, id)).toContain("Peak");
  const calls = await accepts(page);
  expect(calls).toHaveLength(1);
  expect(calls[0]!.rows).toHaveLength(1);
  expect(calls[0]!.rows![0]!.token).not.toBe("");
});

test("clicking a proposed tag takes it off before saving (dismissing it); Y accepts directly", async ({ page }) => {
  await openIntake(page);
  const { id } = await choose(page);
  const warm = tagBtn(situation(page), "warm-up");
  const meta = panel(page).getByTestId("intake-proposal-meta-tag:setting");

  // Click Warm-up to drop the proposed addition -> matches saved [Peak] -> dismissed.
  await warm.click();
  await expect(warm).toHaveAttribute("data-state", "proposed-dropped");
  await expect(meta).toHaveAttribute("data-status", "dismissed");
  expect(await myTags(page, id)).not.toContain("Warm-up");

  // Click again to include it back -> untouched proposed; press Y on it to accept!
  await warm.click();
  await expect(warm).toHaveAttribute("data-state", "proposed");
  await warm.focus();
  await page.keyboard.press("y");
  await expect(meta).toHaveCount(0);
  expect(await myTags(page, id)).toEqual(expect.arrayContaining(["Peak", "Warm-up"]));
});

test("a single-tag dimension's proposal shows the current tag as going and accepting replaces it", async ({ page }) => {
  await openIntake(page, "?tagSchema=deckTree&tagProposals");
  const { id } = await choose(page);
  const vocals = tags(page).getByRole("group", { name: "Vocals", exact: true });
  await tagBtn(vocals, "male").click();
  await expect(tagBtn(vocals, "male")).toHaveAttribute("aria-pressed", "true");
  await hook(page, "__reviewProposeTag", id, "vocals", ["female"], "Female", "Vocals");
  await expect(tagBtn(vocals, "female")).toHaveAttribute("data-state", "proposed");
  await expect(tagBtn(vocals, "male")).toHaveAttribute("data-state", "proposed-remove");

  await panel(page).getByTestId("intake-proposal-meta-tag:vocals").getByRole("button", { name: "Accept proposed Vocals" }).click();
  await expect(tagBtn(vocals, "female")).toHaveAttribute("data-state", "set");
  await expect(tagBtn(vocals, "male")).toHaveAttribute("aria-pressed", "false");
});

test("a live tag proposal appears without reloading, and Library Protection disables Accept", async ({ page }) => {
  await openIntake(page, "?tagSchema=five&tagProposals", true);
  await choose(page);
  const meta = panel(page).getByTestId("intake-proposal-meta-tag:setting");
  await expect(meta.getByRole("button", { name: "Accept proposed Situation" })).toBeDisabled();
  await expect(meta.getByRole("button", { name: "Reject proposed Situation" })).toBeEnabled();

  const second = await choose(page, 1);
  await hook(page, "__reviewProposeTag", second.id, "setting", ["peak"], "Peak", "Situation");
  await expect(tagBtn(situation(page), "peak")).toHaveAttribute("data-state", "proposed");
});

test("under a light theme the proposed tag's name is the theme text, not the yellow", async ({ page }) => {
  await openIntake(page);
  await choose(page);
  const warm = tagBtn(situation(page), "warm-up");
  await announce(page, { roles: LATTE, font: null });
  await expect(page.locator("html")).toHaveAttribute("data-theme-mode", "light");
  const colors = await warm.evaluate((el) => {
    const chip = getComputedStyle(el);
    const mark = el.querySelector("span");
    return { name: chip.color, mark: mark ? getComputedStyle(mark).color : "", border: chip.borderTopStyle };
  });
  expect(colors.border).toBe("dashed");
  expect(colors.name).toBe(rgb(LATTE.text));
  expect(colors.mark).not.toBe(rgb("#e0af68"));
  expect(colors.name).not.toBe(rgb("#e0af68"));
});
