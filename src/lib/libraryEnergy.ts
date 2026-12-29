import type { MenuRow, TrackAction } from "./contextMenus";
import type { KeyChord } from "./shortcuts";

export const LIBRARY_ENERGY = [0, 1, 2, 3, 4, 5].map(level => ({
  action: `libraryEnergy${level}` as `libraryEnergy${0 | 1 | 2 | 3 | 4 | 5}`,
  level,
  label: level === 0 ? "Clear Energy (star rating)" : `Set Energy ${level} (star rating)`,
  chord: { key: String(level), shiftKey: true } satisfies KeyChord,
}));

/** Shell vocabulary alongside the Library's existing track actions. */
export function withLibraryEnergy(rows: readonly MenuRow<TrackAction>[], enabled: boolean): readonly MenuRow<TrackAction>[] {
  if (!enabled) return rows;
  return [
    { label: "Energy (star rating)", action: null, items: LIBRARY_ENERGY.map(({ level, action }) => ({
      label: level === 0 ? "Clear Energy" : `Energy ${level}`, action,
    })) },
    ...rows.map(row => row !== "-" && row.action === "removeFromPlaylist" ? { ...row, explainsProtection: true } : row),
  ];
}
