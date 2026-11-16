import { memo } from "react";
import { Artwork } from "@/components/Artwork";
import type { RowDto } from "@/ipc/types";
import styles from "./TrackMedia.module.css";

/** Quiet sleeve geometry; stable across scrolling and sessions, with no colour coding. */
export const TrackArtwork = memo(function TrackArtwork({ row }: { row: Pick<RowDto, "id" | "hasArtwork"> }) {
  let hash = 2166136261;
  for (const char of row.id) hash = Math.imul(hash ^ char.charCodeAt(0), 16777619) >>> 0;
  return <span className={styles.art} data-track-artwork>
    <svg viewBox="0 0 24 24" className={styles.placeholder} aria-hidden data-art-placeholder>
      <path d={`M3 ${6 + hash % 9} L${7 + (hash >>> 4) % 10} 3 L21 ${10 + (hash >>> 8) % 10} L${6 + (hash >>> 12) % 12} 21 Z`} />
      <circle cx={8 + (hash >>> 16) % 9} cy={8 + (hash >>> 20) % 9} r={2 + hash % 3} />
    </svg>
    {row.hasArtwork ? <Artwork trackId={row.id} className={styles.image} lazy /> : null}
  </span>;
});
