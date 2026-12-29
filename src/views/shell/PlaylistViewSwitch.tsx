import type { PlaylistViewMode } from "@/lib/playlistSetView";
import styles from "./PlaylistViewSwitch.module.css";

export function PlaylistViewSwitch({
  mode,
  onChange,
}: {
  mode: PlaylistViewMode;
  onChange: (mode: PlaylistViewMode) => void;
}) {
  return (
    <div
      className={styles.switch}
      role="group"
      aria-label="Playlist view"
      data-testid="playlist-view-switch"
      data-own-activation=""
    >
      <button
        type="button"
        aria-pressed={mode === "list"}
        onClick={() => onChange("list")}
      >
        List
      </button>
      <button
        type="button"
        aria-pressed={mode === "set"}
        onClick={() => onChange("set")}
      >
        Set
      </button>
    </div>
  );
}
