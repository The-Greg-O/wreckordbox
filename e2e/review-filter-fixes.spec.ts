import { expect, test } from "@playwright/test";
import { seedShell, load, player, size, jumpForward, elapsedSeconds, engine } from "./compactPlayer";

test("confidence keeps typed decimals, pasted comma decimals and arrow steps", async ({ page }) => {
  await seedShell(page);
  await page.goto("/?writable");
  await page.getByRole("tab", { name: /Review/ }).click();
  const input = page.getByRole("spinbutton", { name: /Confidence for Run 41/ });
  await input.fill("");
  await input.pressSequentially("0.85");
  await expect(input).toHaveValue("0.85");
  await input.fill("0,85");
  await input.press("Tab");
  await expect(input).toHaveValue("0.85");
  await input.press("ArrowUp");
  await expect(input).toHaveValue("0.90");
  await input.press("ArrowDown");
  await expect(input).toHaveValue("0.85");
});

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
  await page.getByRole("button", { name: "Show detail waveform" }).click();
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

for (const verb of ["accept", "reject"] as const) test(`Review filters ${verb} by field and confidence and confirms the exact count`, async ({ page }) => {
  await seedShell(page);
  await page.goto("/?writable");
  await page.getByRole("tab", { name: /Review/ }).click();
  await page.getByRole("combobox", { name: "Review field" }).selectOption("energy");
  await page.getByRole("spinbutton", { name: "Minimum confidence" }).fill(verb === "accept" ? "0.85" : "0");
  if (verb === "reject") await page.getByRole("spinbutton", { name: "Reject ceiling" }).fill("1");
  const rows = page.getByTestId("review-view").locator('[role="row"][data-fact]');
  const facts = await rows.evaluateAll(els => els.map(el => Number(el.getAttribute("data-fact"))));
  expect(facts.length).toBeGreaterThan(0);
  for (const row of await rows.all()) await expect(row.getByRole("cell").nth(2)).toHaveText("Energy");
  await page.getByTestId("review-view").locator("[data-testid=review-filters]").getByRole("button", { name: new RegExp(`^${verb === "accept" ? "Accept" : "Reject"} \\d+ Energy suggestion`) }).click();
  const dialog = page.getByRole("alertdialog", { name: "Confirm Review decision" });
  await expect(dialog).toContainText(`${verb === "accept" ? "Accept" : "Reject"} ${facts.length} Energy suggestions`);
  await page.evaluate(fact => (window as unknown as { __reviewChange: (id: number, value: number) => void }).__reviewChange(fact, 5), facts[0]!);
  await dialog.getByRole("button", { name: `Confirm ${verb}` }).click();
  await expect(page.getByTestId("review-outcome")).toContainText(`${verb === "accept" ? "Accepted" : "Rejected"} ${facts.length - 1} suggestion`);
  await expect(page.getByTestId("review-outcome")).toContainText("Skipped 1");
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
