import { expect, test } from "@playwright/test";
import { seedShell } from "./compactPlayer";

for (const verb of ["Accept", "Reject"] as const) {
  test(`the DJ can ${verb.toLowerCase()} a held label in Review`, async ({ page }) => {
    await seedShell(page);
    await page.goto("/?writable&review=empty&labelProposal");
    await page.getByRole("tab", { name: /Review/ }).click();
    const proposal = page.getByTestId("review-card-proposed").locator('[role="row"][data-field="label"]');
    await expect(proposal).toContainText("Cloud Loom");
    await expect(proposal).toContainText("held by lookup check: the candidate gives no duration");
    const confidence = proposal.getByRole("cell").nth(2);
    await expect(confidence).toContainText("0.40");
    await expect(confidence).toContainText("held");
    await expect(confidence).toHaveAttribute("title", /catalogue\.example/);
    await proposal.getByRole("button", { name: new RegExp(`^${verb} `) }).click();
    await expect(page.getByTestId("review-outcome")).toContainText(`${verb}ed 1 suggestion.`);
  });
}
