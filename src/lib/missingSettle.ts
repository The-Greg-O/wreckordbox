/**
 * The one follow-up check of files the row path could not wait for (wbx-oeb).
 *
 * A page of rows does not wait on the disk past a short budget; rows whose
 * file was not answered for arrive marked `missingUnchecked`, and the list
 * asks about them afterwards. That question waits a few seconds for each
 * disk the rows are on. So there is one such question out at a time for the
 * whole window, however many lists and pages have rows to ask about: the
 * rest wait their turn here, as ids still worth asking when the turn comes,
 * not as calls.
 *
 * A mount that has stopped answering (the laptop offline, the Drive still
 * mounted) leaves its own rows unanswered and no others (wbx-u4v): the
 * answer names them, the rows on every other disk are settled, and the
 * unanswered ones are left out of the questions here until they are tried
 * again a little later.
 */
import { getBackend } from "@/ipc/client";

/** The most ids one question carries; the backend looks at no more per call. */
export const SETTLE_BATCH = 128;

/** How long ids whose disk did not answer are left before they are asked about again. */
export const SETTLE_RETRY_MS = 15_000;

/** One question about to be put, and where its answer goes. */
export interface MissingQuestion {
  ids: string[];
  /**
   * `gone`: those of `ids` whose file is not there. `unanswered`: those
   * whose disk did not say; nothing is known of them, so they stay as they
   * are. Every other id has its file.
   */
  settle: (gone: ReadonlySet<string>, unanswered: ReadonlySet<string>) => void;
}

/** A list with rows to ask about. */
export interface MissingAsker {
  /**
   * What to ask now, read when the turn comes: rows scrolled away, fetched
   * again or already answered since are not asked about, nor are the ids
   * in `skip` (their disk has just not answered). `null` for nothing.
   */
  next: (max: number, skip: ReadonlySet<string>) => MissingQuestion | null;
}

const waiting = new Set<MissingAsker>();
/** Ids whose disk did not answer, and the lists that hold them, until the next try. */
const silent = new Set<string>();
const parked = new Set<MissingAsker>();
let retry: ReturnType<typeof setTimeout> | undefined;
let out = false;

/** Puts `asker` in line; a no-op for one already there. */
export function settleMissingSoon(asker: MissingAsker): void {
  waiting.add(asker);
  void pump();
}

/** Takes `asker` out of the line, as when its list goes away. */
export function forgetMissingAsker(asker: MissingAsker): void {
  waiting.delete(asker);
  parked.delete(asker);
}

/** Asks again, later, about the ids whose disk did not answer. */
function tryAgainLater(asker: MissingAsker): void {
  parked.add(asker);
  retry ??= setTimeout(() => {
    retry = undefined;
    silent.clear();
    for (const one of parked) waiting.add(one);
    parked.clear();
    void pump();
  }, SETTLE_RETRY_MS);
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
      const question = asker.next(SETTLE_BATCH, silent);
      if (!question || question.ids.length === 0) continue;
      waiting.add(asker);
      try {
        const backend = await getBackend();
        const { gone, unanswered } = await backend.tracksMissing(question.ids);
        for (const id of unanswered) silent.add(id);
        question.settle(new Set(gone), new Set(unanswered));
        if (unanswered.length > 0) tryAgainLater(asker);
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
