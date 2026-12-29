/**
 * What asking to split a track's Stems would do now, for the large player's
 * Stems control and the Library's track menu alike: nothing (and why), a
 * plain split, or one that asks first because current Stems are replaced.
 */
import type { MenuEntry, MenuRow, TrackAction } from "./contextMenus";
import { splitLine, type Split } from "./stemSplits";
import type { StemsStatus } from "./stemsStatus";

export type StemsRead =
  | { status: "reading" }
  | { status: "read"; value: StemsStatus }
  | { status: "failed"; message: string };

export type SplitOffer =
  | { kind: "split" | "again" }
  /** `why` is the whole reason, `short` a few words for a menu entry. */
  | { kind: "none"; why: string; short: string | null };

const none = (why: string, short: string | null): SplitOffer => ({ kind: "none", why, short });

export function splitOffer(id: string, split: Split | null, read: StemsRead): SplitOffer {
  if (split?.phase === "queued") return none(splitLine(split), "queued");
  if (split?.phase === "running") return none(splitLine(split), "splitting now");
  if (read.status === "reading") return none("Reading…", null);
  if (read.status === "failed") return none(`Could not read Stems: ${read.message}`, "could not read Stems");
  const { separating, unavailable, engineMissing, state } = read.value;
  if (separating === id) return none("Being split by another client", "splitting now");
  if (unavailable) return none(unavailable.message, unavailable.code === "track_file_missing" ? "audio file missing" : "Stems unavailable");
  if (engineMissing !== null) return none(engineMissing, "separation engine not installed");
  return { kind: state === "current" ? "again" : "split" };
}

export const SPLIT_LABEL = "Split into Stems";

/** The menu's entry: greyed with its reason in the label, as a greyed entry has no tooltip. */
export function splitMenuEntry(offer: SplitOffer, selected: number): MenuEntry<TrackAction> {
  if (selected > 1) return { label: `${SPLIT_LABEL} (one track at a time)`, action: null };
  if (offer.kind === "none") return { label: offer.short === null ? SPLIT_LABEL : `${SPLIT_LABEL} (${offer.short})`, action: null };
  return { label: offer.kind === "again" ? `${SPLIT_LABEL} again…` : SPLIT_LABEL, action: "splitStems", needs: "track" };
}

/** The track menu with the entry after Analysis Lock, among what is done to a track's audio. */
export function withSplit(rows: readonly MenuRow<TrackAction>[], entry: MenuEntry<TrackAction>): readonly MenuRow<TrackAction>[] {
  return rows.flatMap((row) => row !== "-" && row.label === "Analysis Lock" ? [row, entry] : [row]);
}
