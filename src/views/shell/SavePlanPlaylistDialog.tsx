import { useEffect, useId, useMemo, useRef, useState } from "react";
import type { TreeNode } from "@/ipc/types";
import { defaultSaveFolder, folderOptions, readLastSaveFolder } from "@/lib/setPlanTreeHelpers";
import styles from "./SavePlanPlaylistDialog.module.css";

export function SavePlanPlaylistDialog({
  initialName,
  tree,
  lastFolderId,
  busy = false,
  error = null,
  onSave,
  onCancel,
}: {
  initialName: string;
  tree: readonly TreeNode[];
  lastFolderId?: string | null | undefined;
  busy?: boolean;
  error?: string | null;
  onSave: (name: string, folder: string | null) => void;
  onCancel: () => void;
}) {
  const titleId = useId();
  const folders = useMemo(() => folderOptions(tree), [tree]);
  const [name, setName] = useState(initialName);
  const [folder, setFolder] = useState<string>(() =>
    defaultSaveFolder(folders, lastFolderId !== undefined ? lastFolderId : readLastSaveFolder()),
  );
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    inputRef.current?.focus();
    inputRef.current?.select();
  }, []);

  const submit = (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = name.trim();
    if (!trimmed || busy) return;
    onSave(trimmed, folder === "" ? null : folder);
  };

  return (
    <div
      className={styles.backdrop}
      onMouseDown={e => { if (e.target === e.currentTarget && !busy) onCancel(); }}
      onKeyDown={e => { if (e.key === "Escape" && !busy) { e.stopPropagation(); onCancel(); } }}
    >
      <div className={styles.dialog} role="dialog" aria-modal="true" aria-labelledby={titleId}>
        <h3 id={titleId} className={styles.title}>Save Set plan as playlist</h3>
        <form onSubmit={submit} className={styles.form}>
          <label className={styles.field}>
            <span>Playlist name</span>
            <input
              ref={inputRef}
              type="text"
              value={name}
              disabled={busy}
              onChange={e => setName(e.target.value)}
              placeholder="Playlist name"
            />
          </label>
          <label className={styles.field}>
            <span>Folder</span>
            <select value={folder} disabled={busy} onChange={e => setFolder(e.target.value)}>
              <option value="">Playlists (top level)</option>
              {folders.map(f => (
                <option key={f.id} value={f.id}>{f.label}</option>
              ))}
            </select>
          </label>
          {error ? <p className={styles.error} role="alert">{error}</p> : null}
          <div className={styles.actions}>
            <button type="button" disabled={busy} onClick={onCancel}>Cancel</button>
            <button type="submit" className={styles.primary} disabled={busy || name.trim() === ""}>
              {busy ? "Saving…" : "Save as playlist"}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
}
