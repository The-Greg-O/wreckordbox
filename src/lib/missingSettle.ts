/**
 * The one follow-up check of files the row path could not wait for (wbx-oeb).
 *
 * A page of rows does not wait on the disk past a short budget; rows whose
 * file was not answered for arrive marked `missingUnchecked`, and the list
 * asks about them afterwards. That question waits on the disk for as long as
 * the disk takes, and on a mount that has stopped answering (the laptop
 * offline, the Drive still mounted) that is for good. So there is one such
 * question out at a time for the whole window, however many lists and pages
 * have rows to ask about: the rest wait their turn here, as ids still worth
 * asking when the turn comes, not as calls.
 */
import { getBackend } from "@/ipc/client";

/** The most ids one question carries; the backend looks at no more per call. */
export const SETTLE_BATCH = 128;

/** One question about to be put, and where its answer goes. */
export interface MissingQuestion {
  ids: string[];
  /** `gone`: those of `ids` whose file is not there. */
  settle: (gone: ReadonlySet<string>) => void;
}

/** A list with rows to ask about. */
export interface MissingAsker {
  /**
   * What to ask now, read when the turn comes: rows scrolled away, fetched
   * again or already answered since are not asked about. `null` for nothing.
   */
  next: (max: number) => MissingQuestion | null;
}

const waiting = new Set<MissingAsker>();
let out = false;

/** Puts `asker` in line; a no-op for one already there. */
export function settleMissingSoon(asker: MissingAsker): void {
  waiting.add(asker);
  void pump();
}

/** Takes `asker` out of the line, as when its list goes away. */
export function forgetMissingAsker(asker: MissingAsker): void {
  waiting.delete(asker);
}

async function pump(): Promise<void> {
  if (out) return;
  out = true;
  try {
    for (;;) {
      const asker = waiting.values().next().value;
      if (!asker) return;
      // To the back of the line, so two lists take turns.
      waiting.delete(asker);
      const question = asker.next(SETTLE_BATCH);
      if (!question || question.ids.length === 0) continue;
      waiting.add(asker);
      try {
        const backend = await getBackend();
        question.settle(new Set(await backend.tracksMissing(question.ids)));
      } catch {
        // The disk is not answering or the Library went away: this list
        // asks again when its next page lands, not in a loop here.
        waiting.delete(asker);
      }
    }
  } finally {
    out = false;
  }
}
