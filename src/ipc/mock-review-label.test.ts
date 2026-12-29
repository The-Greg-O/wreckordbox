import { afterEach, expect, it, vi } from "vitest";
import { createMockBackend } from "./backend-mock";

afterEach(() => vi.unstubAllGlobals());

it("a label acceptance edits the mock Library and one Undo restores its previous spelling", async () => {
  vi.stubGlobal("location", new URL("http://localhost/?review=empty&labelProposal&writable"));
  const backend = createMockBackend({ trackCount: 20 });
  const listing = await backend.reviewWaiting();
  const [label] = listing.facts;
  expect(label?.field).toBe("label");
  expect(label).toMatchObject({ held: true });
  if (!label) throw new Error("missing label proposal");
  const readLabel = async () => (await backend.trackDetails(label.track)).label;
  expect(await readLabel()).toBe(label.before);
  const accepted = await backend.reviewAccept([{ fact: label.fact, token: listing.rowTokens[label.fact]! }]);
  expect(accepted.kind).toBe("done");
  if (accepted.kind !== "done" || accepted.undoEntry === undefined) throw new Error("missing Undo entry");
  expect(await readLabel()).toBe(label.after);
  await backend.reviewUndo(accepted.undoEntry);
  expect(await readLabel()).toBe(label.before);
  expect((await backend.reviewWaiting()).facts).toEqual([label]);
});
