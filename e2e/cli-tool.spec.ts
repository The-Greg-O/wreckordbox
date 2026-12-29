/**
 * Preferences › Advanced › Others › Command-line tool (wbx-lan): the macOS
 * app carries `wreckordbox` and `wreckordbox-mcp`, and this links them into
 * ~/.local/bin. The mock offers it only with `?cliTool`, as only the macOS
 * app does.
 */
import { expect, test, type Page } from "@playwright/test";
import { enableViewShell } from "./helpers";

async function openOthers(page: Page, query: string) {
  await enableViewShell(page);
  await page.goto(`/${query}`);
  await expect(page.getByTestId("browser-title")).toContainText("Tracks)");
  await page.keyboard.press("ControlOrMeta+Shift+P");
  const palette = page.getByRole("dialog", { name: "Command palette" });
  await palette.getByRole("combobox", { name: "Search actions" }).fill("Preferences");
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("dialog", { name: "Preferences" });
  await dialog.getByRole("tab", { name: "Advanced" }).click();
  await dialog.getByRole("tab", { name: "Others", exact: true }).click();
  await expect(dialog.getByRole("region", { name: "History" })).toBeVisible();
  return dialog;
}

test("the command-line tool is installed and removed from Preferences, with its exact path", async ({ page }) => {
  const dialog = await openOthers(page, "?cliTool");
  const section = dialog.getByRole("region", { name: "Command-line tool" });
  await expect(section).toContainText("/Users/dj/.local/bin/wreckordbox");
  await expect(section).toContainText("Not installed");
  await section.getByRole("button", { name: "Install the command-line tool" }).click();
  await expect(section.getByRole("button", { name: "Remove the command-line tool" })).toBeVisible();
  await expect(section.locator("code")).toHaveText('export PATH="$HOME/.local/bin:$PATH"');
  const shots = process.env.WBX_SHOTS;
  if (shots) await dialog.screenshot({ path: `${shots}/preferences-command-line-tool.png` });
  await section.getByRole("button", { name: "Remove the command-line tool" }).click();
  await expect(section).toContainText("Not installed");
});

test("the section is not there where the app does not carry the tool", async ({ page }) => {
  const dialog = await openOthers(page, "");
  await expect(dialog.getByRole("region", { name: "Command-line tool" })).toHaveCount(0);
});

test("a first start with no rekordbox Library on this Mac asks to create one in the view shell too", async ({ page }) => {
  await enableViewShell(page);
  await page.goto("/?nolibrary");
  const dialog = page.getByRole("dialog", { name: "No rekordbox Library" });
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText("/Pioneer/rekordbox/master.db");
  await expect(dialog.getByRole("button")).toHaveText(["Create", "Quit"]);
  const shots = process.env.WBX_SHOTS;
  if (shots) await page.screenshot({ path: `${shots}/first-start-no-library.png` });
});
