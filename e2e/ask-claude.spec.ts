/**
 * "Ask Claude" against the mock (which starts nothing): the top bar's
 * button and the first start both open it; one click writes the folder and
 * opens Claude, in the desktop app or a terminal; a folder with other
 * settings in it is never changed from here. `CLAUDE_SHOTS=<folder>` also
 * keeps a picture of each step.
 */
import { expect, test, type Page } from "@playwright/test";
import process from "node:process";

import { open, seedShell } from "./compactPlayer";

test.use({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2 });

const dialog = (page: Page) => page.getByTestId("claude-dialog");
const shots = process.env.CLAUDE_SHOTS;
const shoot = async (page: Page, name: string) => {
  if (shots) await page.screenshot({ path: `${shots}/${name}.png` });
};

for (const [choice, step] of [
  ["claudeDesktop", "press Send"],
  ["claude", "whether to trust the folder"],
] as const) {
  test(`one click opens ${choice} and says what comes next`, async ({ page }) => {
    await open(page);
    await page.getByTestId("ask-claude").click();
    await expect(dialog(page).getByRole("heading", { name: "Ask Claude" })).toBeVisible();
    await expect(dialog(page)).toContainText("~/wreckordbox-assistant");
    const card = dialog(page).getByTestId(`claude-choice-${choice}`);
    await expect(card.getByRole("button", { name: "Open" })).toBeEnabled();
    await shoot(page, "ask-claude");
    await card.getByRole("button", { name: "Open" }).click();
    await expect(dialog(page).getByRole("heading", { name: "Claude is opening" })).toBeVisible();
    await expect(dialog(page)).toContainText(step);
    await shoot(page, `opening-${choice}`);
    await dialog(page).getByRole("button", { name: "Done" }).click();
    await expect(dialog(page)).toHaveCount(0);
  });
}

test("the first start goes from the copy straight to Ask Claude", async ({ page }) => {
  await seedShell(page);
  await page.goto("/?firstrun");
  const welcome = page.getByTestId("welcome");
  await expect(welcome).toBeVisible();
  await shoot(page, "welcome");
  await welcome.getByRole("button", { name: "Make a copy of my Library and start" }).click();
  await welcome.getByRole("button", { name: "Ask Claude" }).click({ timeout: 10_000 });
  await expect(welcome).toHaveCount(0);
  await expect(dialog(page).getByTestId("claude-library")).toContainText("It works on the copy of your Library.");
  await shoot(page, "after-copy");
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toHaveCount(0);
});

test("tracks from before the first copy are set aside from Intake, and can be brought in", async ({ page }) => {
  await open(page, "?intakeSetAside=0");
  await page.getByRole("tablist", { name: "Views" }).getByRole("tab", { name: "Intake" }).click();
  const line = page.getByTestId("intake-before-copy");
  await expect(page.getByTestId("intake-empty")).toContainText("Nothing new to prepare.");
  await expect(line).toContainText(/tracks you already had are set aside/);
  await expect(page.getByTestId("shell-tab-count-intake")).toHaveText("0");
  await shoot(page, "intake-empty");
  await line.getByRole("button", { name: "Prepare them too" }).click();
  await expect(page.getByTestId("intake-view")).toBeVisible();
  await expect(line).toContainText(/tracks you already had are in Intake/);
  await shoot(page, "intake-brought-in");
  await line.getByRole("button", { name: "Set them aside" }).click();
  await expect(page.getByTestId("intake-empty")).toBeVisible();
});
