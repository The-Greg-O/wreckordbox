/**
 * Offline copies in the status line: how many are being made while any
 * are, and the last one that failed (`offline.rs`).
 */
import { offlineProgressNote } from "@/lib/offline";
import { useOfflineStatus } from "@/store/offlineFeed";
import styles from "./StatusLine.module.css";

export function StatusOffline() {
  const status = useOfflineStatus();
  const note = offlineProgressNote(status);
  if (!note) return null;
  return (
    <span className={styles.clip} data-testid="status-offline" title={status?.lastError ? `Last failure: ${status.lastError}` : note}>
      {note}
    </span>
  );
}
