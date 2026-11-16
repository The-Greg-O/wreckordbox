/**
 * Preferences › Assistant against the mock: the palette's entry opens it,
 * the agent and the Library tools are found, Set up shows what it writes
 * before writing it, and Open in terminal is offered only then. The mock
 * starts nothing. `ASSISTANT_SHOTS=<folder>` also keeps a picture of the
 * pane in each skin listed in `ASSISTANT_SKINS` (default: system).
 */
import { expect, test, type Page } from "@playwright/test";
import process from "node:process";

import { open } from "./compactPlayer";

test.use({ viewport: { width: 1600, height: 1000 }, deviceScaleFactor: 2 });

async function openAssistant(page: Page) {
  await page.keyboard.press("ControlOrMeta+Shift+P");
  const palette = page.getByRole("dialog", { name: "Command palette" });
  await palette.getByRole("combobox", { name: "Search actions" }).fill("assistant");
  await expect(palette.getByRole("option").first()).toHaveAccessibleName(/^Open an assistant in a terminal/);
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("dialog", { name: "Preferences" });
  await expect(dialog.getByRole("tab", { name: "Assistant" })).toHaveAttribute("aria-selected", "true");
  return dialog;
}

test("the Assistant pane sets up its folder after showing what it writes, then offers Open in terminal", async ({ page }) => {
  await open(page);
  const pane = await openAssistant(page);
  await expect(pane.getByTestId("assistant-agent-found")).toContainText("Found: /opt/homebrew/bin/claude");
  await expect(pane.getByTestId("assistant-folder")).toHaveText("~/wreckordbox-assistant");
  await expect(pane.getByTestId("assistant-mcp")).toContainText("wreckordbox-mcp");
  await expect(pane.getByRole("textbox", { name: "Starter prompt" })).toHaveValue(/Don't change anything until I pick one\./);
  const openButton = pane.getByRole("button", { name: "Open in terminal" });
  await expect(openButton).toBeDisabled();

  await pane.getByRole("button", { name: "Set up folder" }).click();
  const review = pane.getByRole("group", { name: "What Set up will do" });
  await expect(review.getByRole("listitem")).toHaveText([".mcp.json will be written", "AGENTS.md will be written", "CLAUDE.md will be written"]);
  const shots = process.env.ASSISTANT_SHOTS;
  const skins = (process.env.ASSISTANT_SKINS ?? "system").split(",");
  const shoot = async (name: string) => {
    if (!shots) return;
    for (const skin of skins) {
      await page.evaluate((choice) => {
        const stored = JSON.parse(localStorage.getItem("rbl.preferences") ?? "{}") as { view?: Record<string, unknown> };
        localStorage.setItem("rbl.preferences", JSON.stringify({ ...stored, view: { ...stored.view, skin: choice } }));
        window.dispatchEvent(new StorageEvent("storage", { key: "rbl.preferences" }));
      }, skin);
      await page.waitForTimeout(150);
      await page.screenshot({ path: `${shots}/assistant-${name}-${skin}.png` });
    }
  };
  await shoot("review");
  await review.getByRole("button", { name: "Write these files" }).click();
  await expect(pane.getByText("Set up: wrote .mcp.json, AGENTS.md, CLAUDE.md.")).toBeVisible();
  await expect(pane.getByTestId("assistant-set-up")).toHaveText("Set up for Claude Code.");
  await expect(openButton).toBeEnabled();
  await openButton.click();
  await expect(pane.getByTestId("assistant-launched")).toHaveText("Opened a terminal running Claude Code in ~/wreckordbox-assistant.");
  await shoot("ready");

  // Codex is remembered, and its own configuration is what Set up offers.
  await pane.getByRole("radio", { name: "Codex" }).check();
  await expect(pane.getByTestId("assistant-agent-found")).toContainText("/opt/homebrew/bin/codex");
  await pane.getByRole("button", { name: "Set up folder" }).click();
  await expect(review.getByRole("listitem").first()).toHaveText(".codex/config.toml will be written");
  const stored = await page.evaluate(() => JSON.parse(localStorage.getItem("rbl.preferences") ?? "{}") as { assistant?: { agent?: string } });
  expect(stored.assistant?.agent).toBe("codex");
  await expect(pane.getByTestId("assistant-first-start")).toContainText("only for a folder you trust");
  await review.getByRole("button", { name: "Cancel" }).click();

  // Antigravity: a workspace plugin, and its own settings only on the button that says so.
  await pane.getByRole("radio", { name: "Antigravity" }).check();
  await expect(pane.getByTestId("assistant-agent-found")).toContainText("/opt/homebrew/bin/agy");
  await pane.getByRole("button", { name: "Set up folder" }).click();
  await expect(review.getByRole("listitem").first()).toHaveText(".agents/plugins/wreckordbox/plugin.json will be written");
  const settings = pane.getByRole("group", { name: "Antigravity's own settings" });
  await expect(settings).toContainText("~/.gemini/config/mcp_config.json");
  await expect(settings.getByRole("button", { name: "Add to Antigravity's settings for every folder" })).toBeEnabled();
  await shoot("antigravity");
});
