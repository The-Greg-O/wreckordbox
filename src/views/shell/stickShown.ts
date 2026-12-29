/**
 * Which Stick the Stick view shows (wbx-u4v).
 *
 * The one the DJ chose: picked with the view's own buttons, else selected in
 * the tree. When that Stick is not in the list (pulled out, or the list was
 * read while it was away) the view shows no Stick. It never shows another
 * one in its place: Eject and Load act on the Stick shown, and a silent
 * switch would point them at the wrong Stick. Only with nothing chosen at
 * all is the first Stick shown.
 */
export function shownStick<S extends { path: string }>(
  list: readonly S[],
  picked: string | null,
  selected: string | null,
): S | null {
  const wanted = picked ?? selected;
  if (wanted === null) return list[0] ?? null;
  return list.find((stick) => stick.path === wanted) ?? null;
}

/** The last folder of a mount path: what a Stick that is not listed is called. */
export function stickNameOf(path: string): string {
  return path.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || path;
}
