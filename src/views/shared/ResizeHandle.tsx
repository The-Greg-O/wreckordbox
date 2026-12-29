import { useRef } from "react";
import { shellDimension } from "@/lib/shellDimensions";
import styles from "./ResizeHandle.module.css";

/** Pointer capture keeps a resize alive outside its edge; keys never reach the deck. */
export function ResizeHandle({ label, axis, value, bounds, onChange, className = "" }: {
  label: string;
  axis: "x" | "y";
  value: number;
  bounds: { min: number; max: number; initial: number };
  onChange: (value: number) => void;
  className?: string | undefined;
}) {
  const drag = useRef<{ start: number; value: number; scale: number } | null>(null);
  const change = (next: number) => onChange(shellDimension(next, bounds));
  return <div
    className={`${styles.handle} ${className}`}
    data-axis={axis}
    role="separator"
    aria-label={label}
    aria-orientation={axis === "x" ? "vertical" : "horizontal"}
    aria-valuemin={bounds.min}
    aria-valuemax={bounds.max}
    aria-valuenow={value}
    aria-valuetext={`${value} pixels`}
    tabIndex={0}
    title={`${label}: drag or use arrow keys; double-click or Home to reset`}
    onDoubleClick={() => change(bounds.initial)}
    onKeyDown={event => {
      const delta = axis === "x" ? { ArrowLeft: -20, ArrowRight: 20 } : { ArrowUp: -20, ArrowDown: 20 };
      const step = delta[event.key as keyof typeof delta];
      if (step === undefined && event.key !== "Home" && event.key !== "End") return;
      event.preventDefault();
      event.stopPropagation();
      change(event.key === "Home" ? bounds.initial : event.key === "End" ? bounds.max : value + step!);
    }}
    onPointerDown={event => {
      if (event.button !== 0) return;
      event.preventDefault();
      event.currentTarget.focus();
      event.currentTarget.setPointerCapture(event.pointerId);
      const box = event.currentTarget.getBoundingClientRect();
      const scale = axis === "x" ? box.width / event.currentTarget.offsetWidth : box.height / event.currentTarget.offsetHeight;
      drag.current = { start: axis === "x" ? event.clientX : event.clientY, value, scale: scale || 1 };
    }}
    onPointerMove={event => {
      if (!drag.current || !event.currentTarget.hasPointerCapture(event.pointerId)) return;
      const { start, value: initial, scale } = drag.current;
      change(initial + ((axis === "x" ? event.clientX : event.clientY) - start) / scale);
    }}
    onPointerUp={event => {
      drag.current = null;
      if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
    }}
    onPointerCancel={() => { drag.current = null; }}
    onLostPointerCapture={() => { drag.current = null; }}
  />;
}
