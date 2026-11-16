import { useLayoutEffect, useRef, useState, type CSSProperties } from "react";
import type { RowMyTag } from "@/ipc/types";
import { tagHue } from "@/lib/tagHue";
import styles from "./LibraryList.module.css";

/** Reserve the overflow count, then fit only complete tags. Hidden rows stay
 * measurable so widening a column or changing font can reveal them again. */
export function LibraryMyTags({ tags }: { tags: readonly RowMyTag[] }) {
  const host = useRef<HTMLSpanElement>(null);
  const [visible, setVisible] = useState(tags.length);
  useLayoutEffect(() => {
    const element = host.current;
    if (!element) return;
    const measure = () => {
      const items = [...element.querySelectorAll<HTMLElement>('[data-tag]')];
      const widths = items.map((item) => item.getBoundingClientRect().width);
      const available = element.getBoundingClientRect().width;
      if (!available) return;
      let count = widths.length;
      let used = widths.reduce((a, b) => a + b, 0);
      const more = element.querySelector<HTMLElement>('[data-more]');
      while (count > 0 && used + (count < widths.length ? (more?.getBoundingClientRect().width ?? 28) : 0) > available) {
        count -= 1;
        used -= widths[count]!;
      }
      setVisible(count);
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    // Font and interface-scale changes can resize tags without resizing the cell.
    for (const item of element.querySelectorAll<HTMLElement>('[data-tag]')) observer.observe(item);
    return () => observer.disconnect();
  }, [tags]);
  if (!tags.length) return null;
  const full = tags.map((tag) => `${tag.category}: ${tag.name}`).join(" · ");
  return <span ref={host} className={styles.tags} title={full} aria-label={full}>
    {tags.map((tag, index) => <span key={tag.id} className={styles.tag} data-tag={tag.id}
      data-hidden={index >= visible || undefined} data-last={index === visible - 1 || undefined} aria-hidden="true" title={`${tag.category}: ${tag.name}`}
      style={{ "--tag-hue": tagHue(tag.category) } as CSSProperties}>{tag.name}</span>)}
    <span className={styles.moreTags} data-more data-hidden={visible === tags.length || undefined} aria-hidden="true">+{tags.length - visible || tags.length}</span>
  </span>;
}
