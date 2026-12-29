/**
 * The Preferences window in a tile: a tiling desktop gives it a third of the
 * screen, so every pane fits the main window's least width with nothing cut
 * off at the right. (With a wider least size the window was shown squeezed
 * into its tile, text and all.)
 */
import { expect, test } from "@playwright/test";

// Use the built mock on Playwright's preview server.
test.use({ baseURL: `http://localhost:${(Number(process.env.E2E_PORT) || 1420) + 1}` });

for (const width of [360, 470, 670, 797]) {
  test(`every pane fits a window ${width}px wide`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await page.goto("/#preferences/view");
    const panes = page.getByRole("navigation").getByRole("tab");
    await expect(panes.first()).toBeVisible();
    for (const pane of await panes.all()) {
      const name = await pane.innerText();
      await pane.click();
      await expect(pane).toHaveAttribute("aria-selected", "true");
      const cut = await page.evaluate(() => [...document.querySelectorAll("body *")]
        .filter((el) => { const box = el.getBoundingClientRect(); return box.width > 0 && box.right > window.innerWidth + 1; })
        .map((el) => `${el.tagName} ${el.textContent?.slice(0, 30) ?? ""}`));
      expect(cut, name).toEqual([]);
    }
  });
}
