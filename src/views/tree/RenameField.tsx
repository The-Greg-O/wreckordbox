/**
 * The field a tree row's name is typed over in, and the drag type a tree row
 * is picked up with. Both trees use them (the old layout's `TreeView` and the
 * view shell's), so they live apart from `TreeView`, whose code the shell does
 * not load.
 */
import { useRef, useState } from "react";

import styles from "./TreeView.module.css";

/**
 * The drag type a playlist or folder carries its id in while it is picked up,
 * so a stick in either browser's tree can tell it from tracks and take it.
 */
export const TREE_NODE_DRAG = "application/x-rbx-tree-node";

/**
 * The name, while it is being typed over.
 *
 * Opens with the whole name selected, as renaming in a file manager does, so
 * typing replaces it and a click puts the caret somewhere instead. Enter and
 * a click elsewhere commit; Escape puts the old name back.
 */
export function RenameField({ name, onCommit, onCancel, className = styles.rename }: {
  name: string;
  onCommit: (name: string) => void;
  onCancel: () => void;
  /** The shell's tree draws it in its own look. */
  className?: string | undefined;
}) {
  const [text, setText] = useState(name);
  // Committed once: Enter moves the focus away, and the blur that follows
  // would otherwise write the same name a second time.
  const done = useRef(false);
  const finish = (commit: boolean) => {
    if (done.current) return;
    done.current = true;
    if (commit) onCommit(text.trim());
    else onCancel();
  };
  return (
    <input
      className={className}
      aria-label={`Rename ${name}`}
      value={text}
      autoFocus
      onFocus={(e) => e.currentTarget.select()}
      onChange={(e) => setText(e.target.value)}
      // The row beneath would otherwise select, drag or open its menu.
      onMouseDown={(e) => e.stopPropagation()}
      onContextMenu={(e) => e.stopPropagation()}
      onDragStart={(e) => e.preventDefault()}
      onBlur={() => finish(true)}
      onKeyDown={(e) => {
        if (e.key === "Enter") finish(true);
        else if (e.key === "Escape") finish(false);
        else return;
        e.preventDefault();
        e.stopPropagation();
      }}
    />
  );
}
