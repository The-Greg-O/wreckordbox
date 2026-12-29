/**
 * What the deck needs of the large player's control row before the row
 * itself is on screen. The row (`IntakeCueRow.tsx`) is loaded on demand,
 * with Intake's large player or the Library's waveform drawer, to keep it
 * out of the start-up bundle; these two stay with the deck.
 */
import { useEffect, useState } from "react";

import { deckWrites, type TrackWriteFailure } from "@/lib/trackWrites";

/** `0:32.1`: minutes, seconds and tenths, as the render prints a pad's cue. */
export function padTime(ms: number): string {
  const tenths = Math.max(0, Math.floor(ms / 100));
  const minutes = Math.floor(tenths / 600);
  const seconds = Math.floor((tenths % 600) / 10);
  return `${minutes}:${String(seconds).padStart(2, "0")}.${tenths % 10}`;
}

/** The loaded track's failed cue and grid writes, kept current. */
export function useTrackWriteFailures(track: string | null): TrackWriteFailure[] {
  const [failures, setFailures] = useState<TrackWriteFailure[]>([]);
  useEffect(() => {
    const read = () => setFailures(track === null ? [] : deckWrites.failures().filter((f) => f.track === track));
    read();
    return deckWrites.subscribe(read);
  }, [track]);
  return failures;
}
