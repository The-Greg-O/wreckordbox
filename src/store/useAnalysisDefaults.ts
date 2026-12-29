/**
 * Leaves this window's analysis preferences where `wreckordbox tracks
 * analyze` reads them, at start and on every change: the preferences live in
 * the window's own storage, which no other program sees.
 */
import { useEffect } from "react";

import { getBackend } from "@/ipc/client";
import { bpmRangeLimits, type AnalysisPreferences } from "@/lib/preferences";

/** One after another, so the last choice is the one that stays. */
let last: Promise<void> = Promise.resolve();

export function useAnalysisDefaults({ mode, bpmRange, detectKey, keyNotation, firstBeatCue }: AnalysisPreferences): void {
  useEffect(() => {
    last = last.then(async () => {
      try {
        const backend = await getBackend();
        await backend.setAnalysisDefaults({
          mode, ...bpmRangeLimits(bpmRange), detectKey, keyNotation: keyNotation ?? "classic", firstBeatCue,
        });
      } catch (e) {
        console.warn("the analysis settings were not left for the command line", e);
      }
    });
  }, [mode, bpmRange, detectKey, keyNotation, firstBeatCue]);
}
