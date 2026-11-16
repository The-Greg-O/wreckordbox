import type { Cue } from "@/ipc/types";
import { padTime } from "./cueRowShared";
import styles from "./LibraryWaveformTools.module.css";

export function LibraryWaveformTools({ cues, bars, zoom, seek, ready, padKeys = "" }: {
  cues: readonly Cue[]; bars: number; zoom: (by: number) => void;
  seek: (seconds: number) => void; ready: boolean;
  /** The hot cue keys as printed ("A 1 · B 2 · C 3"), or "" when there are none. */
  padKeys?: string;
}) {
  return <div className={styles.tools}>
    <div className={styles.zoom} role="group" aria-label="Waveform zoom">
      <span>Detail</span>
      <button type="button" aria-label="Zoom out" disabled={bars >= 64} onClick={() => zoom(1)}>−</button>
      <output data-testid="drawer-zoom">{bars} {bars === 1 ? "bar" : "bars"}</output>
      <button type="button" aria-label="Zoom in" disabled={bars <= 0.25} onClick={() => zoom(-1)}>+</button>
    </div>
    <div className={styles.cues} role="group" aria-label="Saved cues">
      {cues.map((cue, index) => <button
        key={`${cue.id}-${index}`}
        type="button"
        disabled={!ready}
        className={styles.cue}
        style={{ "--cue-colour": cue.colour ?? (cue.memory ? "var(--c-cue-ring)" : "var(--c-cue-hot)") } as React.CSSProperties}
        title={`Seek to ${cue.memory ? "memory cue" : `hot cue ${cue.letter}`} · ${padTime(cue.positionMs)}${cue.comment ? ` · ${cue.comment}` : ""}`}
        onClick={() => seek(cue.positionMs / 1000)}
      >
        <b>{cue.memory ? "M" : cue.letter}</b>
        <span>{cue.comment || (cue.memory ? "Memory" : `Hot cue ${cue.letter}`)}</span>
        <time>{padTime(cue.positionMs)}</time>
      </button>)}
      {cues.length === 0 ? <span className={styles.empty}>No saved cues</span> : null}
      <span className={styles.empty} data-testid="drawer-pad-keys" title="A key sets a hot cue that is empty and jumps to one that is set. Change the keys in Preferences, Keyboard.">
        {padKeys === "" ? "Hot cues have no keys" : `Hot cue keys: ${padKeys}`}
      </span>
    </div>
  </div>;
}
