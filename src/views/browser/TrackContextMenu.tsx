/**
 * The Library's track menu with its Split entry. A component of its own so
 * that the Stems read and a running split's progress re-render the open menu
 * and never the track list. The split joins the shell's queue
 * (`src/store/stemSplits.ts`); the status line shows how it goes.
 */
import { ContextMenu, type ContextMenuProps } from "@/components/ContextMenu";
import type { TrackAction } from "@/lib/contextMenus";
import { splitMenuEntry, splitOffer, withSplit } from "@/lib/splitOffer";
import { startSplit } from "@/store/startSplit";
import { useStemSplit, useStemsStatus } from "@/store/stemSplits";

export interface TrackContextMenuProps extends ContextMenuProps<TrackAction> {
  /** The track to offer Split for, or `null` to leave the entry out. */
  track: { id: string; title: string } | null;
  /** How many tracks the menu is over. */
  selected: number;
}

export function TrackContextMenu({ track, selected, rows, onChoose, ...menu }: TrackContextMenuProps) {
  const split = useStemSplit(track?.id ?? null);
  const { read } = useStemsStatus(track?.id ?? null, split?.phase ?? null);
  if (track === null) return <ContextMenu {...menu} rows={rows} onChoose={onChoose} />;
  const offer = splitOffer(track.id, split, read);
  return (
    <ContextMenu
      {...menu}
      rows={withSplit(rows, splitMenuEntry(offer, selected))}
      onChoose={(action) => {
        if (action === "splitStems") void startSplit(track, offer, read);
        else onChoose(action);
      }}
    />
  );
}
