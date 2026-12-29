import { expect, it } from "vitest";
import { tagSaveMessage } from "./tagSaveMessage";

it("a Library without a Tag schema is the ordinary case: the tags are saved, and that is all it says", () => {
  expect(tagSaveMessage({ factsNotRecorded: ["Tag schema unavailable: no Tag schema is set up"] })).toBe("Tags saved.");
  expect(tagSaveMessage({ factsNotRecorded: ["Tag schema unavailable: No such file or directory (os error 2)"] })).toBe("Tags saved.");
  expect(tagSaveMessage({ factsNotRecorded: [] })).toBe("Tags saved.");
});
it("a schema that exists but cannot be used is said without schema or file-system words", () => {
  const said = tagSaveMessage({ factsNotRecorded: ["Tag schema unavailable: unknown dimension kind at line 4"] });
  expect(said).toBe("Tags saved. Your tag list file could not be read, so they were not also noted as your own decision.");
  expect(said).not.toMatch(/schema|os error|No such file|Sidecar/i);
});
it("keeps other recording failures visible without duplication", () => {
  expect(tagSaveMessage({ factsNotRecorded: ["The Sidecar is busy.", "The Sidecar is busy."] })).toBe(
    "Tags saved. They were not also noted as your own decision: The Sidecar is busy.",
  );
});
