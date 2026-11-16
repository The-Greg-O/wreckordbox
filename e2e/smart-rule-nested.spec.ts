/**
 * The rule line above an intelligent playlist whose rule nests a group:
 * the kind an earlier build saved from a compound Track Filter
 * (`WreckordboxCompound="1"`, e.g. (Key 8A or Am) and Green). The line
 * says the whole rule with the group in brackets, says plainly what
 * rekordbox reads of it (only the conditions outside any group; none, so
 * no tracks, when every condition is in a group), and offers no Edit rule,
 * since the flat editor would drop the group. Nothing is written by
 * reading it.
 *
 * The mock answers the rule as `smart_rule` reads it, set per playlist with
 * `window.__mockSmartRules` (the mock's "Fresh 128s" is `smart-0`). The
 * backend's reading of a stored nested rule is tested in
 * `src-tauri/tests/it/save_filter_playlist.rs`.
 */
import { expect, test, type Page } from "@playwright/test";
import { enableViewShell } from "./helpers";

test.use({ viewport: { width: 1600, height: 1000 } });

const tree = (page: Page) => page.getByTestId("shell-tree");
const ruleLine = (page: Page) => page.getByTestId("smart-rule");

const key = (left: string) => ({ kind: "condition", property: "key", operator: "1", left, right: "", unit: "" });
const green = { kind: "condition", property: "grouping", operator: "1", left: "5", right: "", unit: "" };

async function openWithRule(page: Page, rule: unknown) {
  await enableViewShell(page);
  await page.addInitScript((value) => {
    (window as unknown as { __mockSmartRules: Record<string, unknown> }).__mockSmartRules = { "smart-0": value };
  }, rule);
  await page.goto("/?writable=1");
  await expect(page.getByTestId("browser-title")).toContainText("Tracks)", { timeout: 15_000 });
  await tree(page).getByRole("treeitem").filter({ hasText: "Fresh 128s" }).first().click();
  await expect(page.getByTestId("browser-title")).toContainText("Fresh 128s");
}

test("a rule that nests a group is shown whole, with what rekordbox reads of it, and no Edit rule", async ({ page }) => {
  await openWithRule(page, {
    logic: "all",
    conditions: [{ property: "grouping", operator: "1", left: "5", right: "", unit: "" }],
    nested: [{ kind: "group", logic: "any", items: [key("8A"), key("Am")] }, green],
  });
  const line = ruleLine(page);
  await expect(line).toContainText("Intelligent playlist");
  await expect(line).toContainText("Rule: (Key = “8A” or Key = “Am”) and Color = Green");
  await expect(line).not.toContainText("cannot be shown");
  await expect(line.getByRole("alert")).toHaveText(
    "rekordbox reads this rule differently: it skips the bracketed groups, so there it lists All of: Color = Green. The rule editor cannot change a rule with groups.",
  );
  await expect(line.getByRole("button", { name: "Edit rule" })).toHaveCount(0);
  if (process.env.SHOTS_DIR) await page.screenshot({ path: `${process.env.SHOTS_DIR}/smart-rule-nested.png` });
});

test("a rule of groups alone is shown whole, and rekordbox lists no tracks for it", async ({ page }) => {
  await openWithRule(page, {
    logic: "all",
    conditions: [],
    nested: [{ kind: "group", logic: "any", items: [key("8A"), key("Am")] }, { kind: "group", logic: "any", items: [green, { ...green, left: "2" }] }],
  });
  const line = ruleLine(page);
  await expect(line).toContainText("Rule: (Key = “8A” or Key = “Am”) and (Color = Green or Color = Red)");
  await expect(line.getByRole("alert")).toHaveText(
    "rekordbox reads this rule differently: it skips the bracketed groups, so there it lists no tracks. The rule editor cannot change a rule with groups.",
  );
});

test("a flat rule is said as before, with Edit rule and no warning", async ({ page }) => {
  await openWithRule(page, { logic: "all", conditions: [{ property: "bpm", operator: "5", left: "126", right: "130", unit: "" }] });
  const line = ruleLine(page);
  await expect(line).toContainText("Rule: All of: BPM is in the range 126 to 130");
  await expect(line.getByRole("alert")).toHaveCount(0);
  await expect(line.getByRole("button", { name: "Edit rule" })).toBeVisible();
});

test("a rule with no conditions says it lists no tracks, as both programs read it", async ({ page }) => {
  await openWithRule(page, { logic: "any", conditions: [] });
  await expect(ruleLine(page)).toContainText("Rule: no conditions, so it lists no tracks");
});
