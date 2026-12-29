/**
 * Review's queue: Enter loads the selected track into the player and plays
 * it, as the Listen button does, and the bar says what the player holds.
 */
import { expect, test } from "@playwright/test";
import { pauseButton, player, seedShell } from "./compactPlayer";

test("Enter in the queue listens to the selected track, and the bar says what the player holds", async ({ page }) => {
  await seedShell(page);
  await page.goto("/");
  const tab = page.getByRole("tablist", { name: "Views" }).getByRole("tab", { name: "Review" });
  await tab.click();
  const queue = page.getByRole("listbox", { name: "Tracks with something proposed" });
  const held = page.getByTestId("review-in-player");
  await expect(held).toHaveAttribute("data-state", "empty");

  await queue.getByRole("option").first().click();
  await page.keyboard.press("Enter");
  await expect(pauseButton(page)).toBeVisible();
  await expect(held).toHaveAttribute("data-state", "this");
  const first = await player(page).getByTestId("compact-player-title").innerText();
  await expect(tab).toHaveAttribute("aria-selected", "true");

  // Moving down the queue leaves the player on what it holds, and says so.
  await page.keyboard.press("ArrowDown");
  await expect(held).toHaveAttribute("data-state", "other");
  await expect(player(page).getByTestId("compact-player-title")).toHaveText(first);
});
