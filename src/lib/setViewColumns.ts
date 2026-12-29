/**
 * The columns of Set view's order list.
 *
 * The clock, the number and the title are always first, and Audition and
 * Play always last. Between them the DJ chooses which columns show and how
 * wide each is, as in an ordinary playlist's List.
 */
export type SetViewColumnKey =
  | "artist" | "bpm" | "key" | "energy"
  | "time" | "intensity" | "genre" | "label" | "album" | "comment" | "added";

export interface SetViewColumn {
  key: SetViewColumnKey;
  label: string;
  width: number;
  align?: "right" | "center";
}

export const SET_VIEW_COLUMNS: readonly SetViewColumn[] = [
  { key: "artist", label: "Artist", width: 220 },
  { key: "bpm", label: "BPM", width: 50, align: "right" },
  { key: "key", label: "Key", width: 44, align: "center" },
  { key: "energy", label: "Energy", width: 62 },
  { key: "time", label: "Time", width: 46, align: "right" },
  { key: "intensity", label: "Intensity", width: 62, align: "right" },
  { key: "genre", label: "Genre", width: 130 },
  { key: "label", label: "Label", width: 130 },
  { key: "album", label: "Album", width: 160 },
  { key: "comment", label: "Comments", width: 200 },
  { key: "added", label: "Date Added", width: 86, align: "right" },
];

export const DEFAULT_SET_VIEW_SHOWN: readonly SetViewColumnKey[] = ["artist", "bpm", "key", "energy"];

export const MIN_SET_VIEW_COLUMN = 32;
export const MAX_SET_VIEW_COLUMN = 600;

export interface SetViewColumnPrefs {
  shown: SetViewColumnKey[];
  widths: Partial<Record<SetViewColumnKey, number>>;
}

const STORE = "wreckordbox.setView.columns.v1";
const KEYS = new Set<string>(SET_VIEW_COLUMNS.map(c => c.key));

export function defaultSetViewColumns(): SetViewColumnPrefs {
  return { shown: [...DEFAULT_SET_VIEW_SHOWN], widths: {} };
}

/** Whatever was stored, made safe: unknown columns dropped, widths bounded. */
export function normalizeSetViewColumns(raw: unknown): SetViewColumnPrefs {
  if (!raw || typeof raw !== "object") return defaultSetViewColumns();
  const given = raw as { shown?: unknown; widths?: unknown };
  if (!Array.isArray(given.shown)) return defaultSetViewColumns();
  const shown = [...new Set(given.shown.filter((k): k is SetViewColumnKey => typeof k === "string" && KEYS.has(k)))];
  const widths: SetViewColumnPrefs["widths"] = {};
  if (given.widths && typeof given.widths === "object") {
    for (const [key, value] of Object.entries(given.widths as Record<string, unknown>)) {
      if (KEYS.has(key) && typeof value === "number" && Number.isFinite(value)) {
        widths[key as SetViewColumnKey] = clampSetViewWidth(value);
      }
    }
  }
  return { shown, widths };
}

export function clampSetViewWidth(width: number): number {
  return Math.round(Math.min(MAX_SET_VIEW_COLUMN, Math.max(MIN_SET_VIEW_COLUMN, width)));
}

export function loadSetViewColumns(): SetViewColumnPrefs {
  try {
    const stored = globalThis.localStorage?.getItem(STORE);
    return stored ? normalizeSetViewColumns(JSON.parse(stored)) : defaultSetViewColumns();
  } catch {
    return defaultSetViewColumns();
  }
}

export function saveSetViewColumns(prefs: SetViewColumnPrefs): void {
  try {
    globalThis.localStorage?.setItem(STORE, JSON.stringify(prefs));
  } catch { /* a full or absent store only loses the choice */ }
}

/** The shown columns in the catalogue's order, each with its width. */
export function shownSetViewColumns(prefs: SetViewColumnPrefs): SetViewColumn[] {
  const shown = new Set(prefs.shown);
  return SET_VIEW_COLUMNS.filter(c => shown.has(c.key)).map(c => ({ ...c, width: prefs.widths[c.key] ?? c.width }));
}

export function toggleSetViewColumn(prefs: SetViewColumnPrefs, key: SetViewColumnKey): SetViewColumnPrefs {
  const shown = prefs.shown.includes(key) ? prefs.shown.filter(k => k !== key) : [...prefs.shown, key];
  return { ...prefs, shown };
}

/** The list's grid: clock, number, title, the chosen columns, Audition, Play. */
export function setViewGridTemplate(columns: readonly SetViewColumn[], wallClock: boolean): string {
  return [
    wallClock ? "64px" : "52px",
    "26px",
    "minmax(140px, 1fr)",
    ...columns.map(c => `${c.width}px`),
    "40px",
    "28px",
  ].join(" ");
}

/**
 * Where a dragged row would land: the gap before row `over` or after it,
 * as the index to hand to a move. Null when the drop would change nothing.
 */
export function dropTarget(from: number, over: number, after: boolean): number | null {
  const gap = after ? over + 1 : over;
  if (gap === from || gap === from + 1) return null;
  return gap > from ? gap - 1 : gap;
}

/** In a narrow window only BPM and key are kept beside the title. */
export function narrowSetViewGridTemplate(columns: readonly SetViewColumn[], wallClock: boolean): string {
  const kept = columns.filter(c => c.key === "bpm" || c.key === "key");
  return [wallClock ? "56px" : "44px", "22px", "minmax(78px, 1fr)", ...kept.map(c => (c.key === "bpm" ? "42px" : "34px")), "36px", "26px"].join(" ");
}
