import { useCallback, useEffect, useState } from "react";
import { getBackend } from "@/ipc/client";
import type { TreeNode } from "@/ipc/types";
import type { PlaylistViewMode } from "@/lib/playlistSetView";
import type { SetPlan } from "@/lib/setPlan";
import { runSetPlanChange } from "@/lib/setPlanChange";
import { ancestorFolderIds, writeLastSaveFolder } from "@/lib/setPlanTreeHelpers";
import type { PlanDraft } from "./SetPlanView";
import { SavePlanPlaylistDialog } from "./SavePlanPlaylistDialog";

/**
 * Coordinates Set plan mutations from the Tree and from playlist Set view:
 * Rename, Delete (with confirmation), Save as playlist… (dialog + Library
 * Protection + open in Set view), Open saved playlist, and Plan from playlist.
 */
export function useSetPlanTreeActions({
  tree,
  readOnly,
  explainEditLock,
  confirmDelete,
  refuse,
  notify,
  drafts,
  selectedPlanId,
  selectPlan,
  refreshPlans,
  setSelectedNode,
  setPlaylistMode,
  onRevealFolders,
}: {
  tree: readonly TreeNode[];
  readOnly: boolean;
  explainEditLock: () => void;
  confirmDelete: (question: string) => Promise<boolean>;
  refuse: (message: string) => void;
  notify: (message: string) => void;
  drafts: Map<number, PlanDraft>;
  selectedPlanId: number | null;
  selectPlan: (id: number | null) => void;
  refreshPlans: () => Promise<void>;
  setSelectedNode: (node: TreeNode) => void;
  setPlaylistMode: (playlistId: string, mode: PlaylistViewMode) => void;
  onRevealFolders?: ((folderIds: readonly string[]) => void) | undefined;
}) {
  const [saveDialog, setSaveDialog] = useState<{ id: number; name: string } | null>(null);
  const [saveBusy, setSaveBusy] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  // Playlist newly created by `setplans.to_playlist`: open it in Set view once it lands in `tree`.
  const [pendingOpenPlaylist, setPendingOpenPlaylist] = useState<string | null>(null);

  const openPlaylistNode = useCallback((node: TreeNode) => {
    const ancestors = ancestorFolderIds(tree, node.id);
    if (ancestors.length > 0) onRevealFolders?.(ancestors);
    selectPlan(null);
    setPlaylistMode(node.id, "set");
    setSelectedNode(node);
  }, [tree, onRevealFolders, selectPlan, setPlaylistMode, setSelectedNode]);

  const onOpenSavedPlaylist = useCallback((playlistId: string) => {
    const node = tree.find(n => n.id === playlistId && n.kind === "playlist");
    if (!node) {
      refuse("The saved playlist is no longer in the Library.");
      return;
    }
    openPlaylistNode(node);
  }, [tree, openPlaylistNode, refuse]);

  useEffect(() => {
    if (!pendingOpenPlaylist) return;
    const node = tree.find(n => n.id === pendingOpenPlaylist && n.kind === "playlist");
    if (!node) return;
    setPendingOpenPlaylist(null);
    openPlaylistNode(node);
  }, [pendingOpenPlaylist, tree, openPlaylistNode]);

  const onRenameSetPlan = useCallback((id: number, name: string) => {
    void (async () => {
      const backend = await getBackend();
      const res = await runSetPlanChange(backend, "setplans.rename", { id, name });
      if (!res.ok) {
        refuse(res.message);
        return;
      }
      const held = drafts.get(id);
      if (held) {
        drafts.set(id, { ...held, data: { ...held.data, stored: { ...held.data.stored, name } } });
      }
      await refreshPlans();
      notify(`Renamed Set plan to “${name}”.`);
    })();
  }, [drafts, refreshPlans, refuse, notify]);

  const onDeleteSetPlan = useCallback((id: number, name: string) => {
    void (async () => {
      const ok = await confirmDelete(`Delete Set plan “${name}”? This removes the draft from the Sidecar; tracks stay in the Library.`);
      if (!ok) return;
      const backend = await getBackend();
      const res = await runSetPlanChange(backend, "setplans.delete", { id });
      if (!res.ok) {
        refuse(res.message);
        return;
      }
      drafts.delete(id);
      if (selectedPlanId === id) selectPlan(null);
      await refreshPlans();
      notify(`Deleted Set plan “${name}”.`);
    })();
  }, [confirmDelete, drafts, selectedPlanId, selectPlan, refreshPlans, refuse, notify]);

  const onSaveSetPlanAsPlaylist = useCallback((id: number, name: string) => {
    if (readOnly) {
      explainEditLock();
      return;
    }
    setSaveError(null);
    setSaveDialog({ id, name });
  }, [readOnly, explainEditLock]);

  const confirmSaveAsPlaylist = useCallback((name: string, folder: string | null) => {
    if (!saveDialog) return;
    if (readOnly) {
      setSaveDialog(null);
      explainEditLock();
      return;
    }
    setSaveBusy(true);
    setSaveError(null);
    void (async () => {
      try {
        const backend = await getBackend();
        const res = await runSetPlanChange<{ playlist: string }>(
          backend,
          "setplans.to_playlist",
          { id: saveDialog.id, name, folder },
        );
        if (!res.ok) {
          if (res.unsupported) {
            setSaveDialog(null);
            refuse(res.message);
          } else {
            setSaveError(res.message);
          }
          return;
        }
        const createdId = res.value.playlist;
        writeLastSaveFolder(folder);
        setSaveDialog(null);
        await refreshPlans();
        if (createdId) {
          setPlaylistMode(createdId, "set");
          const existing = tree.find(n => n.id === createdId && n.kind === "playlist");
          if (existing) {
            openPlaylistNode(existing);
          } else {
            setPendingOpenPlaylist(createdId);
          }
        }
        notify(`Saved “${name}” as a playlist.`);
      } finally {
        setSaveBusy(false);
      }
    })();
  }, [saveDialog, readOnly, explainEditLock, refreshPlans, setPlaylistMode, tree, openPlaylistNode, refuse, notify]);

  const onPlanFromPlaylist = useCallback((playlistId: string, playlistName: string) => {
    void (async () => {
      const backend = await getBackend();
      const res = await runSetPlanChange<SetPlan & { id?: number }>(
        backend,
        "setplans.from_playlist",
        { playlist: playlistId, name: playlistName },
      );
      if (!res.ok) {
        refuse(res.message);
        return;
      }
      await refreshPlans();
      const newId = Number(res.value.id);
      if (Number.isInteger(newId) && newId > 0) {
        drafts.delete(newId);
        selectPlan(newId);
      }
      notify(`Created Set plan draft from “${playlistName}”.`);
    })();
  }, [drafts, refreshPlans, selectPlan, refuse, notify]);

  const dialog = saveDialog ? (
    <SavePlanPlaylistDialog
      initialName={saveDialog.name}
      tree={tree}
      busy={saveBusy}
      error={saveError}
      onSave={confirmSaveAsPlaylist}
      onCancel={() => setSaveDialog(null)}
    />
  ) : null;

  return {
    onRenameSetPlan,
    onDeleteSetPlan,
    onSaveSetPlanAsPlaylist,
    onOpenSavedPlaylist,
    onPlanFromPlaylist,
    dialog,
  };
}
