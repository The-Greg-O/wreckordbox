import { useCallback, useEffect, type RefObject } from "react";
import { defaultRangeExtractor, useVirtualizer, type Range } from "@tanstack/react-virtual";

/** Mount media only for the visible rows and a small scroll margin. */
export function useMediaRows(count: number, parent: RefObject<HTMLDivElement | null>, selected: number, rowHeight: number, header = 0) {
  const rangeExtractor = useCallback((range: Range) => {
    const visible = defaultRangeExtractor(range);
    return selected >= 0 && selected < range.count && !visible.includes(selected)
      ? [...visible, selected].sort((a, b) => a - b) : visible;
  }, [selected]);
  const virtual = useVirtualizer<HTMLDivElement, HTMLDivElement>({
    rangeExtractor,
    count, getScrollElement: () => parent.current, estimateSize: () => rowHeight,
    overscan: 5, scrollMargin: header,
    // offsetHeight stays in layout pixels when the whole interface is zoomed.
    measureElement: (element) => element.offsetHeight,
  });
  useEffect(() => {
    if (selected >= 0) virtual.scrollToIndex(selected, { align: "auto" });
  }, [selected, virtual]);
  return virtual;
}
