import { useCallback, useEffect, useState } from "react";
import type { TreeNode } from "@/ipc/types";
import { runCommand } from "@/lib/commands";
import {
  canShowPlaylistSetView,
  effectivePlaylistViewMode,
  playlistSetViewKeyAction,
  type PlaylistViewMode,
} from "@/lib/playlistSetView";
import type { Platform } from "@/lib/shortcuts";
import { useCommands } from "@/store/useCommands";
import { useEventCallback } from "@/store/useEventCallback";

/**
 * Session-scoped List | Set mode for ordinary Library playlists, plus the
 * keyboard command (`Cmd/Ctrl+Shift+S`) and command palette handler.
 */
export function usePlaylistSetView({
  active,
  selectedNode,
  plannedPlaylistIds,
  platform,
}: {
  active: boolean;
  selectedNode: TreeNode | null;
  plannedPlaylistIds: ReadonlySet<string>;
  platform: Platform;
}) {
  const [modes, setModes] = useState<Map<string, PlaylistViewMode>>(() => new Map());

  const canSwitch = canShowPlaylistSetView(selectedNode);
  const playlistId = canSwitch ? selectedNode!.id : null;
  const mode: PlaylistViewMode = playlistId
    ? effectivePlaylistViewMode(playlistId, modes, plannedPlaylistIds)
    : "list";

  const setPlaylistMode = useCallback((id: string, next: PlaylistViewMode) => {
    setModes(prev => {
      if (prev.get(id) === next) return prev;
      const copy = new Map(prev);
      copy.set(id, next);
      return copy;
    });
  }, []);

  useEffect(() => {
    if (active && playlistId && mode === "set" && !modes.has(playlistId)) setPlaylistMode(playlistId, mode);
  }, [active, playlistId, mode, modes, setPlaylistMode]);

  const setCurrentMode = useCallback((next: PlaylistViewMode) => {
    if (playlistId) setPlaylistMode(playlistId, next);
  }, [playlistId, setPlaylistMode]);

  const toggle = useCallback(() => {
    if (!playlistId) return false;
    setPlaylistMode(playlistId, mode === "set" ? "list" : "set");
    return true;
  }, [playlistId, mode, setPlaylistMode]);

  useCommands({ togglePlaylistSetView: toggle }, undefined, active && canSwitch);

  const onKey = useEventCallback((event: KeyboardEvent) => {
    if (!active || !canSwitch) return;
    if (!playlistSetViewKeyAction(event, platform, event.target as HTMLElement | null)) return;
    event.preventDefault();
    event.stopPropagation();
    if (!event.repeat) runCommand("togglePlaylistSetView");
  });

  useEffect(() => {
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [onKey]);

  return {
    canSwitch,
    mode,
    inSetView: active && canSwitch && mode === "set",
    setCurrentMode,
    setPlaylistMode,
  };
}
