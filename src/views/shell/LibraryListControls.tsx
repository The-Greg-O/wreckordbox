import { usePreferencesContext } from "@/store/usePreferences";
import type { FilterCount } from "./useShellTrackFilter";
import styles from "./LibraryListControls.module.css";

export function LibraryRows() {
  const { preferences, update } = usePreferencesContext();
  return <div role="group" aria-label="Rows" className={styles.rows} data-own-activation="">
    <span>Rows:</span>
    {(["compact", "comfortable"] as const).map((value) => <button key={value} type="button"
      aria-pressed={preferences.view.libraryRows === value} onClick={() => update("view", { libraryRows: value })}>
      {value === "compact" ? "Compact" : "Comfortable"}
    </button>)}
  </div>;
}

export function FilterImpact({ count, filtering, playlist, onClear }: {
  count: FilterCount; filtering: boolean; playlist: boolean; onClear: () => void;
}) {
  if (!filtering) return null;
  return <div className={styles.impact} data-testid="filter-impact" data-own-activation="">
    <span>{count.state === "known" ? `${Math.max(0, count.total - count.matching)} of ${count.total} hidden by the filter`
      : count.state === "reading" ? "Filter active · Counting hidden tracks…"
      : count.state === "noLibrary" ? "Filter active · No Library open" : "Filter active · Hidden count unavailable"}</span>
    <span aria-hidden> · </span><button type="button" onClick={onClear}>Clear filter</button>
    <span className={styles.explanation}>{playlist ? "Reordering is off while filtered. Clear filter to reorder." : "Filter stays active when you open another list."}</span>
  </div>;
}
