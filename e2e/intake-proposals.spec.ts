/**
 * Intake proposals (pre-filled editable form + Suggestions queue):
 * 1. Suggestions queue in Intake beside Intake/Problems with live track count
 *    (including tracks that already have a Prep colour), player/Wave load,
 *    Space play/pause, keyboard navigation, and drag-to-player.
 * 2. Every proposal kind pre-filled in its native control (Title, Artist,
 *    Genre, Energy, Prep colour, Tags with additions & removals, First beat
 *    with "Show proposed" on the Wave), with provenance, confidence, reason,
 *    and current saved value readable — nothing saved by showing it.
 * 3. Editing proposals before saving & Step 3 rules:
 *    - untouched -> review.accept (same Run/Undo);
 *    - edited -> review.reject + DJ's own edit;
 *    - cleared/dismissed -> review.reject only;
 *    - multi-term tag partially kept -> review.reject + intake.set_tags;
 *    - per-field decide, Y/N keys on focused proposal, and whole-track
 *      "Save and next" advancing to the next waiting track.
 * 4. Live updates via reviewQueueStore without overwriting an active edit
 *    (shows "Newer proposal arrived" with Use newer / Keep mine).
 * 5. Library Protection disables Save & Accept with the reason shown.
 * 6. Review view stays intact and keeps working.
 */
import { expect, test, type Page } from "@playwright/test";
import { player, playButton, pauseButton, seedShell } from "./compactPlayer";

interface ReviewCall {
  command: string;
  facts: number[];
  rows?: { fact: number; token: string }[];
  source: { kind: string };
}

const tab = (page: Page, name: string) => page.getByRole("tablist", { name: "Views" }).getByRole("tab", { name });
const panel = (page: Page) => page.getByRole("region", { name: "Track" });
const suggestionsList = (page: Page) => page.getByRole("listbox", { name: "Suggestions queue" });
const suggestionOptions = (page: Page) => suggestionsList(page).getByRole("option");
const hook = <T,>(page: Page, name: string, ...args: unknown[]) =>
  page.evaluate(([n, a]) => (window as unknown as Record<string, (...x: unknown[]) => T>)[n]!(...a), [name, args] as const);
const reviewCalls = (page: Page) => hook<ReviewCall[]>(page, "__reviewCalls");
const ratingOf = (page: Page, id: string) => hook<number>(page, "__ratingOf", id);
const prepColourOf = (page: Page, id: string) => hook<number>(page, "__prepColourOf", id);
const myTagsOf = (page: Page, id: string) => hook<string[]>(page, "__myTagsOf", id);

async function openSuggestions(page: Page, query = "", protect = false): Promise<void> {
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
  await expect(page.getByTestId("intake-queue-switcher")).toBeVisible();
  await page.getByTestId("intake-switch-suggestions").click();
  await expect(suggestionsList(page)).toBeVisible();
  await expect(suggestionOptions(page).first()).toBeVisible();
}

test("Suggestions queue shows count, includes already-coloured tracks, loads player & Wave, Space plays/pauses, and supports drag to Player band", async ({ page }) => {
  await openSuggestions(page);

  const count = Number(await page.getByTestId("intake-switch-suggestions-count").innerText());
  expect(count).toBeGreaterThan(1);
  // Matches the Review tab's track count.
  await expect(page.getByTestId("shell-tab-count-review")).toHaveText(String(count));

  // Choose first track (the dev:mock showcase track) and verify player + Wave load.
  const first = suggestionOptions(page).first();
  const firstId = (await first.getAttribute("data-track"))!;
  const firstTitle = await first.locator("span").first().innerText();
  await first.click();
  await expect(first).toHaveAttribute("aria-selected", "true");
  await expect(player(page).getByTestId("compact-player-title")).toHaveText(firstTitle);
  await expect(player(page).getByTestId("large-player-detail")).toBeVisible();

  // Space plays and pauses from the queue.
  await suggestionsList(page).focus();
  await expect(playButton(page)).toBeVisible();
  await page.keyboard.press(" ");
  await expect(pauseButton(page)).toBeVisible();
  await page.keyboard.press(" ");
  await expect(playButton(page)).toBeVisible();

  // ArrowDown moves to the second track and loads it.
  await suggestionsList(page).press("ArrowDown");
  const second = suggestionOptions(page).nth(1);
  await expect(second).toHaveAttribute("aria-selected", "true");
  const secondTitle = await second.locator("span").first().innerText();
  await expect(player(page).getByTestId("compact-player-title")).toHaveText(secondTitle);

  // Dragging a row to the Player band loads it too.
  await first.dragTo(player(page));
  await expect(player(page).getByTestId("compact-player-title")).toHaveText(firstTitle);
  await expect(first).toHaveAttribute("aria-selected", "true");

  // Even when Intake is empty (every track coloured), Suggestions still lists tracks with proposals.
  await page.goto("/?intake=empty");
  await expect(page.getByTestId("shell")).toBeVisible({ timeout: 20_000 });
  await tab(page, "Intake").click();
  await expect(page.getByTestId("intake-empty-suggestions")).toBeVisible();
  await page.getByTestId("intake-empty-suggestions").click();
  await expect(suggestionsList(page).locator(`[data-track="${firstId}"]`)).toBeVisible();
});

test("dev:mock showcase track pre-fills every proposal kind with provenance, confidence, reason, saved value, and Show proposed on Wave — saving nothing by showing it", async ({ page }) => {
  await openSuggestions(page);
  const first = suggestionOptions(page).first();
  const id = (await first.getAttribute("data-track"))!;
  const savedTitle = await first.locator("span").first().innerText();
  const savedRating = await ratingOf(page, id);
  const savedColour = await prepColourOf(page, id);
  const savedTags = await myTagsOf(page, id);

  await first.click();
  await expect(panel(page).getByTestId("intake-first-beat-proposal")).toBeVisible();

  // 1. Title pre-filled & marked proposed, with saved value and reason readable.
  const titleInput = panel(page).getByRole("textbox", { name: "Title" });
  await expect(titleInput).toHaveValue(`${savedTitle} (Extended Mix)`);
  await expect(titleInput).toHaveAttribute("data-proposed", "true");
  const titleMeta = panel(page).getByTestId("intake-proposal-meta-title");
  await expect(titleMeta).toContainText("agent tagger · 0.85");
  await expect(titleMeta).toContainText(`now: “${savedTitle}”`);
  await expect(titleMeta).toContainText("Release metadata includes the Extended Mix subtitle");

  // 2. Artist & Genre pre-filled & marked proposed.
  await expect(panel(page).getByRole("textbox", { name: "Artist" })).toHaveAttribute("data-proposed", "true");
  await expect(panel(page).getByTestId("intake-proposal-meta-artist")).toContainText("0.73");
  await expect(panel(page).getByRole("textbox", { name: "Genre" })).toHaveAttribute("data-proposed", "true");
  await expect(panel(page).getByTestId("intake-proposal-meta-genre_field")).toContainText("0.86");

  // 3. Energy pre-selected & marked proposed.
  const proposedEnergy = savedRating === 4 ? 3 : 4;
  const energyRadio = panel(page).getByRole("radiogroup", { name: "Energy" }).getByRole("radio", { name: `Energy ${proposedEnergy}` });
  await expect(energyRadio).toHaveAttribute("aria-checked", "true");
  await expect(energyRadio).toHaveAttribute("data-proposed", "true");
  await expect(panel(page).getByTestId("intake-proposal-meta-energy")).toContainText("0.91");

  // 4. Prep colour pre-selected & marked proposed.
  const cleanChip = panel(page).getByRole("radiogroup", { name: "Prep colour" }).getByRole("radio", { name: "Clean" });
  await expect(cleanChip).toHaveAttribute("aria-checked", "true");
  await expect(cleanChip).toHaveAttribute("data-proposed", "true");
  await expect(panel(page).getByTestId("intake-proposal-meta-prep_colour")).toContainText("tool meter · 0.82");

  // 5. Tags: Situation shows proposed addition (Warm-up dashed) & proposed removal (Peak going);
  // Components shows multi-term proposed additions (Synth, Vocal).
  const situation = panel(page).getByRole("group", { name: "Situation", exact: true });
  await expect(situation.locator('[data-tag="t-warm"]')).toHaveAttribute("data-state", "proposed");
  await expect(situation.locator('[data-tag="t-peak"]')).toHaveAttribute("data-state", "proposed-remove");
  const components = panel(page).getByRole("group", { name: "Components", exact: true });
  await expect(components.locator('[data-tag="t-synth"]')).toHaveAttribute("data-state", "proposed");
  await expect(components.locator('[data-tag="t-vocal"]')).toHaveAttribute("data-state", "proposed");

  // 6. First beat reuses reviewFirstBeat wording & "Show proposed" toggles proposed grid on Wave.
  const fb = panel(page).getByTestId("intake-first-beat-proposal");
  await expect(fb).toContainText("beat 4 of bar 1 at 0:01.84");
  await expect(fb).toContainText("first phrase starts here: 3 landmarks agree");
  await expect(fb).toContainText("adds a memory cue here");
  const showBtn = fb.getByTestId("review-first-beat-show");
  await expect(showBtn).toHaveText("Show proposed");
  await showBtn.click();
  await expect(showBtn).toHaveText("Show current");
  await showBtn.click();
  await expect(showBtn).toHaveText("Show proposed");

  // Nothing was saved just by showing or previewing!
  expect(await reviewCalls(page)).toEqual([]);
  expect(await ratingOf(page, id)).toBe(savedRating);
  expect(await prepColourOf(page, id)).toBe(savedColour);
  expect(await myTagsOf(page, id)).toEqual(savedTags);
});

test("Step 3 save rules: untouched proposals accept, edited proposals reject + write DJ value, dismissed reject only, partial multi-term tag rejects + writes kept terms, and Save advances to next track", async ({ page }) => {
  await openSuggestions(page);
  const first = suggestionOptions(page).first();
  const id = (await first.getAttribute("data-track"))!;
  const secondId = (await suggestionOptions(page).nth(1).getAttribute("data-track"))!;
  await first.click();
  await expect(panel(page).getByTestId("intake-first-beat-proposal")).toBeVisible();

  const factIdOf = async (key: string) =>
    Number(await panel(page).getByTestId(`intake-proposal-meta-${key}`).getAttribute("data-suggestion"));
  const titleFact = await factIdOf("title");
  const artistFact = await factIdOf("artist");
  const genreFact = await factIdOf("genre_field");
  const energyFact = await factIdOf("energy");
  const prepFact = await factIdOf("prep_colour");
  const situationFact = await factIdOf("tag:3");
  const componentsFact = await factIdOf("tag:2");
  const firstBeatFact = await factIdOf("first_beat");

  // Edit Title (changed -> reject + write DJ title).
  await panel(page).getByRole("textbox", { name: "Title" }).fill("DJ Hand Edited Title");
  await expect(panel(page).getByTestId("intake-proposal-meta-title")).toHaveAttribute("data-status", "edited");

  // Edit Energy to 5 (changed -> reject + write Energy 5).
  await panel(page).getByRole("radiogroup", { name: "Energy" }).getByRole("radio", { name: "Energy 5" }).click();
  await expect(panel(page).getByTestId("intake-proposal-meta-energy")).toHaveAttribute("data-status", "edited");

  // Dismiss Artist directly via per-field Reject (reject only, artist stays unchanged).
  await panel(page).getByTestId("intake-proposal-meta-artist").getByRole("button", { name: "Reject proposed Artist" }).click();
  await expect(panel(page).getByTestId("intake-proposal-meta-artist")).toHaveCount(0);

  // Multi-term tag Components (Synth, Vocal): click Vocal to drop it and keep Synth.
  const components = panel(page).getByRole("group", { name: "Components", exact: true });
  await components.locator('[data-tag="t-vocal"]').click();
  await expect(components.locator('[data-tag="t-vocal"]')).toHaveAttribute("data-state", "proposed-dropped");
  await expect(components.locator('[data-tag="t-synth"]')).toHaveAttribute("data-state", "proposed");
  await expect(panel(page).getByTestId("intake-proposal-meta-tag:2")).toHaveAttribute("data-status", "edited");

  // Situation (+Warm-up, -Peak): click Peak to keep it alongside Warm-up.
  const situation = panel(page).getByRole("group", { name: "Situation", exact: true });
  await situation.locator('[data-tag="t-peak"]').click();
  await expect(situation.locator('[data-tag="t-peak"]')).toHaveAttribute("data-state", "set");
  await expect(panel(page).getByTestId("intake-proposal-meta-tag:3")).toHaveAttribute("data-status", "edited");

  // Leave Genre, Prep colour, and First beat untouched -> they should all be ACCEPTED.
  await panel(page).getByTestId("intake-save-proposals").click();

  // After Save, the next waiting track automatically loads.
  await expect(suggestionsList(page).locator(`[data-track="${secondId}"]`)).toHaveAttribute("aria-selected", "true");
  await expect(suggestionsList(page).locator(`[data-track="${id}"]`)).toHaveCount(0);

  // Verify exact commands sent to Review & Library!
  const calls = await reviewCalls(page);
  const accepts = calls.filter((c) => c.command === "review.accept").flatMap((c) => c.facts).sort((a, b) => a - b);
  const rejects = calls.filter((c) => c.command === "review.reject").flatMap((c) => c.facts).sort((a, b) => a - b);
  expect(accepts).toEqual([genreFact, prepFact, firstBeatFact].sort((a, b) => a - b));
  expect(rejects).toEqual([titleFact, artistFact, energyFact, situationFact, componentsFact].sort((a, b) => a - b));

  // Verify DJ's own edits landed in the Library.
  expect(await ratingOf(page, id)).toBe(5);
  expect(await prepColourOf(page, id)).toBe(5);
  const finalTags = await myTagsOf(page, id);
  expect(finalTags).toContain("Synth");
  expect(finalTags).not.toContain("Vocal");
  expect(finalTags).toContain("Peak");
  expect(finalTags).toContain("Warm-up");
});

test("Y and N on focused proposals accept and reject individually, and live arrivals never overwrite an active edit", async ({ page }) => {
  await openSuggestions(page);
  const first = suggestionOptions(page).first();
  const id = (await first.getAttribute("data-track"))!;
  await first.click();

  // Focus Artist proposal meta and press N -> rejects Artist immediately.
  const artistMeta = panel(page).getByTestId("intake-proposal-meta-artist");
  await artistMeta.focus();
  await page.keyboard.press("n");
  await expect(artistMeta).toHaveCount(0);

  // Focus Genre proposal meta and press Y -> accepts Genre immediately.
  const genreMeta = panel(page).getByTestId("intake-proposal-meta-genre_field");
  await genreMeta.focus();
  await page.keyboard.press("y");
  await expect(genreMeta).toHaveCount(0);

  // Edit Title, then simulate a live agent updating the Title proposal -> DJ's text is NEVER overwritten!
  const titleInput = panel(page).getByRole("textbox", { name: "Title" });
  const titleFact = Number(await panel(page).getByTestId("intake-proposal-meta-title").getAttribute("data-suggestion"));
  await titleInput.fill("My Unfinished Edit");
  await hook(page, "__reviewChange", titleFact, "Newer Agent Title");

  await expect(titleInput).toHaveValue("My Unfinished Edit");
  const newerBanner = panel(page).getByTestId("intake-proposal-newer-title");
  await expect(newerBanner).toContainText("Newer Agent Title");

  // "Keep mine" preserves DJ's edit and dismisses the conflict banner.
  await newerBanner.getByRole("button", { name: "Keep mine" }).click();
  await expect(newerBanner).toHaveCount(0);
  await expect(titleInput).toHaveValue("My Unfinished Edit");

  // Live arrival of a brand-new proposal (Artist again) appears immediately without leaving the track.
  await hook(page, "__reviewPropose", id, "artist", "Fresh Live Artist");
  await expect(panel(page).getByRole("textbox", { name: "Artist" })).toHaveValue("Fresh Live Artist");
});

test("Library Protection disables Save and Accept with the reason shown, while Review stays intact", async ({ page }) => {
  await openSuggestions(page, "", true);
  await suggestionOptions(page).first().click();

  await expect(panel(page).getByTestId("intake-protected-note")).toContainText("Library Protection is on");
  await expect(panel(page).getByTestId("intake-save-proposals")).toBeDisabled();
  await expect(panel(page).getByTestId("intake-proposal-meta-title").getByRole("button", { name: "Accept proposed Title" })).toBeDisabled();
  // Reject writes Sidecar only and remains enabled.
  await expect(panel(page).getByTestId("intake-proposal-meta-title").getByRole("button", { name: "Reject proposed Title" })).toBeEnabled();

  // Review view still works unchanged.
  await tab(page, "Review").click();
  await expect(page.getByTestId("review-view")).toBeVisible();
  await expect(page.getByTestId("review-cards")).toBeVisible();
});
