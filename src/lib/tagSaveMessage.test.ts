import { expect, it } from "vitest";
import { tagSaveMessage } from "./tagSaveMessage";

it("reports native save and missing schema as one partial outcome", () => {
  expect(tagSaveMessage({ factsNotRecorded: ["Tag schema unavailable: no Tag schema is set up"] })).toBe(
    "Tags saved in the Library; no separate record was kept because no Tag schema is set up.",
  );
  expect(tagSaveMessage({ factsNotRecorded: [] })).toBe("Tags saved.");
});
it("keeps other recording failures visible without duplication", () => {
  expect(tagSaveMessage({ factsNotRecorded: ["The Sidecar is busy.", "The Sidecar is busy."] })).toBe(
    "Tags saved in the Library; the separate record could not be kept: The Sidecar is busy.",
  );
});
