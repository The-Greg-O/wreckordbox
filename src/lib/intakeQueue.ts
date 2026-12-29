/**
 * The Intake view's queue (wbx-62), in the view's terms.
 *
 * Intake (tracks with no Prep colour) and Problems (tracks whose Prep colour
 * is Problem) are queries of the Library service (wbx-61), which the window
 * hosts. The service answers in its own snake_case; `fromServicePage` lifts
 * a page into these types. What a track still needs is the service's to
 * decide; `needsLine` only words it for the queue's rows.
 */
import type { RowDto } from "@/ipc/types";

/** The two queues the view shows: the tree's Intake and Problems. */
export type IntakeQueueName = "intake" | "problems";

/** The service's names for what a track still needs (`intake::needs`). */
export type IntakeNeed = "title" | "artist" | "energy" | "tags" | "hot_cues" | "grid";

/** Whether the DJ has confirmed the beat grid (the Analysis Lock). */
export type IntakeGrid = "not_analysed" | "not_confirmed" | "confirmed";

/**
 * An agent's proposal waiting for the DJ: a title or artist (wbx-66), or a
 * tag (wbx-45.26). Exactly a row of Review's queue, accepted with Review's
 * own decision, named by its Fact and its row token. For a tag, `field` is
 * the dimension and `terms` are the term ids that proposal would set.
 */
export interface IntakeSuggestion {
  field: string;
  value: string;
  /** Who proposed it: the source's name. */
  source: string;
  confidence: number;
  /** The waiting Fact. */
  fact: number;
  /** The row's token from the service: what an accept of exactly this row carries. */
  token: string;
  /** What the Library held when the row was listed. */
  before: string;
  /** A tag proposal's term ids. Absent for a title or an artist. */
  terms?: string[];
}

/** One track in a queue, and what it still needs. */
export interface QueuedTrack {
  id: string;
  title: string;
  artist: string;
  bpm: number | null;
  key: string;
  /** In the service's order; may hold names this view does not know yet. */
  needs: string[];
  /** The dimensions that reach the deck and hold no tag on this track. */
  emptyDimensions: { id: string; name: string }[];
  grid: IntakeGrid;
  suggestions: IntakeSuggestion[];
}

/** A page of a queue: its tracks, and the row a deck loads for each. */
export interface IntakeQueuePage {
  tracks: QueuedTrack[];
  /** `rows[i]` is `tracks[i]` as the deck and the lists know it. */
  rows: RowDto[];
  total: number;
  offset: number;
  /** Where the next page starts; `null` on the last one. */
  nextOffset: number | null;
  /** Why the queue cannot be listed now (Problems with no colour named Problem); `null` when it can. */
  unavailable: string | null;
  /** Why proposed titles, artists and tags could not be read (the Sidecar busy or unreadable); `null` when they were. */
  suggestionsUnavailable: string | null;
}

/** How many tracks wait in each queue. `problems` is `null` when no colour is named Problem. */
export interface IntakeCounts {
  intake: number;
  problems: number | null;
  /** Tracks from before the first copy, kept out of Intake. Absent: none. */
  setAside?: number;
  /** Those tracks while the DJ has them wait in Intake (part of `intake`). Absent: none. */
  broughtIn?: number;
}

/** The app shell's `intake_queue` answer, as it arrives. */
export interface ServiceQueuePage {
  queue: {
    tracks: {
      id: string; title: string; artist: string; bpm: number | null; key: string; energy?: number | null;
      needs: string[];
      empty_dimensions: { id: string; name: string; kind?: string }[];
      grid: IntakeGrid;
      suggestions: { field: string; fact_id?: number; value: string; terms?: string[]; source: { kind: string; name: string }; confidence: number; token?: string; before?: string }[];
    }[];
    total: number;
    offset: number;
    next_offset: number | null;
    suggestions_unavailable?: string | null;
    limit?: number;
    prep_colour?: unknown;
  } | null;
  rows: RowDto[];
  unavailable: { code: string; message: string } | null;
}

export function fromServicePage(raw: ServiceQueuePage): IntakeQueuePage {
  const queue = raw.queue;
  return {
    tracks: (queue?.tracks ?? []).map((track) => ({
      id: track.id,
      title: track.title,
      artist: track.artist,
      bpm: track.bpm,
      key: track.key,
      needs: [...track.needs],
      emptyDimensions: track.empty_dimensions.map(({ id, name }) => ({ id, name })),
      grid: track.grid,
      suggestions: track.suggestions.map(({ field, value, source, confidence, fact_id, token, before, terms }) => ({
        field, value, source: source.name, confidence, fact: fact_id ?? 0, token: token ?? "", before: before ?? "",
        ...(terms && terms.length > 0 ? { terms: [...terms] } : {}),
      })),
    })),
    rows: raw.rows,
    total: queue?.total ?? 0,
    offset: queue?.offset ?? 0,
    nextOffset: queue?.next_offset ?? null,
    unavailable: raw.unavailable?.message ?? null,
    suggestionsUnavailable: queue?.suggestions_unavailable ?? null,
  };
}

/**
 * What makes a track "enough" for Intake (the service's `intake::needs`;
 * the window only words it). A track needs nothing when all of these hold:
 *
 * - no proposed title or artist is still waiting for a decision;
 * - it has an Energy (a star rating);
 * - it has at least one tag in every tag dimension that reaches the deck:
 *   with a Tag schema, the schema's deck categories; without one, every
 *   MyTag category of the Library that holds tags (the columns the tag
 *   panel marks with a diamond);
 * - it has at least one hot cue;
 * - its beat grid is checked: the DJ locked it (rekordbox's Analysis Lock,
 *   "Mark grid checked" beside the grid's controls).
 *
 * None of it blocks marking a track done.
 */
export const INTAKE_RULE = "Intake asks for Energy, a tag in each ◆ column, a hot cue and a checked grid. None of it blocks Mark done.";

/** What each need is called. */
const NEED_WORDS: Record<IntakeNeed, string> = {
  title: "proposed title",
  artist: "proposed artist",
  energy: "Energy",
  tags: "tags",
  hot_cues: "cues",
  grid: "grid check",
};

/** The needs that, all missing together, read as "everything" on a queue row. */
const EVERYTHING: readonly IntakeNeed[] = ["energy", "tags", "hot_cues", "grid"];

/**
 * Each thing a queued track still needs, by name: every empty tag
 * dimension is named ("Situation", "Sound"), never a bare "tags" while the
 * service says which; a grid never analysed is "analysis", one not yet
 * confirmed "grid check".
 */
export function needsWords(track: QueuedTrack): string[] {
  const known = track.needs.filter((need): need is IntakeNeed => need in NEED_WORDS);
  return known.flatMap((need) => {
    if (need === "tags" && track.emptyDimensions.length > 0) return track.emptyDimensions.map((dimension) => dimension.name);
    if (need === "grid" && track.grid === "not_analysed") return ["analysis"];
    return [NEED_WORDS[need]];
  });
}

/**
 * What a queued track still needs, as one line: "needs proposed title ·
 * Energy · Situation · cues · grid check". On a queue row, where there is
 * little room, a track missing all four reads "needs everything"; `exact`
 * (the track panel, beside "Mark done") always names each one. It informs;
 * it never blocks anything.
 */
export function needsLine(track: QueuedTrack, exact = false): string {
  const words = needsWords(track);
  if (words.length === 0) return "nothing missing";
  if (!exact && EVERYTHING.every((need) => track.needs.includes(need))) return "needs everything";
  return `needs ${words.join(" · ")}`;
}

/** The queue's heading count: "2 of 23" with a track chosen, else the total. */
export function queuePosition(index: number, total: number): string {
  return index >= 0 && total > 0 ? `${index + 1} of ${total}` : String(total);
}
