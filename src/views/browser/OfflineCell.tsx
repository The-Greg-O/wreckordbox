/**
 * The Offline column's cell: whether the track plays from its offline copy,
 * is streamed from a cloud mount, is being copied, or has a STALE copy
 * (`lib/offline.ts`). Subscribed to the live changes on its own, so a copy's
 * progress redraws this cell and nothing else of the row.
 */
import { useSyncExternalStore } from "react";

import type { RowDto } from "@/ipc/types";
import { offlineCell, offlineLabel, offlineTooltip, subscribeOffline } from "@/lib/offline";
import { ensureOfflineFeed } from "@/store/offlineFeed";
import styles from "./OfflineCell.module.css";

export function OfflineCell({ row, tooltips }: { row: Pick<RowDto, "id" | "offline">; tooltips: boolean }) {
  ensureOfflineFeed();
  // A string, so an unrelated track's change leaves this cell alone.
  const key = useSyncExternalStore(subscribeOffline, () => {
    const cell = offlineCell(row);
    return `${cell.state}:${cell.progress ?? ""}`;
  });
  const [state = "local", progress = ""] = key.split(":");
  const cell = { state: state as ReturnType<typeof offlineCell>["state"], ...(progress === "" ? {} : { progress: Number(progress) }) };
  if (cell.state === "local") return null;
  // The stale copy's warning is said whether or not tooltips are on.
  const title = tooltips || cell.state === "stale" ? offlineTooltip(cell) : undefined;
  return (
    <span className={styles.offline} data-offline={cell.state} title={title}>
      <span className={styles.mark} aria-hidden />
      <span className={styles.label}>{offlineLabel(cell)}</span>
      {cell.state === "copying" && cell.progress !== undefined ? (
        <span className={styles.bar} aria-hidden style={{ width: `${Math.round(cell.progress * 100)}%` }} />
      ) : null}
    </span>
  );
}
