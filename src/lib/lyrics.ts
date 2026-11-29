/**
 * A track's stored lyrics, as the track information panel reads them.
 *
 * Lyrics live in the Sidecar, never in the Library or on a Stick. The window
 * only reads them: they are fetched, imported or handed in through the
 * `wreckordbox lyrics` commands.
 */

export interface TrackLyrics {
  /** `lyrics`, `instrumental` (recorded as having none) or `unknown` (nothing recorded). */
  status: "lyrics" | "instrumental" | "unknown";
  /** The words of the record that stands, or `null`. */
  text: string | null;
  /** Timed lines, when the record is time-synced. */
  lines: { atMs: number; text: string }[];
  synced: boolean;
  /** Where the record came from, for a reader: a web address, the file's tag, or who supplied it. */
  source: string | null;
  /** The address of a record taken from the web, to open. */
  address: string | null;
  /** When a web record was retrieved (`YYYY-MM-DD`). */
  retrieved: string | null;
  /** How many records there are in all (other sources may hold their own). */
  records: number;
}

type Obj = Record<string, unknown>;
const obj = (value: unknown): Obj => (value && typeof value === "object" ? (value as Obj) : {});
const str = (value: unknown): string | null => (typeof value === "string" && value.trim() !== "" ? value : null);

/** Reads the service's `TrackLyrics` answer (`lyrics.show`). */
export function lyricsFromService(raw: unknown): TrackLyrics {
  const answer = obj(raw);
  const standing = obj(answer.standing);
  const value = obj(standing.value);
  const from = obj(standing.source);
  const status = answer.status === "lyrics" || answer.status === "instrumental" ? answer.status : "unknown";
  const lines = Array.isArray(value.lines)
    ? value.lines.map(obj).flatMap((line) =>
        typeof line.at_ms === "number" && typeof line.text === "string" ? [{ atMs: line.at_ms, text: line.text }] : [])
    : [];
  const address = str(value.address);
  const origin = str(value.origin);
  const tag = str(value.tag);
  const source = address
    ?? (origin === "embedded" ? `the file's own tag${tag ? ` (${tag})` : ""}` : null)
    ?? (str(from.kind) ? `${String(from.kind)}${str(from.name) ? `: ${String(from.name)}` : ""}` : null);
  return {
    status,
    text: str(value.text),
    lines,
    synced: value.synced === true && lines.length > 0,
    source,
    address,
    retrieved: str(value.retrieved),
    records: Array.isArray(answer.records) ? answer.records.length : 0,
  };
}

/** The mock backend's lyrics: invented lines for one track in three, so every state shows. */
export function mockLyrics(trackId: string): TrackLyrics {
  const n = [...trackId].reduce((sum, ch) => sum + ch.charCodeAt(0), 0) % 3;
  if (n === 0) {
    return {
      status: "lyrics",
      text: "Lantern on the harbour wall\nCount the boats as evening falls\n\nHold the line, hold the line\nTill the tide comes in",
      lines: [],
      synced: false,
      source: "https://lyrics.example.test/1",
      address: "https://lyrics.example.test/1",
      retrieved: "2026-11-28",
      records: 1,
    };
  }
  return {
    status: n === 1 ? "instrumental" : "unknown",
    text: null, lines: [], synced: false, source: null, address: null, retrieved: null, records: n === 1 ? 1 : 0,
  };
}
