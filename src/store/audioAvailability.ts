/**
 * Whether a track's audio file is gone, as the window's rows draw it (their
 * `!`): one answer per track, and the newest look at the disk decides it
 * (review finding 3.1).
 *
 * The disk is looked at when a track is loaded onto a deck (`track_missing`),
 * when a list's rows are read (the backend looks as it sends them, unless
 * the disk is slow: `missingUnchecked`), by the follow-up check for those
 * slow rows (`tracks_missing`, `missingSettle`), and again for the one row
 * selected (`track_missing`). Every one of them is told here, and every
 * shell row draws what is kept here, whichever list it is in: a row's own
 * flag only stands in for a track nothing has been told about yet. Each
 * answer is stamped from one counter when its question is put, not when it
 * comes back, so an answer that was slow to arrive does not undo a newer one.
 *
 * A reload of the Library (an edit, a relocate: `library:changed`, or a
 * Library opened: `library:ready`) makes every answer before it old: they
 * are dropped, an answer still out is ignored when it lands, and the rows
 * read again say what is true now. A file that comes back loses its `!`, a
 * file that goes after the track was played gains it.
 */
import { useSyncExternalStore } from "react";

import { getBackend } from "@/ipc/client";
import type { RowDto } from "@/ipc/types";

interface Answer {
  missing: boolean;
  /** When the question was put (`audioEvidenceStamp`). */
  at: number;
}

let clock = 0;
/** Answers to questions put before this were for a Library since read again. */
let floor = 0;
const answers = new Map<string, Answer>();
const listeners = new Set<() => void>();
let watching = false;

function tell(): void {
  for (const listener of listeners) listener();
}

/** Forgets every answer when the backend says the Library was read again. */
function watch(): void {
  if (watching) return;
  watching = true;
  void getBackend()
    .then((backend) => {
      backend.onLibraryChanged(() => forgetAudioAvailability());
      backend.onLibraryReady(() => forgetAudioAvailability());
    })
    .catch(() => {
      // No backend yet: the next subscriber or answer tries again.
      watching = false;
    });
}

const subscribe = (listener: () => void) => {
  watch();
  listeners.add(listener);
  return () => { listeners.delete(listener); };
};

/** A stamp for a question about to be put to the disk: later questions get larger ones. */
export function audioEvidenceStamp(): number {
  clock += 1;
  return clock;
}

function take(track: string, missing: boolean, at: number): boolean {
  if (at < floor) return false;
  const before = answers.get(track);
  if (before !== undefined && before.at > at) return false;
  answers.set(track, { missing, at });
  return before?.missing !== missing;
}

/** What the disk said about `track`'s file, for the question stamped `at` (now by default). */
export function noteAudioAvailability(track: string, missing: boolean, at = audioEvidenceStamp()): void {
  watch();
  if (take(track, missing, at)) tell();
}

/** Several answers to one question stamped `at`, told to the rows once. */
export function noteAudioAvailabilities(found: Iterable<readonly [string, boolean]>, at: number): void {
  watch();
  let changed = false;
  for (const [track, missing] of found) changed = take(track, missing, at) || changed;
  if (changed) tell();
}

/**
 * What `rows`, read by a request stamped `at`, say of their files: the
 * backend looked as it sent them. A row the disk did not answer for in time
 * says nothing, and a loose file or a Stick's row is not a Library track.
 */
export function noteRowsRead(rows: readonly RowDto[], at: number): void {
  noteAudioAvailabilities(
    rows.filter((row) => row.missingUnchecked !== true && /^\d+$/.test(row.id)).map((row) => [row.id, row.missing === true] as const),
    at,
  );
}

/** Drops every answer, and any still out, as after a reload of the Library. */
export function forgetAudioAvailability(): void {
  floor = audioEvidenceStamp();
  if (answers.size === 0) return;
  answers.clear();
  tell();
}

/**
 * Whether `track`'s file is gone: the newest answer told here, else what
 * the row says (`listed`) while nothing has been told about it.
 */
export function useMissingAudio(track: string, listed = false): boolean {
  return useSyncExternalStore(subscribe, () => answers.get(track)?.missing ?? listed);
}
