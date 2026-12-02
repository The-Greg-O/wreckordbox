import type { TreeNode } from "@/ipc/types";
import { chordMatches, isTyping, type Action, type FocusTarget, type KeyChord, type Platform } from "./shortcuts";

export type PlaylistViewMode = "list" | "set";

/** Command, palette label, and keyboard shortcut for toggling a playlist between List and Set view. */
export const TOGGLE_PLAYLIST_SET_VIEW: { action: Action; label: string; chord: KeyChord } = {
  action: "togglePlaylistSetView",
  label: "Switch Playlist Between List and Set View",
  chord: { key: "s", metaKey: true, shiftKey: true },
};

type KeyLike = Pick<KeyboardEvent, "key" | "code" | "ctrlKey" | "metaKey" | "shiftKey" | "altKey">;

/** True when a key press asks to switch between List and Set view (ignored while typing or in a dialog). */
export function playlistSetViewKeyAction(event: KeyLike, platform: Platform, focus?: FocusTarget | null): boolean {
  if (platform.mac ? event.ctrlKey : event.metaKey) return false;
  if (isTyping(focus)) return false;
  if (focus?.closest?.('[role="dialog"], [role="alertdialog"], dialog')) return false;
  const chord: KeyChord = {
    key: event.key,
    code: event.code,
    ctrlKey: event.ctrlKey,
    metaKey: event.metaKey,
    shiftKey: event.shiftKey,
    altKey: event.altKey,
  };
  return chordMatches(TOGGLE_PLAYLIST_SET_VIEW.chord, chord, platform);
}

/**
 * Only an ordinary Library playlist gets the List | Set switch.
 * Intelligent playlists and All Tracks have an order that is not the DJ's.
 */
export function canShowPlaylistSetView(node: TreeNode | null | undefined): boolean {
  return node?.kind === "playlist";
}

/**
 * Effective view mode for a playlist in this session: explicit per-playlist
 * toggle wins; otherwise a playlist created from a Set plan opens in Set view
 * by default, and every other playlist opens in List view.
 */
export function effectivePlaylistViewMode(
  playlistId: string,
  sessionModes: ReadonlyMap<string, PlaylistViewMode>,
  plannedPlaylistIds: ReadonlySet<string>,
): PlaylistViewMode {
  return sessionModes.get(playlistId) ?? (plannedPlaylistIds.has(playlistId) ? "set" : "list");
}
