/**
 * Whether the window has a Library to show (wbx-m4v), one answer for every
 * view and the status line.
 *
 * - `open`: a Library is loaded.
 * - `none`: the window is asking about the Library (no rekordbox Library on
 *   this machine, the chosen copy missing, the first start's welcome, a
 *   Library on a drive that is not connected). Nothing is missing *from* a
 *   view: there is no Library yet, which is not an error of any view.
 * - `failed`: a Library is there and would not open; the status line says why.
 * - `loading`: none of these yet.
 *
 * While it is not `open`, a view reads nothing and shows a quiet empty state
 * instead of the backend's "not finished loading" as its own failure.
 */
export type LibraryPresence = "open" | "loading" | "none" | "failed";

export function libraryPresence({ open, failed, asking }: {
  /** The Library's summary has been read. */
  open: boolean;
  /** The Library would not open (its reason is shown elsewhere). */
  failed: boolean;
  /** A question about the Library (create, welcome, copy missing, drive) is up. */
  asking: boolean;
}): LibraryPresence {
  if (open) return "open";
  if (failed) return "failed";
  return asking ? "none" : "loading";
}

/** What the status line says of the Library while it is not open; "" when it is, or when the error says it. */
export function libraryActivity(presence: LibraryPresence): string {
  switch (presence) {
    case "loading":
      return "Loading the library…";
    case "none":
      return "No Library open";
    case "open":
    case "failed":
      return "";
  }
}

/** The quiet note a view that needs the Library shows in its place. */
export function libraryAbsentNote(presence: Exclude<LibraryPresence, "open">): string {
  switch (presence) {
    case "loading":
      return "Loading the library…";
    case "none":
      return "No Library is open yet. Create one or choose one to start.";
    case "failed":
      return "The Library could not be opened. The status line says why.";
  }
}
