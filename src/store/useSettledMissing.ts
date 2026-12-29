/**
 * Whether each row's audio file is gone, for a list that reads its own rows
 * (Intake's queue) rather than through `useTrackView` (wbx-oeb).
 *
 * A row says so itself when the disk answered in time. One that came
 * `missingUnchecked` is asked about through the window's one follow-up
 * check (`missingSettle`), and the answer is kept here until the row comes
 * with its own. An answer belongs to the Library it was asked of: after any
 * reload (an edit, a relocate) what was kept is dropped and an answer still
 * out is ignored, so a file made good is never marked from before.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { getBackend } from "@/ipc/client";
import type { RowDto } from "@/ipc/types";
import { forgetMissingAsker, settleMissingSoon, type MissingAsker } from "@/lib/missingSettle";
import { audioEvidenceStamp, noteAudioAvailabilities } from "@/store/audioAvailability";

export function useSettledMissing(rows: readonly RowDto[]): (row: RowDto) => boolean {
  const shown = useRef(rows);
  shown.current = rows;
  const answers = useRef(new Map<string, boolean>());
  const epoch = useRef(0);
  const [, redraw] = useState(0);
  const asker = useRef<MissingAsker | null>(null);
  asker.current ??= {
    next: (max, skip) => {
      const asked = epoch.current;
      const ids = shown.current
        .filter((row) => row.missingUnchecked === true && !answers.current.has(row.id) && !skip.has(row.id))
        .slice(0, max)
        .map((row) => row.id);
      if (ids.length === 0) return null;
      const at = audioEvidenceStamp();
      return {
        ids,
        settle: (gone, unanswered) => {
          if (epoch.current !== asked) return;
          const told = ids.filter((id) => !unanswered.has(id));
          for (const id of told) answers.current.set(id, gone.has(id));
          // The window's one answer per track (`audioAvailability`), which the rows draw;
          // a track whose disk did not say gets no answer, so nothing claims it is there.
          noteAudioAvailabilities(told.map((id) => [id, gone.has(id)] as const), at);
          redraw((n) => n + 1);
        },
      };
    },
  };

  useEffect(() => {
    let live = true;
    let stop: (() => void) | undefined;
    void getBackend().then((backend) => {
      if (!live) return;
      stop = backend.onLibraryReady(() => {
        epoch.current += 1;
        answers.current.clear();
        redraw((n) => n + 1);
        if (asker.current) settleMissingSoon(asker.current);
      });
    });
    const own = asker.current;
    return () => {
      live = false;
      stop?.();
      if (own) forgetMissingAsker(own);
    };
  }, []);

  useEffect(() => {
    // A row that now says so itself needs no kept answer.
    for (const row of rows) if (row.missingUnchecked !== true) answers.current.delete(row.id);
    if (asker.current && rows.some((row) => row.missingUnchecked === true && !answers.current.has(row.id))) {
      settleMissingSoon(asker.current);
    }
  }, [rows]);

  return useCallback(
    (row: RowDto) => (row.missingUnchecked === true ? answers.current.get(row.id) === true : row.missing === true),
    [],
  );
}
