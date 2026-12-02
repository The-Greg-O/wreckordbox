import { expect, test } from "@playwright/test";
import { seedShell, load, player, size, jumpForward, elapsedSeconds, engine } from "./compactPlayer";

test("large player exposes editable BPM and one-click tempo correction", async ({ page }) => {
  await load(page, "?writable");
  await page.getByRole("tab", { name: /Intake/ }).click();
  const bpm = page.getByRole("textbox", { name: "Grid BPM", exact: true });
  await expect(bpm).toBeEnabled();
  await bpm.fill("70.50");
  await bpm.press("Enter");
  await page.getByRole("button", { name: "Double grid BPM", exact: true }).click();
  await expect(bpm).toHaveValue("141.00");
  await page.getByRole("button", { name: "Halve grid BPM", exact: true }).click();
  await expect(bpm).toHaveValue("70.50");
  await page.getByRole("tab", { name: /Library/ }).click();
  await expect(page.getByRole("button", { name: "Hide detail waveform" })).toBeVisible();
  await page.getByRole("button", { name: "Double grid BPM", exact: true }).click();
  await expect(bpm).toHaveValue("141.00");
  await page.evaluate(() => (window as unknown as { __menu: (id: string) => void }).__menu("undo"));
  await expect(bpm).toHaveValue("70.50");
});

test("paused beat jump updates the readout and overview immediately", async ({ page }) => {
  await load(page);
  await size(page, 32).click();
  const head = player(page).getByTestId("compact-player-head");
  const before = await head.getAttribute("style");
  await jumpForward(page).click();
  await expect.poll(() => elapsedSeconds(page)).toBeGreaterThan(1);
  expect(await head.getAttribute("style")).not.toBe(before);
  expect(Math.abs((await engine(page)).a - await elapsedSeconds(page))).toBeLessThan(0.11);
});

test("phrase label seeks exactly to its start", async ({ page }) => {
  await load(page);
  const phrase = player(page).getByTestId("compact-player-phrases").locator('[data-phrase]').nth(1);
  const fraction = await phrase.evaluate(el => parseFloat((el as HTMLElement).style.left) / 100);
  const text = await player(page).getByTestId("compact-player-position").innerText();
  const match = text.match(/\/ (\d+):(\d+)/)!;
  const total = Number(match[1]) * 60 + Number(match[2]);
  await phrase.click();
  await expect.poll(async () => (await engine(page)).a).toBeCloseTo(fraction * total, 1);
});

for (const verb of ["Accept", "Reject"] as const) test(`Review shows confidence and applies one ${verb} decision on the card`, async ({ page }) => {
  await seedShell(page);
  await page.goto("/?writable");
  await page.getByRole("tab", { name: /Review/ }).click();
  const proposal = page.getByTestId("review-card-proposed").getByRole("row").first();
  await expect(proposal.getByRole("cell").nth(2)).toContainText(/\d\.\d{2}/);
  const decide = proposal.getByRole("button", { name: new RegExp(`^${verb} `) });
  await decide.click();
  await expect(page.getByTestId("review-outcome")).toContainText(`${verb}ed 1 suggestion.`);
});

test("missing audio is marked in the shell row and refused in its status line", async ({ page }) => {
  await seedShell(page);
  await page.goto("/?missing=1");
  await expect(page.getByTestId("shell")).toBeVisible({ timeout: 20000 });
  const rows = page.getByRole("tabpanel").locator('[role="row"][aria-selected]');
  await expect(rows.first()).toBeVisible();
  const missing = rows.nth(1);
  await missing.locator('[data-col="title"]').dblclick();
  await expect(page.getByRole("alert")).toContainText("file could not be found");
  await expect(missing.getByRole("img", { name: "File is Missing" })).toBeVisible();
});
