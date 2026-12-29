import { useMediaRows } from "./useMediaRows";
import { MediaColumns, useMediaColumns, type MediaChoice } from "./MediaColumns";
import { TrackArtwork } from "./TrackArtwork";
import { WaveformPreview } from "@/views/browser/WaveformPreview";
import { useMissingAudio } from "@/store/audioAvailability";
import { useSettledMissing } from "@/store/useSettledMissing";
/**
 * The Intake view (wbx-62, `docs/design/screens/intake`): a queue of tracks
 * to prepare, each with what it still needs, and the selected track in the
 * large player above (the shell's player area grows into it while this view
 * shows; see `Player`'s `large`). Two queues share it, chosen in the tree:
 * Intake (tracks with no Prep colour) and Problems (tracks whose Prep colour
 * is Problem).
 *
 * Both queues are the Library service's (`intake.list`, `intake.problems`);
 * the view keeps nothing but the page it shows, and reads it again after
 * every change to the Library, so an edit made by the CLI or an agent shows
 * at once. Selecting a row loads its track into the deck; the edits that
 * prepare it (title, tags, Energy, Prep colour, "mark Clean and next") are
 * wbx-63 onwards and go in the track panel beside the queue.
 *
 * Reading (`useIntakeQueue`): one page of 200 at a time, re-read on every
 * Library change and when the Library finishes loading, coalesced. A failed
 * refresh keeps the page, marks it stale, offers Retry and tells the status
 * line (`onProblem`).
 *
 * Selection is what the deck actually has: choosing a row asks the deck to
 * load it (replacing what is there, without asking: that is Intake's
 * rhythm); the row shows as chosen while the load is pending, and if it
 * fails (missing audio) the selection goes back to the loaded track and
 * the view says so, the reason being in the status line.
 *
 * Keys: the queue is a listbox. Up and Down (Home, End) move the selection
 * and load the track; they are the queue's while it has the focus and stop
 * there, so the deck and the tree never hear them. Space and Enter belong
 * to whatever control has the focus anywhere in the view, never to the
 * deck (`data-own-activation` on the view and on the empty states); the
 * page buttons sit outside the listbox, so its keys never reach them.
 */
import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";

import { useTranslation } from "@/i18n";
import { getBackend } from "@/ipc/client";
import type { RowDto } from "@/ipc/types";
import { counterStep } from "@/lib/intakeCounter";
import { energyOf, intakeActionForKey, intakeChord, nextQueuedIndex, type IntakeAction, type PrepColour } from "@/lib/intakeEdits";
import type { SuggestionsQueueEntry } from "@/lib/intakeProposals";
import { needsLine, queuePosition, type IntakeCounts, type IntakeQueueName, type IntakeQueuePage, type IntakeSuggestion, type QueuedTrack } from "@/lib/intakeQueue";
import { refusal } from "@/lib/menu";
import type { TagsSet } from "@/lib/tagPanel";
import { tagSaveMessage } from "@/lib/tagSaveMessage";
import { TagStore, tagError } from "@/lib/tagStore";
import { formatKey } from "@/lib/preferences";
import type { KeyOverrides, Platform } from "@/lib/shortcuts";
import { useCommands } from "@/store/useCommands";
import { useEventCallback } from "@/store/useEventCallback";
import { usePreferences } from "@/store/usePreferences";
import { IntakeTagPanel, TagFailures, TagPicker } from "./IntakeTagPanel";
import { DeckWriteFailures } from "./DeckWriteFailures";
import { deckWrites } from "@/lib/trackWrites";
import { IntakeBeforeCopy } from "./IntakeBeforeCopy";
import { IntakeColourSettings } from "./IntakeColourSettings";
import { IntakeQueueSwitcher, type IntakeQueueMode } from "./IntakeProposalControls";
import { IntakeTrackPanel } from "./IntakeTrackPanel";
import styles from "./IntakeView.module.css";
import { useIntakeColours } from "./useIntakeColours";
import { useIntakeQueue } from "./useIntakeQueue";
import { useTrackProposals } from "./useTrackProposals";

type Backend = Awaited<ReturnType<typeof getBackend>>;

/** What an edit-and-move started on: the track, where it stood, and the load request it began under. */
interface IntakeOperation {
  gen: number;
  id: string;
  page: IntakeQueuePage;
  index: number;
  queue: IntakeQueueName;
}

/** A "mark and next" step: the marked track, its place in its queue, and where the view went. */
interface IntakeMark {
  id: string;
  position: number;
  queue: IntakeQueueName;
  advancedTo: string;
}

/** How many queued tracks one page holds: the most a refresh ever reads. */
export const INTAKE_PAGE = 200;

const TITLES: Record<IntakeQueueName, string> = { intake: "Intake", problems: "Problems" };

export interface IntakeViewProps {
  queue: IntakeQueueName;
  /** Shows the other queue, as choosing it in the tree does. */
  onQueue: (queue: IntakeQueueName) => void;
  /** The counts the tab shows, for the empty state's offer of Problems. */
  counts: IntakeCounts | null;
  /** The deck's track: the queue's selection is always what actually loaded. */
  loadedTrackId: string | null;
  /** Loads a queued track into the deck, replacing what is there; `false` when it did not load. */
  onLoad: (row: RowDto) => Promise<boolean>;
  /** Loads a track if needed, seeks to `timeMs` and opens the Wave (for a first-beat proposal). */
  onShowFirstBeat?: ((row: RowDto, timeMs: number) => void) | undefined;
  /** A queue row is being dragged (to the Player band, as from the List), or the drag is over. */
  onDragRow?: ((row: RowDto | null) => void) | undefined;
  /** A refresh failed (the message, for the status line), or recovered (`null`). */
  onProblem?: ((message: string | null) => void) | undefined;
  /**
   * Writes one Library edit through the window's single edit path (App's
   * `writeEdit`: Library Protection, the status line's report); resolves
   * whether it was written (wbx-63).
   */
  onEdit: (what: string | (() => string), edit: (backend: Backend) => Promise<unknown>) => Promise<boolean>;
  /** Library Protection is on: why `onEdit` refused, when it says no more. */
  protectLibrary: boolean;
  platform: Platform;
  keyOverrides?: KeyOverrides | undefined;
  /**
   * The Library is still loading (wbx-m4v): a first read the service turned
   * down for that is not a failure to show with Retry; `library:ready` reads again.
   */
  libraryLoading?: boolean | undefined;
}

/** When a page was read, as the stale note says it. */
function clock(at: Date | null): string {
  return at ? at.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" }) : "";
}

/** Adapts a Suggestions queue `RowDto` into a `QueuedTrack` when it is not on the current Intake page. */
function queuedFromRow(row: RowDto): QueuedTrack {
  return {
    id: row.id,
    title: row.title,
    artist: row.artist,
    bpm: row.bpmX100 > 0 ? row.bpmX100 / 100 : null,
    key: row.key,
    needs: [],
    emptyDimensions: [],
    grid: row.analysed === 0 ? "not_analysed" : "confirmed",
    suggestions: [],
  };
}

export function IntakeView(props: IntakeViewProps) {
  const { queue, onQueue, counts, loadedTrackId, onLoad, onShowFirstBeat, onDragRow, onProblem, onEdit, protectLibrary, platform, keyOverrides, libraryLoading = false } = props;
  const t = useTranslation();
  // Switch between the tree-chosen queue (Intake / Problems) and Suggestions (tracks with waiting proposals).
  const [queueMode, setQueueMode] = useState<IntakeQueueMode>("queue");
  // Only the page shown is read (bounded refreshes); paging moves the offset.
  const [offset, setOffset] = useState(0);
  useEffect(() => { setOffset(0); setQueueMode("queue"); }, [queue]);
  const { page, failed, readAt, retry } = useIntakeQueue(queue, offset, INTAKE_PAGE);
  // A track asked for and not loaded yet; the newest request wins.
  const [pending, setPending] = useState<string | null>(null);
  const [loadFailed, setLoadFailed] = useState<{ wanted: string; kept: string | null } | null>(null);
  const request = useRef(0);
  const listRef = useRef<HTMLDivElement>(null);
  const media = useMediaColumns("intake");
  const { colours, failed: coloursFailed, retry: retryColours } = useIntakeColours();
  const [editFailure, setEditFailure] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const busyRef = useRef(false);

  // The tag panel's state and writes (wbx-65), kept here so they outlive
  // the panel of any one track. Created ahead of `useTrackProposals` so
  // tag proposals read dimensions and saved tags from the same store.
  const myTagComments = usePreferences().advanced.myTagComments;
  const tagEdit = useRef({ onEdit, protectLibrary, myTagComments, t });
  tagEdit.current = { onEdit, protectLibrary, myTagComments, t };
  const [picking, setPicking] = useState(false);
  const [tagStore] = useState(() => new TagStore({
    read: async (track) => (await getBackend()).intakeTagPanel(track),
    write: async (write) => {
      const { onEdit: writeEdit, protectLibrary: locked, myTagComments: comments } = tagEdit.current;
      let answer: TagsSet | null = null;
      let reason: unknown = null;
      const written = await writeEdit(() => tagSaveMessage(answer), async (backend) => {
        try {
          answer = await backend.intakeSetTags(write.track, write.dimension, write.terms, write.version, write.dropUnmapped, comments);
          return answer;
        } catch (error) {
          reason = error;
          throw error;
        }
      });
      if (!written || answer === null) {
        throw reason instanceof Error ? reason : Object.assign(new Error(reason === null ? refusal(locked) : tagError(reason).message), { detail: reason === null ? "library_protected" : tagError(reason).code });
      }
      return answer;
    },
  }));

  // Tell the status line about a failed refresh, and that it recovered.
  const problem = failed !== null && page !== null ? `${t(TITLES[queue])} could not be refreshed: ${failed}` : null;
  useEffect(() => { onProblem?.(problem); }, [problem, onProblem]);
  useEffect(() => () => onProblem?.(null), [onProblem]);

  const shownId = pending ?? loadedTrackId;
  // Every track of the Intake/Problems queue has the queue's colour: none, or Problem.
  const queueColour = queue === "problems" ? (colours?.problem ?? null) : null;
  const inSuggestions = queueMode === "suggestions";

  // Live Review listing & track proposal state (event-driven via reviewQueueStore, no polling).
  const [suggestionsSelectionRow, setSuggestionsSelectionRow] = useState<RowDto | undefined>(undefined);
  const pageIndex = page && shownId !== null ? page.tracks.findIndex((track) => track.id === shownId) : -1;
  const pageRow = pageIndex >= 0 ? page?.rows[pageIndex] : undefined;
  const activeRowForProposals = inSuggestions ? (suggestionsSelectionRow ?? pageRow) : pageRow;

  const proposals = useTrackProposals({
    selectedId: shownId,
    selectedRow: activeRowForProposals,
    knownPrepColourId: inSuggestions ? undefined : (queueColour?.id ?? null),
    tagStore,
    myTagComments,
    onEdit,
    onFailure: setEditFailure,
    onNote: setNote,
    onAfterMutate: retry,
  });

  const suggestionIndex = shownId !== null
    ? proposals.suggestionsEntries.findIndex((entry) => entry.trackId === shownId)
    : -1;
  const currentSuggestionRow = suggestionIndex >= 0 ? proposals.suggestionsEntries[suggestionIndex]?.row : undefined;
  useEffect(() => {
    setSuggestionsSelectionRow(currentSuggestionRow);
  }, [currentSuggestionRow]);

  const index = inSuggestions ? suggestionIndex : pageIndex;
  const activeRows = useMemo(
    () => (inSuggestions ? proposals.suggestionsEntries.map((entry) => entry.row) : (page?.rows ?? NO_ROWS)),
    [inSuggestions, proposals.suggestionsEntries, page?.rows],
  );
  // Which rows' audio is gone, the same answer the Library list draws: the
  // row's own, or the follow-up check's for a row the disk was slow on.
  const listedMissing = useSettledMissing(activeRows);
  const activeLength = inSuggestions ? proposals.suggestionsEntries.length : (page?.tracks.length ?? 0);
  const virtual = useMediaRows(activeLength, listRef, index, 58);

  /** Asks the deck to load a track row; resolves whether it loaded. */
  const loadRow = useCallback(async (trackId: string, trackTitle: string, row: RowDto): Promise<boolean> => {
    const ask = ++request.current;
    setPending(trackId);
    setLoadFailed(null);
    const kept =
      page?.tracks.find((queued) => queued.id === loadedTrackId)?.title
      ?? proposals.suggestionsEntries.find((entry) => entry.trackId === loadedTrackId)?.row.title
      ?? null;
    const loaded = await onLoad(row);
    // A later choice supersedes this one, whatever became of it.
    if (ask !== request.current) return loaded;
    setPending(null);
    if (!loaded) setLoadFailed({ wanted: trackTitle, kept });
    return loaded;
  }, [page, proposals.suggestionsEntries, onLoad, loadedTrackId]);

  /** Asks the deck to load a queued track; resolves whether it loaded. */
  const loadQueued = useCallback(
    (track: QueuedTrack, row: RowDto): Promise<boolean> => loadRow(track.id, track.title, row),
    [loadRow],
  );

  const choose = useCallback(async (at: number) => {
    setEditFailure(null);
    setNote(null);
    if (inSuggestions) {
      const entry = proposals.suggestionsEntries[at];
      if (!entry) return;
      await loadRow(entry.trackId, entry.row.title, entry.row);
      return;
    }
    const track = page?.tracks[at];
    const row = page?.rows[at];
    if (!track || !row) return;
    await loadQueued(track, row);
  }, [inSuggestions, proposals.suggestionsEntries, page, loadRow, loadQueued]);

  // Keep the chosen row in view as the keys move it.
  useEffect(() => {
    if (shownId === null) return;
    const option = listRef.current?.querySelector<HTMLElement>(`[data-track="${CSS.escape(shownId)}"]`);
    option?.scrollIntoView?.({ block: "nearest" });
  }, [shownId, queueMode]);

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (activeLength === 0) return;
    const last = activeLength - 1;
    let to: number;
    switch (event.key) {
      case "ArrowDown": to = index < 0 ? 0 : Math.min(last, index + 1); break;
      case "ArrowUp": to = index < 0 ? 0 : Math.max(0, index - 1); break;
      case "Home": to = 0; break;
      case "End": to = last; break;
      // Space is not the queue's: it plays and pauses the deck from anywhere.
      case "Enter": to = index < 0 ? 0 : index; break;
      default: return;
    }
    event.preventDefault();
    event.stopPropagation();
    if (to !== index || event.key === "Enter") void choose(to);
  };

  const title = inSuggestions ? t("Suggestions") : t(TITLES[queue]);
  const selectedRow = inSuggestions
    ? (suggestionIndex >= 0 ? proposals.suggestionsEntries[suggestionIndex]?.row : undefined)
    : pageRow;
  const selected: QueuedTrack | undefined = inSuggestions
    ? (selectedRow ? (page?.tracks.find((tr) => tr.id === selectedRow.id) ?? queuedFromRow(selectedRow)) : undefined)
    : (pageIndex >= 0 ? page?.tracks[pageIndex] : undefined);
  const selectedPrepColour: PrepColour | null = inSuggestions
    ? (colours?.labels.find((c) => c.id === proposals.savedPrepColourId) ?? null)
    : queueColour;

  /**
   * One edit of the chosen track through the window's edit path. A refusal
   * is said in the panel as well as the status line; resolves whether it
   * was written.
   */
  const edit = useCallback(async (what: string, change: (backend: Backend) => Promise<unknown>): Promise<boolean> => {
    let reason: string | null = null;
    const written = await onEdit(what, async (backend) => {
      try {
        return await change(backend);
      } catch (error) {
        reason = error instanceof Error ? error.message : String((error as { message?: unknown } | null)?.message ?? error);
        throw error;
      }
    });
    setEditFailure(written ? null : `${t("Not saved")}: ${reason ?? refusal(protectLibrary)}`);
    return written;
  }, [onEdit, protectLibrary, t]);

  // What async work checks before it moves anything: the shown track and
  // the load request it started under. A DJ who chose another track since
  // owns the selection; nothing started before may move it.
  const shownRef = useRef(shownId);
  shownRef.current = shownId;
  const queueRef = useRef(queue);
  queueRef.current = queue;
  const begin = (): IntakeOperation | null => {
    if (!selected || !page) return null;
    return { gen: request.current, id: selected.id, page, index, queue };
  };
  const owns = (op: IntakeOperation) => request.current === op.gen && shownRef.current === op.id;

  /** One operation at a time (a mark, a save then a mark, a skip): the rest wait for it or are ignored. */
  const exclusive = useCallback(async (work: () => Promise<void>) => {
    if (busyRef.current) return;
    busyRef.current = true;
    setBusy(true);
    try {
      await work();
    } finally {
      busyRef.current = false;
      setBusy(false);
    }
  }, []);

  /**
   * Moves on from the track `op` started on, if the DJ has not chosen
   * another since: the next row of its page, else the first of the next
   * page (`left`: the track has just left the queue, so that page starts
   * one earlier). Answers the track it loaded.
   */
  const advance = useCallback(async (op: IntakeOperation, left: boolean): Promise<string | null> => {
    const next = nextQueuedIndex(op.page.tracks.length, op.index);
    if (next !== null) {
      const track = op.page.tracks[next];
      const row = op.page.rows[next];
      if (!track || !row || !owns(op)) return null;
      await loadQueued(track, row);
      return track.id;
    }
    if (op.page.nextOffset === null) {
      if (owns(op)) setNote(t("That was the last track in the queue."));
      return null;
    }
    const start = op.page.nextOffset - (left ? 1 : 0);
    const backend = await getBackend();
    const following = await backend.intakeQueue(op.queue, start, 1).catch(() => null);
    const track = following?.tracks[0];
    const row = following?.rows[0];
    // The read took a while: the DJ may have moved on meanwhile.
    if (!track || !row || !owns(op)) return null;
    setOffset(start);
    await loadQueued(track, row);
    return track.id;
  }, [loadQueued, t]);

  /**
   * The half-width counter's previous (`-1`) and next (`1`), wbx-69: what
   * choosing the neighbouring row would do, across a page's edge too (one
   * track read, then the view holds its page). A DJ who chose another
   * track while that read was on its way keeps their choice.
   */
  const step = useEventCallback(async (delta: -1 | 1) => {
    if (inSuggestions) {
      const nextAt = index < 0 ? 0 : index + delta;
      if (nextAt < 0 || nextAt >= proposals.suggestionsEntries.length) return;
      await choose(nextAt);
      return;
    }
    if (!page) return;
    const to = counterStep({ length: page.tracks.length, offset: page.offset, nextOffset: page.nextOffset, index }, delta, INTAKE_PAGE);
    if (to === null) return;
    if (to.kind === "row") { await choose(to.at); return; }
    const op = begin();
    if (!op) return;
    setEditFailure(null);
    setNote(null);
    const backend = await getBackend();
    const read = await backend.intakeQueue(op.queue, to.read, 1).catch(() => null);
    const track = read?.tracks[0];
    const row = read?.rows[0];
    if (!owns(op)) return;
    if (!track || !row) { setNote(t("The neighbouring track could not be read.")); return; }
    setOffset(to.offset);
    await loadQueued(track, row);
  });

  /**
   * Accepts a legacy tag/field suggestion from TagPicker fallback.
   */
  const acceptSuggestion = useEventCallback((suggestion: IntakeSuggestion) => exclusive(async () => {
    setNote(null);
    const written = await edit(t("Proposal accepted."), async (backend) => {
      const outcome = await backend.reviewAccept([{ fact: suggestion.fact, token: suggestion.token }]);
      if (outcome.kind !== "done") throw new Error(outcome.message || outcome.kind);
      return outcome;
    });
    if (!written) retry();
  }));

  /** Loads the next track that still has proposals waiting (used after Save or deciding the last proposal in Suggestions). */
  const advanceToNextWaiting = useEventCallback(async (finishedTrackId: string, snapshot: readonly SuggestionsQueueEntry[], fromIndex: number) => {
    const next = snapshot.slice(Math.max(0, fromIndex + 1)).find((entry) => entry.trackId !== finishedTrackId)
      ?? snapshot.find((entry) => entry.trackId !== finishedTrackId);
    if (next) {
      await loadRow(next.trackId, next.row.title, next.row);
    } else {
      setNote(t("That was the last track with proposals waiting."));
    }
  });

  // When in Suggestions and the DJ decides the last waiting proposal on the
  // current track individually (via ✓ / ✕ or Y / N), bring up the next track
  // with something waiting automatically.
  const waitingCountOnSelected = proposals.indexed.all.length;
  const lastTrackWithProposals = useRef<{ id: string; entries: SuggestionsQueueEntry[]; index: number } | null>(null);
  useEffect(() => {
    if (!inSuggestions || !selected) { lastTrackWithProposals.current = null; return; }
    if (waitingCountOnSelected > 0) {
      lastTrackWithProposals.current = { id: selected.id, entries: proposals.suggestionsEntries, index: suggestionIndex };
      return;
    }
    const prev = lastTrackWithProposals.current;
    if (prev && prev.id === selected.id && !busyRef.current) {
      lastTrackWithProposals.current = null;
      void advanceToNextWaiting(prev.id, prev.entries, prev.index);
    }
  }, [inSuggestions, selected, waitingCountOnSelected, proposals.suggestionsEntries, suggestionIndex, advanceToNextWaiting]);

  const saveProposalsAndNext = useEventCallback(() => {
    if (!selected) return;
    const trackId = selected.id;
    const gen = request.current;
    const snapshot = proposals.suggestionsEntries;
    const fromIndex = inSuggestions ? suggestionIndex : snapshot.findIndex((e) => e.trackId === trackId);
    void exclusive(async () => {
      const ok = await proposals.saveAllProposals();
      if (!ok || request.current !== gen || shownRef.current !== trackId) return;
      if (inSuggestions) {
        lastTrackWithProposals.current = null;
        await advanceToNextWaiting(trackId, snapshot, fromIndex);
      } else {
        // In Intake/Problems: move to the next track with proposals waiting if one is queued.
        const nextWaiting = snapshot.slice(Math.max(0, fromIndex + 1)).find((e) => e.trackId !== trackId)
          ?? snapshot.find((e) => e.trackId !== trackId);
        if (nextWaiting && page) {
          const inPage = page.tracks.findIndex((tr) => tr.id === nextWaiting.trackId);
          if (inPage >= 0) await choose(inPage);
          else setNote(t("Proposals saved."));
        } else {
          setNote(t("Proposals saved."));
        }
      }
    });
  });

  const rejectAllAndNext = useEventCallback(() => {
    if (!selected) return;
    const trackId = selected.id;
    const gen = request.current;
    const snapshot = proposals.suggestionsEntries;
    const fromIndex = suggestionIndex;
    void exclusive(async () => {
      const ok = await proposals.rejectAllProposals();
      if (!ok || request.current !== gen || shownRef.current !== trackId) return;
      if (inSuggestions) {
        lastTrackWithProposals.current = null;
        await advanceToNextWaiting(trackId, snapshot, fromIndex);
      }
    });
  });

  const decideProposalField = useEventCallback((key: Parameters<typeof proposals.decideField>[0], action: Parameters<typeof proposals.decideField>[1]) => {
    if (action === "reset") { void proposals.decideField(key, action); return; }
    void exclusive(async () => { await proposals.decideField(key, action); });
  });

  const decideProposalByKey = useEventCallback((verb: "accept" | "reject", bound: Parameters<typeof proposals.decideBoundByKey>[1]) => {
    void exclusive(async () => { await proposals.decideBoundByKey(verb, bound); });
  });

  /**
   * Waits for `id`'s tag writes, then its cue and grid writes (wbx-64);
   * says why any failed and answers whether the mark may go on.
   */
  const tagsWritten = useEventCallback(async (op: IntakeOperation): Promise<boolean> => {
    const why = await tagStore.settled(op.id);
    if (why !== null) {
      if (owns(op)) setEditFailure(`${t("Not saved")}: ${t("tags")}: ${why}`);
      return false;
    }
    const deck = await deckWrites.settled(op.id);
    if (deck === null) return true;
    if (owns(op)) setEditFailure(`${t("Not saved")}: ${deck}`);
    return false;
  });

  // Saves of the title, artist and genre on their way: a mark waits for them, and
  // is not made if one was refused.
  const savesOnTheirWay = useRef(new Set<Promise<boolean>>());
  const savesWritten = async () => (await Promise.all([...savesOnTheirWay.current])).every(Boolean);

  // "Mark and next" steps Undo can take back whole: the track, where it
  // stood in its queue, and the track the view moved to.
  const marks = useRef<IntakeMark[]>([]);

  /**
   * Gives `op`'s track a Prep colour (or none). When that takes it out of
   * the queue and the DJ is still on it, moves on, and remembers the step
   * so that its Undo brings the track back.
   */
  const colourThenNext = useCallback(async (op: IntakeOperation, colour: PrepColour | null): Promise<void> => {
    setNote(null);
    if (!(await savesWritten()) || !owns(op)) return;
    if (!(await tagsWritten(op)) || !owns(op)) return;
    const what = colour === null ? t("Prep colour cleared.") : `${t("Prep colour")}: ${colour.label}.`;
    const written = await edit(what, (backend) => backend.intakeSetPrepColour(op.id, colour?.id ?? null));
    const stays = (colour?.id ?? null) === (queueColour?.id ?? null);
    if (!written || stays || !owns(op)) return;
    const position = op.page.offset + op.index;
    const to = await advance(op, true);
    if (to !== null) marks.current.push({ id: op.id, position, queue: op.queue, advancedTo: to });
  }, [edit, queueColour, advance, t, tagsWritten]);

  const setPrepColour = useEventCallback((colour: PrepColour | null) => {
    if (inSuggestions) {
      if (!selected) return;
      const id = selected.id;
      const what = colour === null ? t("Prep colour cleared.") : `${t("Prep colour")}: ${colour.label}.`;
      void exclusive(async () => { await edit(what, (backend) => backend.intakeSetPrepColour(id, colour?.id ?? null)); });
      return;
    }
    const op = begin();
    if (op) void exclusive(() => colourThenNext(op, colour));
  });
  const markClean = useEventCallback(() => {
    if (inSuggestions) {
      saveProposalsAndNext();
      return;
    }
    const op = begin();
    if (!op) return;
    if (colours?.clean) {
      const clean = colours.clean;
      const hasAnyProposals = proposals.indexed.all.length > 0;
      const prepProp = proposals.indexed.prep_colour;
      const prepDraft = proposals.drafts.get("prep_colour");
      const prepProposedId = prepProp ? (prepProp.fact.after as { id?: number } | null)?.id ?? null : null;
      // Only skip setting Done colour if the proposal/draft already sets Done (or DJ explicitly picked another colour).
      const prepAlreadyHandled = prepProp !== null && (
        prepDraft?.status === "edited"
        || (prepDraft === undefined && prepProposedId === clean.id)
      );
      void exclusive(async () => {
        if (hasAnyProposals) {
          // If a prep_colour proposal proposed something other than Done and DJ clicked Mark done, reject it first.
          if (prepProp !== null && !prepAlreadyHandled) {
            await proposals.decideField("prep_colour", "reject");
          }
          const ok = await proposals.saveAllProposals();
          if (!ok || !owns(op)) return;
          if (prepAlreadyHandled) {
            await advance(op, true);
            return;
          }
        }
        await colourThenNext(op, clean);
      });
    } else if (colours) {
      document.querySelector<HTMLSelectElement>('[data-testid="intake-colour-settings"] select[data-colour-meaning="done"]')?.focus();
    }
  });
  /** Ctrl+Enter in a field: its save, and only if it was written and the DJ is still on the track, the mark. */
  const saveThenMark = useEventCallback((save: () => Promise<boolean>) => {
    if (inSuggestions) {
      void exclusive(async () => {
        const saved = await save();
        if (saved && proposals.indexed.all.length > 0) saveProposalsAndNext();
      });
      return;
    }
    const op = begin();
    if (!op) return;
    const clean = colours?.clean ?? null;
    void exclusive(async () => {
      const saved = await save();
      if (!saved || !owns(op)) return;
      if (clean) await colourThenNext(op, clean);
      else document.querySelector<HTMLSelectElement>('[data-testid="intake-colour-settings"] select[data-colour-meaning="done"]')?.focus();
    });
  });
  const markProblem = useEventCallback(() => {
    if (inSuggestions) return;
    const op = begin();
    if (!op) return;
    const problem = colours?.problem ?? null;
    if (problem && queueColour?.id === problem.id) {
      // Already Problem (the Problems queue): only move on.
      void exclusive(async () => { if (await tagsWritten(op)) await advance(op, false); });
    } else if (problem) {
      void exclusive(() => colourThenNext(op, problem));
    } else if (colours) {
      document.querySelector<HTMLSelectElement>('[data-testid="intake-colour-settings"] select[data-colour-meaning="problem"]')?.focus();
    }
  });
  const skip = useEventCallback(() => {
    setEditFailure(null);
    setNote(null);
    if (inSuggestions) {
      const next = nextQueuedIndex(proposals.suggestionsEntries.length, suggestionIndex);
      if (next !== null) void choose(next);
      else setNote(t("That was the last track with proposals waiting."));
      return;
    }
    const op = begin();
    if (!op) return;
    void exclusive(async () => { if (await tagsWritten(op)) await advance(op, false); });
  });

  // An Undo that put a marked track back in its queue takes the whole step
  // back: the track is chosen and loaded again, on its page. Only while the
  // DJ is still where that step left them; otherwise the chain is broken
  // and nothing moves.
  const restoreAfterUndo = useEventCallback(async () => {
    const top = marks.current.at(-1);
    if (!top) return;
    if (top.queue !== queueRef.current || shownRef.current !== top.advancedTo) {
      marks.current = [];
      return;
    }
    const gen = request.current;
    const backend = await getBackend();
    const back = await backend.intakeQueue(top.queue, top.position, 1).catch(() => null);
    const track = back?.tracks[0];
    const row = back?.rows[0];
    // This Undo was of something else, or the DJ moved meanwhile.
    if (!track || !row || track.id !== top.id) return;
    if (request.current !== gen || shownRef.current !== top.advancedTo) return;
    marks.current.pop();
    setOffset(Math.floor(top.position / INTAKE_PAGE) * INTAKE_PAGE);
    setEditFailure(null);
    setNote(null);
    await loadQueued(track, row);
  });
  useEffect(() => {
    let live = true;
    let stop: (() => void) | null = null;
    void getBackend().then((backend) => {
      if (!live) return;
      stop = backend.onEditHistory((history) => {
        // A step back leaves something to redo.
        if (history.canRedo) void restoreAfterUndo();
      });
    });
    return () => { live = false; stop?.(); };
  }, [restoreAfterUndo]);

  const setEnergy = useCallback((level: number) => {
    if (!selected) return Promise.resolve(false);
    const id = selected.id;
    return edit(level === 0 ? t("Energy cleared.") : `${t("Energy")} ${level}.`, (backend) => backend.edits.setTrackRating([id], level));
  }, [selected, edit, t]);
  const setField = useCallback((field: "title" | "artist" | "genre", value: string) => {
    if (!selected) return Promise.resolve(false);
    const id = selected.id;
    const label = field === "title" ? t("Title saved.") : field === "artist" ? t("Artist saved.") : t("Genre saved.");
    const saving = edit(label, (backend) => backend.edits.setTrackField([id], field, value));
    savesOnTheirWay.current.add(saving);
    void saving.finally(() => savesOnTheirWay.current.delete(saving));
    return saving;
  }, [selected, edit, t]);

  // The view's actions, for the palette and the keys: live while a track is chosen.
  const run = (action: IntakeAction): boolean => {
    if (!selected) return false;
    const level = energyOf(action);
    if (level !== null) {
      if (proposals.indexed.energy) proposals.setEnergyDraft(level);
      else void setEnergy(level);
      return true;
    }
    if (action === "intakeTag") setPicking(true);
    else if (action === "intakeMarkClean") markClean();
    else if (action === "intakeMarkProblem") markProblem();
    else skip();
    return true;
  };
  useCommands({
    intakeMarkClean: () => run("intakeMarkClean"),
    intakeMarkProblem: () => run("intakeMarkProblem"),
    intakeSkip: () => run("intakeSkip"),
    intakeEnergy1: () => run("intakeEnergy1"),
    intakeEnergy2: () => run("intakeEnergy2"),
    intakeEnergy3: () => run("intakeEnergy3"),
    intakeEnergy4: () => run("intakeEnergy4"),
    intakeEnergy5: () => run("intakeEnergy5"),
    intakeTag: () => run("intakeTag"),
  });

  // Their keys: heard on the way down, ahead of the deck (P and Shift with
  // a digit are deck keys in the Export key map; see `intakeEdits.ts`).
  // A text field keeps its keys; Ctrl+Enter there is the field's own.
  const onWindowKey = useEventCallback((event: globalThis.KeyboardEvent) => {
    const action = intakeActionForKey(event, platform, event.target as HTMLElement | null, keyOverrides);
    if (action === null) return;
    event.preventDefault();
    event.stopPropagation();
    if (!event.repeat) run(action);
  });
  useEffect(() => {
    window.addEventListener("keydown", onWindowKey, true);
    return () => window.removeEventListener("keydown", onWindowKey, true);
  }, [onWindowKey]);

  const picker = picking && selected ? (
    <TagPicker
      key={selected.id}
      store={tagStore}
      trackId={selected.id}
      suggestions={selected.suggestions}
      onAccept={(suggestion) => { void acceptSuggestion(suggestion); }}
      tagProposals={proposals.indexed.tags}
      onToggleProposedTag={proposals.toggleTagDraft}
      onClose={() => setPicking(false)}
    />
  ) : null;
  const titleOf = (id: string) =>
    page?.tracks.find((track) => track.id === id)?.title
    ?? proposals.suggestionsEntries.find((entry) => entry.trackId === id)?.row.title
    ?? id;
  const tagFailures = (
    <>
      <TagFailures store={tagStore} titleOf={titleOf} shownTrack={shownId} />
      <DeckWriteFailures titleOf={titleOf} shownTrack={shownId} />
    </>
  );

  const queueCountForSwitcher = queue === "problems" ? (counts?.problems ?? page?.total ?? null) : (counts?.intake ?? page?.total ?? null);
  const switcher = (
    <IntakeQueueSwitcher
      mode={queueMode}
      onMode={(nextMode) => { setQueueMode(nextMode); setEditFailure(null); setNote(null); }}
      queueLabel={t(TITLES[queue])}
      queueCount={queueCountForSwitcher}
      suggestionsCount={proposals.suggestionsCount}
    />
  );

  const beforeCopy = queue === "intake" && !inSuggestions ? (
    <IntakeBeforeCopy setAside={counts?.setAside ?? 0} broughtIn={counts?.broughtIn ?? 0} colours={colours} />
  ) : null;

  // Nothing read yet in Intake/Problems mode: still reading, or the first read failed.
  if (!inSuggestions && !page) {
    return (
      <div className={styles.emptyState} data-testid="intake-loading" data-own-activation="">
        <h2>{title}</h2>
        <p>{libraryLoading ? t("Loading the library…") : failed ?? t("Reading the queue…")}</p>
        {failed !== null && !libraryLoading ? <button type="button" className={styles.offer} onClick={retry}>{t("Retry")}</button> : null}
      </div>
    );
  }
  const stale = !inSuggestions && failed !== null ? (
    <div className={styles.stale} data-testid="intake-stale" role="status">
      <span>{t("Could not be refreshed")}: {failed}. {t("Showing what was read at")} {clock(readAt)}.</span>
      <button type="button" className={styles.retry} onClick={retry}>{t("Retry")}</button>
    </div>
  ) : null;
  if (!inSuggestions && page && page.unavailable != null) {
    return (
      <div className={styles.emptyState} data-testid="intake-empty" data-own-activation="">
        <h2>{title}</h2>
        {stale}
        <IntakeColourSettings />
        <button type="button" className={styles.offer} onClick={() => onQueue("intake")}>{t("Show Intake")}</button>
      </div>
    );
  }
  if (!inSuggestions && page && page.total === 0) {
    const problems = counts?.problems ?? null;
    const suggestionsN = proposals.suggestionsCount;
    return (
      // The offers own Space and Enter: pressing one never plays or pauses the deck.
      <div className={styles.emptyState} data-testid="intake-empty" data-own-activation="">
        <h2>{title}</h2>
        {stale}
        <TagFailures store={tagStore} titleOf={titleOf} shownTrack={null} />
        <DeckWriteFailures titleOf={titleOf} shownTrack={null} />
        {queue === "intake" ? (
          <>
            {(counts?.setAside ?? 0) > 0
              ? <p>{t("Nothing new to prepare. Tracks you add from now on wait here.")}</p>
              : <p>{t("Intake is empty: every track has a Prep colour.")}</p>}
            {beforeCopy}
            <button type="button" className={styles.offer} onClick={() => onQueue("problems")}>
              {t("Show Problems")}{problems !== null ? <span className={styles.offerCount}>{problems}</span> : null}
            </button>
          </>
        ) : (
          <>
            <p>{t("No tracks are marked Problem.")}</p>
            <button type="button" className={styles.offer} onClick={() => onQueue("intake")}>{t("Show Intake")}</button>
          </>
        )}
        {suggestionsN !== null && suggestionsN > 0 ? (
          <button type="button" className={styles.offer} data-testid="intake-empty-suggestions" onClick={() => setQueueMode("suggestions")}>
            {t("Show Suggestions")}<span className={styles.offerCount}>{suggestionsN}</span>
          </button>
        ) : null}
      </div>
    );
  }

  const totalCount = inSuggestions ? proposals.suggestionsEntries.length : (page?.total ?? 0);
  const pageOffset = inSuggestions ? 0 : (page?.offset ?? 0);
  const first = pageOffset + 1;
  const end = pageOffset + activeLength;
  const canStepPrev = inSuggestions
    ? index > 0
    : page !== null && counterStep({ length: page.tracks.length, offset: page.offset, nextOffset: page.nextOffset, index }, -1, INTAKE_PAGE) !== null;
  const canStepNext = inSuggestions
    ? proposals.suggestionsEntries.length > 0 && (index < 0 ? true : index + 1 < proposals.suggestionsEntries.length)
    : page !== null && counterStep({ length: page.tracks.length, offset: page.offset, nextOffset: page.nextOffset, index }, 1, INTAKE_PAGE) !== null;
  const counterSummary = inSuggestions
    ? (suggestionIndex >= 0 ? proposals.suggestionsEntries[suggestionIndex]?.fieldsSummary ?? "" : "")
    : (selected ? t(needsLine(selected)) : "");
  const showFirstBeat = onShowFirstBeat
    ? (trackId: string, timeMs: number) => {
        const row = selectedRow?.id === trackId ? selectedRow : proposals.reviewRead.listing?.decks[trackId];
        if (row) onShowFirstBeat(row, timeMs);
      }
    : undefined;

  return (
    <div
      className={styles.view}
      data-testid="intake-view"
      data-queue={inSuggestions ? "suggestions" : queue}
      data-stale={!inSuggestions && failed !== null ? "" : undefined}
      // Every control here owns Space and Enter (the page buttons, Retry):
      // none of them ever reaches the deck's Play/Pause or Load.
      data-own-activation=""
    >
      <section className={styles.queue} aria-label={inSuggestions ? t("Suggestions queue") : t(`${TITLES[queue]} queue`)}>
        {switcher}
        {/* At half width (wbx-69) this heading is the queue: the position,
            what the chosen track needs, previous and next; the list and
            its pages give way (`IntakeView.module.css`). */}
        <header className={styles.heading} role="group" aria-label={inSuggestions ? t("Suggestions counter") : t(`${TITLES[queue]} counter`)} data-track={selected?.id}>
          <h2>{title}</h2>
          <span className={styles.position} data-testid="intake-position">
            {queuePosition(index < 0 ? -1 : pageOffset + index, totalCount)}
          </span>
          <span className={`${styles.counterOnly} ${styles.counterNeeds}`} data-testid="intake-counter-needs" title={inSuggestions ? counterSummary : (selected ? needsLine(selected, true) : undefined)}>
            {counterSummary}
          </span>
          <span className={`${styles.counterOnly} ${styles.counterSteps}`}>
            <button type="button" className={styles.step} aria-label={t("Previous track")} title={t("Previous track")}
              disabled={!canStepPrev}
              onClick={() => { void step(-1); }}>◀</button>
            <button type="button" className={styles.step} aria-label={t("Next track")} title={t("Next track")}
              disabled={!canStepNext}
              onClick={() => { void step(1); }}>▶</button>
          </span>
        </header>
        <MediaColumns {...media} />
        {beforeCopy}
        {stale}
        {tagFailures}
        {picker}
        {loadFailed !== null ? (
          <p className={styles.loadFailed} data-testid="intake-load-failed" role="status">
            {t("Could not load")} “{loadFailed.wanted}”{loadFailed.kept !== null ? <>; {t("the player still has")} “{loadFailed.kept}”</> : null}.
          </p>
        ) : null}
        {inSuggestions && proposals.suggestionsEntries.length === 0 ? (
          <div className={styles.emptyState} data-testid="intake-suggestions-empty">
            <p>{proposals.reviewRead.error ? `${t("Could not read proposals")}: ${proposals.reviewRead.error}` : t("No tracks have proposals waiting.")}</p>
            <button type="button" className={styles.offer} onClick={() => setQueueMode("queue")}>{t("Show Intake")}</button>
          </div>
        ) : (
          <div
            ref={listRef}
            className={styles.rows}
            role="listbox"
            aria-label={inSuggestions ? t("Suggestions queue") : t(`${TITLES[queue]} queue`)}
            aria-activedescendant={selected ? optionId(selected.id) : undefined}
            tabIndex={0}
            onKeyDown={onKeyDown}
          >
            <div style={{ height: virtual.getTotalSize(), position: "relative" }}>
              {virtual.getVirtualItems().map((item) => {
                const at = item.index;
                if (inSuggestions) {
                  const entry = proposals.suggestionsEntries[at]!;
                  return (
                    <div key={entry.trackId} data-index={at} ref={virtual.measureElement} style={{ position: "absolute", top: 0, width: "100%", transform: `translateY(${item.start}px)` }}>
                      <SuggestionQueueRow
                        entry={entry}
                        listedMissing={listedMissing(entry.row)}
                        media={media.choice}
                        deferMedia={virtual.isScrolling}
                        selected={at === index}
                        onChoose={() => { void choose(at); }}
                        onDragRow={onDragRow}
                      />
                    </div>
                  );
                }
                const track = page!.tracks[at]!;
                return (
                  <div key={track.id} data-index={at} ref={virtual.measureElement} style={{ position: "absolute", top: 0, width: "100%", transform: `translateY(${item.start}px)` }}>
                    <QueueRow onDragRow={onDragRow} track={track} row={page!.rows[at]!} listedMissing={listedMissing(page!.rows[at]!)} media={media.choice} deferMedia={virtual.isScrolling} selected={at === index} onChoose={() => { void choose(at); }} />
                  </div>
                );
              })}
            </div>
          </div>
        )}
        {!inSuggestions && page && (page.offset > 0 || page.nextOffset !== null) ? (
          // Outside the listbox, so its keys are the buttons' own.
          <nav className={styles.pages} aria-label={t("Queue pages")}>
            <button type="button" className={styles.more} disabled={page.offset === 0}
              onClick={() => setOffset(Math.max(0, page.offset - INTAKE_PAGE))}>
              {t("Previous")}
            </button>
            <span data-testid="intake-page">{first}–{end} {t("of")} {page.total}</span>
            <button type="button" className={styles.more} disabled={page.nextOffset === null}
              onClick={() => { if (page.nextOffset !== null) setOffset(page.nextOffset); }}>
              {t("Next")}
            </button>
          </nav>
        ) : null}
      </section>
      {selected ? (
        <IntakeTrackPanel
          track={selected}
          genre={selectedRow?.genre ?? ""}
          energy={selectedRow?.rating ?? 0}
          prepColour={selectedPrepColour}
          colours={colours}
          coloursFailed={coloursFailed}
          onRetryColours={retryColours}
          onTitle={(value) => setField("title", value)}
          onArtist={(value) => setField("artist", value)}
          onGenre={(value) => setField("genre", value)}
          onEnergy={setEnergy}
          onPrepColour={setPrepColour}
          onSaveThenMark={saveThenMark}
          onMarkClean={markClean}
          onMarkProblem={markProblem}
          onSkip={skip}
          busy={busy}
          failure={editFailure}
          note={note}
          keys={{
            markClean: intakeChord("intakeMarkClean", keyOverrides),
            markProblem: intakeChord("intakeMarkProblem", keyOverrides),
            skip: intakeChord("intakeSkip", keyOverrides),
          }}
          platform={platform}
          suggestionsUnavailable={page?.suggestionsUnavailable ?? null}
          tags={(
            <IntakeTagPanel
              onPick={() => setPicking(true)}
              store={tagStore}
              trackId={selected.id}
              suggestions={selected.suggestions}
              onAccept={(suggestion) => { void acceptSuggestion(suggestion); }}
              tagProposals={proposals.indexed.tags}
              proposalDrafts={proposals.drafts}
              onToggleProposedTag={proposals.toggleTagDraft}
              onDecideTagProposal={decideProposalField}
              onResolveNewerTag={proposals.resolveNewer}
              busy={busy}
              protectLibrary={protectLibrary}
            />
          )}
          protectLibrary={protectLibrary}
          proposals={proposals.indexed}
          proposalDrafts={proposals.drafts}
          editedCount={proposals.editedCount}
          dismissedCount={proposals.dismissedCount}
          onTextDraft={proposals.setTextDraft}
          onEnergyDraft={proposals.setEnergyDraft}
          onPrepColourDraft={proposals.setPrepColourDraft}
          onDecideProposal={decideProposalField}
          onDecideProposalKey={decideProposalByKey}
          onResolveNewer={proposals.resolveNewer}
          onSaveProposals={saveProposalsAndNext}
          onRejectAllProposals={rejectAllAndNext}
          inSuggestionsQueue={inSuggestions}
          canShowFirstBeat={showFirstBeat !== undefined && selectedRow !== undefined}
          onShowFirstBeat={showFirstBeat}
        />
      ) : (
        <section className={styles.panel} aria-label={t("Track")} data-testid="intake-panel">
          <p className={styles.hint}>{t("Choose a track in the queue to load it into the player.")}</p>
          <ol className={styles.howTo} data-testid="intake-how">
            <li>{t("Listen, and give it an Energy.")}</li>
            <li>{t("Click the tags that fit.")}</li>
            <li>{t("Check its hot cues and its grid.")}</li>
            <li>{t("Mark it done: it leaves the queue and the next track loads.")}</li>
          </ol>
          {note !== null ? <p className={styles.hint} data-testid="intake-note" role="status">{note}</p> : null}
          {page?.suggestionsUnavailable != null ? (
            <p className={styles.hint} data-testid="intake-suggestions-unavailable">{t("Proposed titles, artists and tags could not be read")}: {page.suggestionsUnavailable}</p>
          ) : null}
        </section>
      )}
    </div>
  );
}

const NO_ROWS: readonly RowDto[] = [];

function optionId(trackId: string): string {
  return `intake-track-${trackId}`;
}

function SuggestionQueueRow({
  entry,
  listedMissing,
  media,
  deferMedia,
  selected,
  onChoose,
  onDragRow,
}: {
  entry: SuggestionsQueueEntry;
  listedMissing: boolean;
  media: MediaChoice;
  deferMedia: boolean;
  selected: boolean;
  onChoose: () => void;
  onDragRow?: ((row: RowDto | null) => void) | undefined;
}) {
  const { row } = entry;
  const missing = useMissingAudio(entry.trackId, listedMissing);
  const t = useTranslation();
  const { keyDisplay } = usePreferences().view;
  const facts = useMemo(
    () => [row.artist, row.bpmX100 > 0 ? String(Math.round(row.bpmX100 / 100)) : "", formatKey(row.key, keyDisplay)].filter((part) => part !== "").join(" · "),
    [row, keyDisplay],
  );
  return (
    <div
      id={optionId(entry.trackId)}
      className={styles.row}
      style={{ gridTemplateColumns: `${media.artwork ? "24px " : ""}minmax(0, 1fr) ${media.preview ? "76px" : ""}` }}
      role="option"
      aria-selected={selected}
      data-track={entry.trackId}
      data-low={entry.hasLowConfidence || undefined}
      onPointerDown={(event) => { if (event.button === 0) onChoose(); }}
      draggable={onDragRow !== undefined}
      onDragStart={(event) => {
        event.dataTransfer.effectAllowed = "copy";
        event.dataTransfer.setData("text/plain", row.id);
        onDragRow?.(row);
      }}
      onDragEnd={() => onDragRow?.(null)}
    >
      {media.artwork ? <span className={styles.rowArt} data-col="artwork"><TrackArtwork row={row} /></span> : null}
      <div className={styles.rowText}>
        <span className={styles.rowTitle}>{missing ? <span role="img" aria-label="File is Missing" title="Audio file missing">! </span> : null}{row.title || t("Untitled")}</span>
        <span className={styles.rowFacts}>{facts}</span>
        <span className={styles.rowNeeds} data-testid="intake-needs">{entry.fieldsSummary}</span>
      </div>
      {media.preview ? <span data-col="preview">{row.analysed ? <WaveformPreview defer={deferMedia} trackId={row.id} width={76} height={18} hotCues={row.hotCues} memoryCues={row.memoryCues} memoryCueColours={row.memoryCueColours} durationSec={row.durationSec} /> : null}</span> : null}
    </div>
  );
}

function QueueRow({ track, row, listedMissing, media, deferMedia, selected, onChoose, onDragRow }: { track: QueuedTrack; row: RowDto; listedMissing: boolean; media: MediaChoice; deferMedia: boolean; selected: boolean; onChoose: () => void; onDragRow?: ((row: RowDto | null) => void) | undefined }) {
  // The newest look at the file, whatever made it (`audioAvailability`), as `RowEdge` in the Library list.
  const missing = useMissingAudio(track.id, listedMissing);
  const t = useTranslation();
  const { keyDisplay } = usePreferences().view;
  const facts = useMemo(
    () => [track.artist, track.bpm !== null ? String(Math.round(track.bpm)) : "", formatKey(track.key, keyDisplay)].filter((part) => part !== "").join(" · "),
    [track, keyDisplay],
  );
  return (
    <div
      id={optionId(track.id)}
      className={styles.row}
      style={{ gridTemplateColumns: `${media.artwork ? "24px " : ""}minmax(0, 1fr) ${media.preview ? "76px" : ""}` }}
      role="option"
      aria-selected={selected}
      data-track={track.id}
      // The pointer chooses; the keys are the listbox's.
      onPointerDown={(event) => { if (event.button === 0) onChoose(); }}
      // And it can be carried to the Player band, as a row of the List can.
      draggable={onDragRow !== undefined}
      onDragStart={(event) => {
        event.dataTransfer.effectAllowed = "copy";
        event.dataTransfer.setData("text/plain", row.id);
        onDragRow?.(row);
      }}
      onDragEnd={() => onDragRow?.(null)}
    >
      {media.artwork ? <span className={styles.rowArt} data-col="artwork"><TrackArtwork row={row} /></span> : null}
      <div className={styles.rowText}>
      <span className={styles.rowTitle}>{missing ? <span role="img" aria-label="File is Missing" title="Audio file missing">! </span> : null}{track.title || t("Untitled")}</span>
      <span className={styles.rowFacts}>{facts}</span>
      <span className={styles.rowNeeds} data-testid="intake-needs">{t(needsLine(track))}</span>
      </div>
      {media.preview ? <span data-col="preview">{row.analysed ? <WaveformPreview defer={deferMedia} trackId={row.id} width={76} height={18} hotCues={row.hotCues} memoryCues={row.memoryCues} memoryCueColours={row.memoryCueColours} durationSec={row.durationSec} /> : null}</span> : null}
    </div>
  );
}
