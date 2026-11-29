/**
 * The track information panel's Lyrics tab: the words stored for the track,
 * to read. Read-only: lyrics come in through `wreckordbox lyrics` (fetched,
 * read from the file's tags, or handed in) and live in the Sidecar.
 */
import { useEffect, useState } from "react";

import { getBackend } from "@/ipc/client";
import type { TrackLyrics } from "@/lib/lyrics";

import styles from "./LyricsTab.module.css";

function clock(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, "0")}`;
}

export function LyricsTab({ trackId }: { trackId: string }) {
  const [read, setRead] = useState<{ track: string; lyrics: TrackLyrics | null; problem: string | null } | null>(null);
  useEffect(() => {
    let live = true;
    let stop: (() => void) | undefined;
    const fetch = async () => {
      try {
        const backend = await getBackend();
        const lyrics = await backend.trackLyrics(trackId);
        if (live) setRead({ track: trackId, lyrics, problem: null });
      } catch (error) {
        if (live) setRead({ track: trackId, lyrics: null, problem: error instanceof Error ? error.message : String(error) });
      }
    };
    void (async () => {
      const backend = await getBackend();
      if (!live) return;
      // Lyrics fetched while the tab is open show without choosing the track again.
      stop = backend.onSidecarChanged((change) => { if (change.trackId === trackId) void fetch(); });
      await fetch();
    })();
    return () => { live = false; stop?.(); };
  }, [trackId]);

  const current = read && read.track === trackId ? read : null;
  if (!current) return <p className={styles.note}>Reading…</p>;
  if (current.problem) return <p className={styles.note} role="alert">{current.problem}</p>;
  const lyrics = current.lyrics;
  if (!lyrics || lyrics.status === "unknown") {
    return <p className={styles.note} data-testid="lyrics-none">No lyrics are stored for this track. An assistant can fetch them (<code>wreckordbox lyrics fetch</code>).</p>;
  }
  if (lyrics.status === "instrumental") {
    return <p className={styles.note} data-testid="lyrics-instrumental">Recorded as instrumental: no lyrics.</p>;
  }
  return (
    <div className={styles.lyrics} data-testid="lyrics-text">
      {lyrics.synced ? (
        <ol className={styles.lines}>
          {lyrics.lines.map((line, index) => (
            <li key={index}><span className={styles.at}>{clock(line.atMs)}</span><span>{line.text}</span></li>
          ))}
        </ol>
      ) : (
        <p className={styles.text}>{lyrics.text ?? ""}</p>
      )}
      <p className={styles.source}>
        {lyrics.source ? <>From {lyrics.source}</> : "Source not recorded"}
        {lyrics.retrieved ? <> · retrieved {lyrics.retrieved}</> : null}
        {lyrics.records > 1 ? <> · {lyrics.records} records</> : null}
      </p>
    </div>
  );
}
