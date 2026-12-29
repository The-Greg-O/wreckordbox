/**
 * The left edge of the Library view's track information panel, dragged to
 * make the panel wider or narrower. The width is the DJ's, kept in
 * preferences. Arrow keys on the focused edge move it too.
 */
import { useRef } from "react";

import { INFO_WIDTH, shellDimension } from "@/lib/shellDimensions";

import styles from "./InfoResizeHandle.module.css";

export function InfoResizeHandle({ width, onWidth }: { width: number; onWidth: (width: number) => void }) {
  const drag = useRef<{ startX: number; startWidth: number; panel: HTMLElement | null } | null>(null);
  const clamp = (value: number) => shellDimension(value, INFO_WIDTH);
  return (
    <div
      className={styles.handle}
      role="separator"
      aria-orientation="vertical"
      aria-label="Track information width"
      aria-valuemin={INFO_WIDTH.min}
      aria-valuemax={INFO_WIDTH.max}
      aria-valuenow={width}
      tabIndex={0}
      title="Drag to resize. Double-click for the usual width"
      data-testid="info-resize"
      onPointerDown={(event) => {
        if (event.button !== 0) return;
        event.preventDefault();
        event.currentTarget.setPointerCapture(event.pointerId);
        drag.current = { startX: event.clientX, startWidth: width, panel: event.currentTarget.parentElement };
      }}
      onPointerMove={(event) => {
        const d = drag.current;
        if (!d) return;
        // Written straight to the panel while dragging; saved once on release.
        const next = clamp(d.startWidth + (d.startX - event.clientX));
        if (d.panel) d.panel.style.width = `${next}px`;
      }}
      onPointerUp={(event) => {
        const d = drag.current;
        if (!d) return;
        drag.current = null;
        onWidth(clamp(d.startWidth + (d.startX - event.clientX)));
      }}
      onPointerCancel={() => {
        const d = drag.current;
        drag.current = null;
        if (d?.panel) d.panel.style.width = `${d.startWidth}px`;
      }}
      onDoubleClick={() => onWidth(INFO_WIDTH.initial)}
      onKeyDown={(event) => {
        if (event.key === "ArrowLeft") { event.preventDefault(); onWidth(clamp(width + 24)); }
        if (event.key === "ArrowRight") { event.preventDefault(); onWidth(clamp(width - 24)); }
      }}
    />
  );
}
