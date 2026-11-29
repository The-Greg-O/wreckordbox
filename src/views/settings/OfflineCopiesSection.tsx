/**
 * Preferences › Advanced › Database › Offline copies (`offline.rs`): the
 * folder copies are kept in, with a chooser, whether every track on a cloud
 * mount is kept offline, and what the folder holds. The settings are the
 * backend's own file in wreckordbox's data folder, so the Library service
 * and the command line read the same folder.
 */
import { useState } from "react";

import { getBackend } from "@/ipc/client";
import type { OfflineStatus } from "@/ipc/types";
import { errorMessage } from "@/lib/errorMessage";
import { formatBytes } from "@/lib/format";
import { setOfflineStatus } from "@/lib/offline";
import { useOfflineStatus } from "@/store/offlineFeed";
import { Button, Note, Section, Toggle } from "./controls";
import styles from "./Preferences.module.css";

/** The section a Preferences target opens at. */
export const OFFLINE_COPIES_SECTION = "offline-copies";

export function OfflineCopiesSection() {
  const status = useOfflineStatus();
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);

  const save = async (folder: string | null, keepAll: boolean) => {
    setBusy(true);
    setFailed(null);
    try {
      const backend = await getBackend();
      const next: OfflineStatus = await backend.offline.setSettings(folder, keepAll);
      setOfflineStatus(next);
    } catch (error) {
      setFailed(errorMessage(error));
    } finally {
      setBusy(false);
    }
  };
  const choose = async () => {
    const backend = await getBackend();
    const picked = await backend.offline.chooseFolder();
    if (picked !== null && status) await save(picked, status.keepAll);
  };

  if (status && !status.available) {
    return (
      <Section title="Offline copies" id={OFFLINE_COPIES_SECTION}>
        <Note>Offline copies need wreckordbox&apos;s data folder, and this session has none.</Note>
      </Section>
    );
  }
  return (
    <Section title="Offline copies" id={OFFLINE_COPIES_SECTION}>
      <Note>
        A track on a cloud mount can be kept as a copy on this machine, which wreckordbox plays, analyses and
        loads onto a Stick in its place. The Library keeps pointing at the original. Choose &quot;Make available
        offline&quot; on tracks in the list.
      </Note>
      <dl className={styles.facts}>
        <dt>Copies</dt>
        <dd data-testid="offline-count">{status ? status.count.toLocaleString() : "—"}</dd>
        <dt>Size</dt>
        <dd data-testid="offline-bytes">{status ? formatBytes(status.bytes) || "0 B" : "—"}</dd>
        {status && status.copying > 0 ? <><dt>Copying</dt><dd>{status.copying.toLocaleString()}</dd></> : null}
      </dl>
      <p className={styles.path} title={status?.folder} data-testid="offline-folder">{status?.folder ?? ""}</p>
      <div className={styles.actions} data-gap-above="">
        <Button disabled={busy || !status} onClick={() => { void choose(); }}>Choose folder…</Button>
        <Button disabled={busy || !status?.customFolder} onClick={() => { if (status) void save(null, status.keepAll); }}>
          Use the default folder
        </Button>
      </div>
      <Note>Copies already made stay in the folder they were made in; a new folder starts empty.</Note>
      <Toggle
        label="Keep every track available offline"
        checked={status?.keepAll ?? false}
        disabled={busy || !status}
        onChange={(on) => { if (status) void save(status.customFolder ? status.folder : null, on); }}
      />
      <Note>
        Copies every track on a cloud mount that has none, a couple at a time, when the Library opens and as
        tracks are added. A copy whose original changed is marked STALE, never refreshed unasked.
      </Note>
      {status?.lastError ? <Note failed>Last copy that failed: {status.lastError}</Note> : null}
      {failed ? <Note failed>{failed}</Note> : null}
    </Section>
  );
}
