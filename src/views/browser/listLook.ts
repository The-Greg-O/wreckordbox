/**
 * A list's look, handed to `TrackTable` by a view that draws rows its own way
 * (the view shell's Library, ticket #55). Without one the table is upstream's.
 *
 * The table keeps all its behaviour (selection, keys, drags, menus, editing);
 * a look changes only what a row and its headings look like, which extra
 * fields are fetched, and what the headings' menu offers.
 */
import type { ReactNode } from "react";

import type { RowDto } from "@/ipc/types";
import type { ColumnKey, ColumnSpec } from "@/lib/columns";

export interface ListLook {
  /** Put on the list's root, for the look's own stylesheet. */
  className: string;
  /** A row's height at 100% line spacing; Browse › Line Space still scales it. */
  rowHeight: number;
  /** Sleeve and preview fill the row height in the view shell. */
  fullHeightArtwork?: boolean;
  /** The headings' row height. */
  headingHeight: number;
  /**
   * Columns drawn in the theme file's monospace face and size, which grow
   * with that size rather than the interface's (wbx-45.6).
   */
  numberColumns?: readonly ColumnKey[];
  /**
   * The extra fields to fetch for the columns on show, in place of the
   * table's own choice: the Library view adds `color` for the Prep colour
   * stripe and asks for `myTags` (structured) rather than `myTag` (text).
   */
  fetch: (shown: readonly ColumnKey[]) => readonly string[];
  /** What the headings' menu lists, and which of those cannot be turned off. */
  menu: { columns: readonly ColumnSpec[]; required: readonly ColumnKey[] };
  /**
   * A cell drawn the look's way, or undefined for the table's own. `rate` is
   * the row's rating edit, absent when the list cannot write.
   */
  cell?: (key: ColumnKey, row: RowDto, rate: ((stars: number) => void) | undefined) => ReactNode | undefined;
  /** Compact headings such as artwork; the column label remains its accessible name. */
  heading?: (key: ColumnKey) => ReactNode | undefined;
  /** Key display inside the existing editable cell; replaces the old traffic light. */
  keyCell?: (stored: string, loaded: string | null, text: string) => ReactNode;
  /**
   * The narrowest a column may be drawn, in px, measured from what its cells
   * hold in the faces shown now, or undefined for no floor. Read again when
   * the theme changes (wbx-45.10).
   */
  columnFloor?: (key: ColumnKey) => number | undefined;
  /** Drawn first in every row, over its left edge. */
  edge?: (row: RowDto) => ReactNode;
  /**
   * Which of the drawn columns (the chosen ones at their drawn widths) to
   * draw in a list `available` px wide, and the column that gives room
   * (wbx-60). The stored choice is not changed. Without it every chosen
   * column is drawn and the list scrolls sideways when they do not fit.
   */
  fit?: (drawn: readonly ColumnSpec[], available: number) => { columns: readonly ColumnSpec[]; fill?: ColumnFill };
}

/** The column that gives room: never under `min` px; with `grow` it also takes what the row has left. */
export interface ColumnFill {
  key: ColumnKey;
  min: number;
  grow: boolean;
}
