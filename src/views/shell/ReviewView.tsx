import { ConfidenceInput } from "./ConfidenceInput";
/**
 * The Review view (wbx-74): the Facts waiting for the DJ, grouped by Run,
 * and the DJ's accept, reject and reopen through the Library service's own
 * commands (wbx-27). It adds no logic beyond selection and the confidence
 * threshold (`docs/design/screens/review`).
 *
 * What stays true here:
 * - Every accept sends the token of the listing SHOWN. A refusal because
 *   something changed re-reads, shows the new listing with what changed
 *   marked, and waits for the DJ to decide again; nothing is retried.
 * - While the DJ's pointer (or keyboard focus) is on the list, nothing in
 *   it moves: a new listing is held and announced; decided rows stay in
 *   place, marked, until the DJ leaves the list. So a row arriving live
 *   never lands under the pointer, and the count a bulk control states is
 *   exactly the set it sends.
 * - A part-way accept is shown as what was applied and what was not.
 * - A rejection can be reopened here.
 * - Every control owns its activation (`data-own-activation` on the view),
 *   so Space and Enter press it and never reach the deck.
 */
import { useCallback, useEffect, useMemo, useRef, useState, type FocusEvent, type KeyboardEvent, type MouseEvent } from "react";

import { confirmHandler } from "@/ipc/confirmHost";
import { getBackend } from "@/ipc/client";
import type { RowDto } from "@/ipc/types";
import {
  acceptNote, afterDecision, atOrBelow, bulkLabel, changedText, bulkAcceptable, clearSelected, decidedNow, emptyBoard, fieldChoices, fieldText, isLow, isRowOnly, pendingChanges,
  pinBoard, reasonText, received, restoredRow, refusedBoard, rowsToAccept, showLatest, shownGroups, sourceText, toggleSelected, valueText, whyText,
  type Board, type DecisionOutcome, type ListingChanges, type RejectedFact, type ReviewRun, type ShownGroup,
} from "@/lib/reviewQueue";

import { readReviewNow, requestReviewRead, restartReviewRead, useReviewRead } from "./reviewQueueStore";
import { ReviewCards } from "./ReviewCards";
import { useReviewRowKeys } from "./reviewRowKeys";
import { useServiceActivity } from "./useServiceActivity";
import styles from "./ReviewView.module.css";

/** The bulk threshold a Run starts with (the design's "Accept ≥ 0.80"). */
export const DEFAULT_THRESHOLD = 0.8;

export interface ReviewViewProps {
  /** Loads a track into the deck and plays it, staying in the view. */
  onListen?: ((row: RowDto) => void) | undefined;
  /** Loads a track if needed, seeks to `timeMs` and opens the Wave. */
  onShowFirstBeat?: ((row: RowDto, timeMs: number) => void) | undefined;
  /** A track of the list is being dragged (to the Player band, as from the List), or the drag is over. */
  onDragRow?: ((row: RowDto | null) => void) | undefined;
  /** The deck's track, marked on its rows. */
  loadedTrackId?: string | null | undefined;
}

type Verb = "accept" | "reject" | "reopen";
export type ReviewLayout = "cards" | "rows";
const LAYOUT_KEY = "wbx.review.layout";
/** The bar with the Cards/Rows switch, the field and confidence filters and
 *  the filtered accept/reject buttons. Off: the DJ reviews track by track on
 *  the cards and found the bar and the Rows table added nothing (2026-11-28).
 *  The code stays until Review is folded into Intake. */
const SHOW_FILTER_BAR: boolean = false;
function storedLayout(): ReviewLayout {
  if (!SHOW_FILTER_BAR) return "cards";
  try { return window.localStorage.getItem(LAYOUT_KEY) === "rows" ? "rows" : "cards"; } catch { return "cards"; }
}
export const ROW_UNDO_MS = 8_000;
interface RowUndo { fact: number; verb: "accept" | "reject"; entry?: number; until: number }

interface Said {
  verb: Verb;
  outcome: DecisionOutcome;
}

/** The longest a decision is waited on before the view says it had no answer. */
export const DECISION_DEADLINE_MS = 20_000;
/** The longest the read after a decision is waited on before the view says so. */
export const REFRESH_DEADLINE_MS = 4_000;

/** `promise`, or `null` when it has not settled within `ms`. */
function within<T>(promise: Promise<T>, ms: number): Promise<T | null> {
  return new Promise((resolve, reject) => {
    const at = setTimeout(() => resolve(null), ms);
    promise.then((v) => { clearTimeout(at); resolve(v); }, (e: unknown) => { clearTimeout(at); reject(e instanceof Error ? e : new Error(String(e))); });
  });
}

/**
 * A decision control's click: only the first activation of a gesture. The
 * second click of a double-click (`detail > 1`) is ignored; a key's
 * auto-repeat is stopped on the view itself (`stopRepeats`).
 */
function firstOfGesture(run: () => void): (event: MouseEvent) => void {
  return (event) => {
    if (event.detail > 1) return;
    run();
  };
}

/** A held Enter or Space never activates a control again. */
function stopRepeats(event: KeyboardEvent) {
  if (event.repeat && (event.key === "Enter" || event.key === " ")) {
    event.preventDefault();
    event.stopPropagation();
  }
}

/** A rejected row as drawn: `ghost` says what was done to a row kept in place. */
interface RejectedShown {
  row: RejectedFact;
  ghost: string | null;
}

const PAST: Record<Verb, string> = { accept: "accepted", reject: "rejected", reopen: "reopened" };

function when(ms: number): string {
  const d = new Date(ms);
  const today = new Date();
  const time = d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  return d.toDateString() === today.toDateString() ? `today ${time}` : `${d.toLocaleDateString([], { month: "short", day: "2-digit" })} ${time}`;
}

function runTitle(run: ReviewRun | null): string {
  return run ? `Run ${run.id} · ${run.description || "no description"}` : "Run not known";
}

function factWord(n: number): string {
  return n === 1 ? "1 suggestion" : `${n} suggestions`;
}

function changeLine(c: ListingChanges): string {
  const parts: string[] = [];
  if (c.added.length > 0) parts.push(`${c.added.length} new`);
  if (c.changed.length > 0) parts.push(`${c.changed.length} changed`);
  if (c.gone.length > 0) parts.push(`${c.gone.length} gone`);
  return parts.join(", ");
}

export function ReviewView({ onListen, onShowFirstBeat, onDragRow, loadedTrackId = null }: ReviewViewProps) {
  const read = useReviewRead(true);
  const [board, setBoard] = useState<Board>(emptyBoard);
  const seen = useRef<unknown>(null);
  const [thresholds, setThresholds] = useState<ReadonlyMap<number | null, number>>(new Map());
  const [field, setField] = useState("all");
  // Cards (a track now and as proposed, side by side) or the table's rows; the DJ's choice is kept.
  const [layout, setLayout] = useState<ReviewLayout>(storedLayout);
  const chooseLayout = (next: ReviewLayout) => {
    setLayout(next);
    try { window.localStorage.setItem(LAYOUT_KEY, next); } catch { /* a choice that cannot be kept still applies now */ }
  };
  const [minimum, setMinimum] = useState(0);
  const [ceiling, setCeiling] = useState(0.6);
  const [rowUndo, setRowUndo] = useState<RowUndo | null>(null);
  const inFlight = useRef(false);
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<Said | null>(null);
  const [lastRejection, setLastRejection] = useState<{ entry: number; count: number } | null>(null);
  const [rejectedOpen, setRejectedOpen] = useState(false);
  const [rejected, setRejected] = useState<{ rows: RejectedShown[]; error: string | null } | null>(null);
  const [rejectedLatest, setRejectedLatest] = useState<RejectedFact[] | null>(null);
  const [rejectedDone, setRejectedDone] = useState<ReadonlyMap<number, string>>(new Map());
  const [refreshProblem, setRefreshProblem] = useState<string | null>(null);
  const [protectedNow, setProtectedNow] = useState<boolean | null>(null);
  const [pointerIn, setPointerIn] = useState(false);
  const [focusIn, setFocusIn] = useState(false);

  // A new read is shown at once, or held while the DJ is on the list.
  useEffect(() => {
    if (read.listing && read.listing !== seen.current) {
      seen.current = read.listing;
      const listing = read.listing;
      setBoard((b) => received(b, listing));
    }
  }, [read.listing]);

  useEffect(() => {
    if (!rowUndo) return;
    const timer = setTimeout(() => setRowUndo(null), Math.max(0, rowUndo.until - Date.now()));
    return () => clearTimeout(timer);
  }, [rowUndo]);

  // The table holds a new listing back while the pointer or the focus is
  // anywhere on it, because a row arriving would move the rows under the
  // hand. The cards do not move like that: a track's changes are drawn in
  // place, so what an assistant records shows as it arrives (DJ,
  // 2026-11-28: changes only appeared after clicking away and back). They
  // hold only while the pointer or focus is on a control that decides.
  const [cardHold, setCardHold] = useState(false);
  const pinned = (layout === "cards" ? cardHold : pointerIn || focusIn) || busy || confirming || rowUndo !== null;
  useEffect(() => { setBoard((b) => pinBoard(b, pinned)); }, [pinned]);

  const allGroups = useMemo(() => shownGroups(board), [board]);
  const groups = allGroups.map(group => ({ ...group, rows: group.rows.filter(({ fact }) =>
    (field === "all" || fact.field === field) && fact.confidence >= minimum) })).filter(group => group.rows.length > 0);
  const matching = groups.flatMap(group => group.rows.filter(row => !row.ghost).map(row => row.fact));
  const pending = busy ? null : pendingChanges(board);
  const acceptFiltered = bulkAcceptable(matching, minimum);
  const rejectFiltered = atOrBelow(matching, ceiling);
  const shown = board.shown;
  const working = shown?.runs.some((r) => r.finishedAt === null) ?? false;

  // Library Protection as it is now, followed whoever turns it, apart from
  // the rows shown (wbx-74 review).
  useEffect(() => {
    let live = true;
    let stop: (() => void) | undefined;
    void (async () => {
      const backend = await getBackend();
      const unlisten = await backend.onLibraryProtectionChanged((now) => { if (live) setProtectedNow(now.protectLibrary); });
      if (!live) { unlisten(); return; }
      stop = unlisten;
      const now = await backend.libraryProtection().catch(() => null);
      if (live && now) setProtectedNow((was) => was ?? now.protectLibrary);
    })();
    return () => { live = false; stop?.(); };
  }, []);

  const loadRejected = useCallback(async () => {
    try {
      const backend = await getBackend();
      setRejectedLatest(await backend.reviewRejected());
    } catch (error) {
      setRejected((r) => ({ rows: r?.rows ?? [], error: error instanceof Error ? error.message : String(error) }));
    }
  }, []);

  // The rejected list moves no row under the pointer either: while the DJ
  // is on it, a row reopened (or otherwise gone) stays in place, inert,
  // and new ones go below; let go, it is shown as read.
  useEffect(() => {
    if (rejectedLatest === null) return;
    setRejected((was) => {
      if (!pinned || !was) return { rows: rejectedLatest.map((row) => ({ row, ghost: null })), error: null };
      const now = new Map(rejectedLatest.map((row) => [row.fact, row]));
      const kept = was.rows.map(({ row, ghost }) => (now.has(row.fact) && ghost === null
        ? { row: now.get(row.fact)!, ghost: null }
        : { row, ghost: ghost ?? rejectedDone.get(row.fact) ?? "gone" }));
      const fresh = rejectedLatest.filter((row) => !was.rows.some((r) => r.row.fact === row.fact)).map((row) => ({ row, ghost: null }));
      return { rows: [...kept, ...fresh], error: null };
    });
  }, [rejectedLatest, pinned, rejectedDone]);

  /** Reads the list again after a decision, with a deadline and a failure of its own. */
  const refreshAfter = useCallback(async (verb: Verb, applied: number[]) => {
    let fresh;
    try {
      fresh = await within(readReviewNow(), REFRESH_DEADLINE_MS);
    } catch {
      fresh = null;
    }
    if (fresh === null) {
      setRefreshProblem(`no answer within ${REFRESH_DEADLINE_MS / 1000} s`);
      return;
    }
    if (fresh.error !== null || !fresh.listing) {
      setRefreshProblem(fresh.error ?? "nothing was read");
      return;
    }
    setRefreshProblem(null);
    const listing = fresh.listing;
    seen.current = listing;
    setBoard((b) => verb === "reopen" ? applied.reduce((next, fact) => restoredRow(next, listing, fact), b) : afterDecision(b, listing, applied, PAST[verb]));
  }, []);

  const decide = useCallback(async (verb: Verb, facts: number[], rejection: number | null = null,
    listed?: { fact: number; token: string }[]) => {
    const shownNow = board.shown;
    if ((verb !== "reopen" && (!shownNow || facts.length === 0)) || inFlight.current || board.held) return;
    inFlight.current = true;
    setRowUndo(null);
    setBusy(true);
    let outcome: DecisionOutcome | null;
    try {
      const backend = await getBackend();
      const asked = verb === "accept"
        ? backend.reviewAccept(listed ?? rowsToAccept(shownNow!, facts), listed !== undefined)
        : verb === "reject"
          ? backend.reviewReject(listed ? [] : facts, listed)
          : backend.reviewReopen(facts, rejection);
      outcome = await within(asked, DECISION_DEADLINE_MS);
    } catch (error) {
      outcome = { kind: "refused", code: "failed", message: error instanceof Error ? error.message : String(error) };
    }
    if (outcome === null) {
      outcome = {
        kind: "refused", code: "no_answer",
        message: `The service gave no answer within ${DECISION_DEADLINE_MS / 1000} s: the decision may or may not have been made. Show the list as it is now to see.`,
      };
    }
    // Shown as soon as it returns: never waiting on the read that follows.
    if (listed && outcome.kind === "partial" && outcome.applied && outcome.notApplied) {
      const accounted = new Set([...outcome.applied, ...outcome.notApplied]);
      const skipped = listed.filter(row => !accounted.has(row.fact)).map(row => row.fact);
      if (skipped.length) outcome = { ...outcome, message: `${outcome.message} Skipped changed rows: ${skipped.map(id => `Fact ${id}`).join(", ")}.` };
    }
    const result = outcome;
    setSaid({ verb, outcome: result });
    setBusy(false);
    inFlight.current = false;
    const applied = result.kind === "done" ? result.facts : result.kind === "partial" ? result.applied ?? [] : [];
    if (result.kind === "refused" && (result.code === "review_changed" || result.code === "review_not_waiting" || result.code === "no_answer")) {
      // What is shown stays: nothing replaces it until the DJ asks.
      setBoard(refusedBoard);
    } else if (verb !== "reopen") {
      setBoard((b) => decidedNow(b, applied, PAST[verb]));
    }
    if (result.kind === "done" && result.count === 1 && facts.length === 1 && verb !== "reopen"
      && (verb === "reject" || result.undoEntry !== undefined)) {
      setRowUndo({ fact: facts[0]!, verb, ...(result.undoEntry !== undefined ? { entry: result.undoEntry } : {}), until: Date.now() + ROW_UNDO_MS });
    }
    if (verb === "reject" && result.kind === "done" && result.rejection !== null) {
      setLastRejection({ entry: result.rejection, count: result.count });
    }
    if (verb === "reopen" && result.kind === "done") {
      setLastRejection(null);
      setRejectedDone((m) => new Map([...m, ...result.facts.map((f) => [f, "reopened"] as const)]));
    }
    if (verb !== "accept" && (rejectedOpen || verb === "reopen")) void loadRejected();
    void refreshAfter(verb, applied);
  }, [board, rejectedOpen, loadRejected, refreshAfter]);

  const undoRow = async () => {
    const undo = rowUndo;
    if (!undo || Date.now() >= undo.until || inFlight.current) return;
    if (undo.verb === "reject") {
      await decide("reopen", [undo.fact]);
      return;
    }
    inFlight.current = true;
    setBusy(true);
    setRowUndo(null);
    try {
      const backend = await getBackend();
      const undone = await within(backend.reviewUndo(undo.entry!), DECISION_DEADLINE_MS);
      if (!undone) {
        setBoard(refusedBoard);
        throw new Error("The service gave no answer. Show the list as it is now before deciding again.");
      }
      setSaid(null);
      setBoard(b => decidedNow(b, [undo.fact], "undone"));
      const fresh = await within(readReviewNow(), REFRESH_DEADLINE_MS);
      if (fresh?.listing && fresh.error === null) {
        const listing = fresh.listing;
        seen.current = listing;
        setBoard(b => restoredRow(b, listing, undo.fact));
        setRefreshProblem(null);
      } else {
        setRefreshProblem(fresh?.error ?? "Undo completed, but the refreshed list has not arrived");
      }
    } catch (error) {
      setSaid({ verb: "reopen", outcome: { kind: "refused", code: "undo_failed", message: error instanceof Error ? error.message : String(error) } });
    } finally {
      inFlight.current = false;
      setBusy(false);
    }
  };

  const decideFiltered = async (verb: "accept" | "reject") => {
    if (!board.shown || busy || confirming || board.held) return;
    const facts = verb === "accept" ? acceptFiltered : rejectFiltered;
    const listed = rowsToAccept(board.shown, facts);
    setConfirming(true);
    try {
      const backend = await getBackend();
      const allowed = await (confirmHandler() ?? backend.confirm)(`${bulkLabel(verb, matching, facts, verb === "accept" ? minimum : ceiling)}? This is your decision, recorded in one Run. Rows changed since this listing will be skipped and reported.`,
        { title: "Confirm Review decision", yes: `Confirm ${verb}`, no: "Cancel" });
      if (allowed) await decide(verb, facts, null, listed);
    } finally { setConfirming(false); }
  };

  /**
   * The DJ asked for a fresh read (a new one, whatever a stalled read is
   * doing). Shown at once, wherever the pointer is, unless the list is held
   * after a refusal: then only "Show the list as it is now" replaces it.
   */
  const retry = async () => {
    const fresh = await restartReviewRead();
    const listing = fresh.listing;
    if (fresh.error === null && listing) {
      seen.current = listing;
      setRefreshProblem(null);
      setBoard((b) => (b.held ? received(b, listing) : showLatest(received(b, listing))));
    }
  };

  const onFocusIn = (event: FocusEvent<HTMLElement>) => {
    const target = event.target;
    // Only keyboard focus pins: a clicked button keeps focus after the pointer leaves.
    setFocusIn(typeof target.matches === "function" && target.matches(":focus-visible"));
  };
  const onFocusOut = (event: FocusEvent<HTMLElement>) => {
    if (!event.currentTarget.contains(event.relatedTarget)) setFocusIn(false);
  };

  const thresholdOf = (run: ReviewRun | null) => thresholds.get(run?.id ?? null) ?? DEFAULT_THRESHOLD;
  const protectedLibrary = protectedNow ?? shown?.libraryProtected ?? false;
  const stale = board.held;
  const total = (board.latest ?? shown)?.facts.filter(f => !board.deciding.has(f.fact)).length ?? 0;
  const trackCount = new Set((board.latest ?? shown)?.facts.filter((f) => !board.deciding.has(f.fact)).map((f) => f.track)).size;
  const selected = [...board.selected];

  // Y and N on the focused row (wbx-mvr): the same decision as its ✓ and ✕.
  const rowKeys = useReviewRowKeys({
    shown, held: stale, busy, protectedLibrary,
    decide: (verb, facts) => void decide(verb, facts),
  });

  const listen = (track: string) => {
    const row = shown?.decks[track];
    if (row && onListen) onListen(row);
  };
  const showFirstBeat = (track: string, timeMs: number) => {
    const row = shown?.decks[track];
    if (row && onShowFirstBeat) onShowFirstBeat(row, timeMs);
  };

  return (
    <section className={styles.view} data-testid="review-view" data-own-activation="" aria-label="Review" onKeyDownCapture={stopRepeats}
      onFocusCapture={rowKeys.onFocusCapture} onKeyDown={rowKeys.onKeyDown}>
      {working ? <RunsFinishing /> : null}
      <header className={styles.head}>
        <h2 className={styles.title}><span className={styles.hidden}>Review: </span>Waiting for you</h2>
        <span className={styles.summary} data-testid="review-summary">
          {shown ? `${trackCount} ${trackCount === 1 ? "track" : "tracks"} · ${factWord(total)} waiting` : "Reading…"}
        </span>
        <span className={styles.readAt} title={read.at !== null ? `This list was read at ${new Date(read.at).toLocaleTimeString()}` : undefined}>
          {read.at !== null ? `as of ${new Date(read.at).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}` : null}
          {working ? " · a Run is working" : null}
        </span>
      </header>


      {SHOW_FILTER_BAR && (total > 0 || allGroups.length > 0) ? <div className={styles.filters} data-testid="review-filters">
        <span className={styles.layout} role="group" aria-label="How the proposals are shown">
          <button type="button" className={styles.button} aria-pressed={layout === "cards"} data-testid="review-layout-cards" onClick={() => chooseLayout("cards")}>Cards</button>
          <button type="button" className={styles.button} aria-pressed={layout === "rows"} data-testid="review-layout-rows" onClick={() => chooseLayout("rows")}>Rows</button>
        </span>
        <label>Field <select aria-label="Review field" value={field} onChange={event => { setField(event.target.value); setBoard(clearSelected); }}>
          <option value="all">All fields</option>
          {fieldChoices(allGroups.flatMap(group => group.rows.map(row => row.fact.field)), field).map(value => <option key={value} value={value}>{fieldText(value)}</option>)}
        </select></label>
        <label>Minimum confidence <ConfidenceInput value={minimum} onChange={value => { setMinimum(value); setBoard(clearSelected); }} label="Minimum confidence" /></label>
        <span role="status">{matching.length} matching suggestion{matching.length === 1 ? "" : "s"}</span>
        <button type="button" className={styles.accept} disabled={busy || confirming || stale || protectedLibrary || acceptFiltered.length === 0}
          onClick={firstOfGesture(() => void decideFiltered("accept"))}>{bulkLabel("accept", matching, acceptFiltered, minimum)}</button>
        <label>Reject ceiling <ConfidenceInput value={ceiling} onChange={setCeiling} label="Reject ceiling" /></label>
        <button type="button" className={styles.button} disabled={busy || confirming || stale || rejectFiltered.length === 0}
          onClick={firstOfGesture(() => void decideFiltered("reject"))}>{bulkLabel("reject", matching, rejectFiltered, ceiling)}</button>
        {groups.some(group => group.rows.some(({ fact }) => isRowOnly(fact.field))) ? <span className={styles.dim}>Titles, artists, genres and first beats are accepted individually.</span> : null}
      </div> : null}

      {/* The list and its footer pin together: the chosen bar's count and the
          notices are part of what the DJ is acting on. Notices go below the
          rows, so one appearing never moves a row. */}
      <div
        className={styles.body}
        data-pinned={pinned || undefined}
        onPointerEnter={() => setPointerIn(true)}
        onPointerLeave={() => setPointerIn(false)}
        onFocus={onFocusIn}
        onBlur={onFocusOut}
      >
      <div className={styles.list} data-testid="review-list">

        {shown && groups.length === 0 ? (
          <div className={styles.empty} data-testid="review-empty">
            <h3 className={styles.emptyTitle}>{total > 0 ? "No suggestions match these filters" : "Nothing waiting — Review lets you compare and decide on suggested changes."}</h3>
            <p className={styles.emptyNote}>{total > 0 ? "Change the field or confidence filter to see more suggestions." : <>An assistant or <code>wreckordbox project</code> can propose suggestions for Review; nothing arrives by itself.</>}</p>
          </div>
        ) : null}

        {layout === "cards" && groups.length > 0 ? (
          <ReviewCards rows={groups.flatMap((group) => group.rows)} deckOf={(track) => shown?.decks[track]} board={board}
            busy={busy || stale} protectedLibrary={protectedLibrary} loadedTrackId={loadedTrackId}
            canListen={(track) => onListen !== undefined && shown?.decks[track] !== undefined} onListen={listen}
            onShowFirstBeat={onShowFirstBeat ? showFirstBeat : undefined}
            onDecide={(verb, facts) => void decide(verb, facts)} onDragRow={onDragRow} onHold={setCardHold}
            undo={rowUndo} onUndo={() => void undoRow()} once={firstOfGesture} />
        ) : null}
        {layout === "cards" ? null : groups.map((group) => (
          <RunGroupView
            key={group.run?.id ?? "unknown"}
            group={group}
            threshold={thresholdOf(group.run)}
            onThreshold={(value) => setThresholds((m) => new Map(m).set(group.run?.id ?? null, value))}
            board={board}
            busy={busy || stale}
            protectedLibrary={protectedLibrary}
            loadedTrackId={loadedTrackId}
            canListen={(track) => onListen !== undefined && shown?.decks[track] !== undefined}
            onListen={listen}
            undo={rowUndo}
            onUndo={() => void undoRow()}
            onToggle={(fact) => setBoard((b) => toggleSelected(b, fact))}
            onDecide={(verb, facts) => void decide(verb, facts)}
          />
        ))}
      </div>
      <footer className={styles.foot} data-testid="review-foot">
        {pending || stale ? (
          <div className={styles.pending} role="status" data-testid="review-pending">
            <span>
              {stale
                ? `The list is as you saw it${pending ? `; since then: ${changeLine(pending)}` : ""}. Nothing can be decided until you show it as it is now.`
                : `Changed while you were here: ${pending ? changeLine(pending) : ""}. Shown when you leave the list.`}
            </span>
            <button type="button" className={styles.button} onClick={firstOfGesture(() => setBoard(showLatest))}>Show the list as it is now</button>
          </div>
        ) : null}
        {refreshProblem !== null ? (
          <div className={styles.failed} role="alert" data-testid="review-refresh-failed">
            <span>Your decision's result is above, but the list could not be read again: {refreshProblem}. What is listed may be out of date.</span>
            <button type="button" className={styles.button} onClick={() => void retry()}>Retry</button>
          </div>
        ) : null}
        {selected.length > 0 ? (
          <div className={styles.chosen} data-testid="review-chosen">
            <span>{factWord(selected.length)} chosen</span>
            <button type="button" className={styles.accept} disabled={busy || stale || protectedLibrary} onClick={firstOfGesture(() => void decide("accept", selected))}>
              Accept chosen · {selected.length}
            </button>
            <button type="button" className={styles.button} disabled={busy || stale} onClick={firstOfGesture(() => void decide("reject", selected))}>
              Reject chosen · {selected.length}
            </button>
            <button type="button" className={styles.button} onClick={() => setBoard(clearSelected)}>Clear</button>
          </div>
        ) : null}
        {read.error !== null ? (
          <div className={styles.failed} role="alert" data-testid="review-read-failed">
            <span>Could not read the Facts waiting for you: {read.error}{shown ? " What is listed below may be out of date." : ""}</span>
            <button type="button" className={styles.button} onClick={() => void retry()}>Retry</button>
          </div>
        ) : null}

        {protectedLibrary ? (
          <p className={styles.note} data-testid="review-protected">
            Library Protection is on: nothing can be accepted until you turn it off. Rejecting writes only the Sidecar.
          </p>
        ) : null}

        {rowKeys.refused !== null ? (
          <div className={styles.note} role="status" data-testid="review-key-refused">
            <span>{rowKeys.refused}</span>
            <button type="button" className={styles.button} onClick={rowKeys.dismiss}>Dismiss</button>
          </div>
        ) : null}

        {said ? <Outcome said={said} onDismiss={() => setSaid(null)} /> : null}

        {lastRejection ? (
          <div className={styles.note} data-testid="review-last-rejection">
            <span>Rejected {factWord(lastRejection.count)}.</span>
            <button type="button" className={styles.button} disabled={busy} onClick={firstOfGesture(() => void decide("reopen", [], lastRejection.entry))}>
              Reopen these {lastRejection.count}
            </button>
          </div>
        ) : null}

        <details
          className={styles.rejected}
          data-testid="review-rejected"
          onToggle={(e) => {
            const open = (e.currentTarget).open;
            setRejectedOpen(open);
            if (open) void loadRejected();
          }}
        >
          <summary className={styles.rejectedSummary}>Rejected suggestions</summary>
          {rejected?.error ? <p role="alert" className={styles.failed}>Could not read the rejected suggestions: {rejected.error}</p> : null}
          {rejected && rejected.rows.length === 0 && !rejected.error ? <p className={styles.emptyNote}>Nothing is rejected.</p> : null}
          <ul className={styles.rejectedList}>
            {rejected?.rows.map(({ row: r, ghost }) => (
              <li key={r.fact} className={styles.rejectedRow} data-fact={r.fact} data-ghost={ghost ?? undefined}>
                <span>{shown?.decks[r.track]?.title ?? `Track ${r.track}`}</span>
                <span>{fieldText(r.field)} {valueText(r.field, r.value)}</span>
                <span className={styles.dim}>{sourceText(r.source)} · {r.confidence.toFixed(2)}</span>
                {ghost ? <span className={styles.ghostTag}>{ghost}</span> : (
                  <button type="button" className={styles.button} disabled={busy} onClick={firstOfGesture(() => void decide("reopen", [r.fact]))}
                    aria-label={`Reopen ${fieldText(r.field)} ${valueText(r.field, r.value)} for track ${r.track}`}>
                    Reopen
                  </button>
                )}
              </li>
            ))}
          </ul>
        </details>
      </footer>
      </div>
    </section>
  );
}

/**
 * While a shown Run is working: reads the queue again when the service's
 * active Runs change, since a Run finishing sends no event.
 */
function RunsFinishing() {
  const activity = useServiceActivity();
  const active = activity?.runs?.map((r) => r.id).join(",") ?? null;
  const first = useRef(true);
  useEffect(() => {
    if (first.current) { first.current = false; return; }
    requestReviewRead();
  }, [active]);
  return null;
}

function Outcome({ said, onDismiss }: { said: Said; onDismiss: () => void }) {
  const { verb, outcome } = said;
  if (outcome.kind === "done") {
    return (
      <div className={styles.done} role="status" data-testid="review-outcome" data-outcome="done">
        <span>{PAST[verb][0]!.toUpperCase() + PAST[verb].slice(1)} {factWord(outcome.count)}.</span>
        {outcome.skipped?.length ? <span>Skipped {outcome.skipped.length}: {outcome.skipped.map(id => `Fact ${id}`).join(", ")} changed since listed.</span> : null}
        {outcome.notices?.map((notice, index) => (
          <span key={index} className={styles.dim} data-testid="review-outcome-notice">{notice}</span>
        ))}
        <button type="button" className={styles.button} onClick={onDismiss}>Dismiss</button>
      </div>
    );
  }
  if (outcome.kind === "partial") {
    return (
      <div className={styles.failed} role="alert" data-testid="review-outcome" data-outcome="partial">
        <strong>The accept stopped part-way: not everything was applied.</strong>
        <span data-testid="review-applied">Applied: {outcome.applied ? (outcome.applied.length ? outcome.applied.map((f) => `Fact ${f}`).join(", ") : "none") : "see below"}</span>
        <span data-testid="review-not-applied">Not applied, still waiting: {outcome.notApplied ? (outcome.notApplied.length ? outcome.notApplied.map((f) => `Fact ${f}`).join(", ") : "none") : "see the list"}</span>
        <span className={styles.dim}>{outcome.message}</span>
        <button type="button" className={styles.button} onClick={onDismiss}>Dismiss</button>
      </div>
    );
  }
  const changed = outcome.code === "review_changed" || outcome.code === "review_not_waiting";
  return (
    <div className={styles.failed} role="alert" data-testid="review-outcome" data-outcome="refused" data-code={outcome.code}>
      <strong>
        {outcome.code === "undo_failed" ? "Undo could not be confirmed."
          : changed
          ? `Nothing was ${PAST[verb]}: rows you were shown have changed. The list stays as you saw it; show it as it is now to decide again.`
          : outcome.code === "no_answer"
            ? `No answer: the decision may or may not have been made.`
          : outcome.code === "library_protected"
            ? `Nothing was ${PAST[verb]}: Library Protection is on.`
            : `Nothing was ${PAST[verb]}.`}
      </strong>
      <span className={styles.dim}>{outcome.message}</span>
      <button type="button" className={styles.button} onClick={onDismiss}>Dismiss</button>
    </div>
  );
}

interface RunGroupProps {
  group: ShownGroup;
  threshold: number;
  onThreshold: (value: number) => void;
  board: Board;
  busy: boolean;
  protectedLibrary: boolean;
  loadedTrackId: string | null;
  canListen: (track: string) => boolean;
  onListen: (track: string) => void;
  onToggle: (fact: number) => void;
  undo: RowUndo | null;
  onUndo: () => void;
  onDecide: (verb: "accept" | "reject", facts: number[]) => void;
}

function RunGroupView({ group, threshold, onThreshold, board, busy, protectedLibrary, loadedTrackId, canListen, onListen, onToggle, onDecide, undo, onUndo }: RunGroupProps) {
  const { run } = group;
  const live = group.rows.filter((r) => !r.ghost).map((r) => r.fact);
  // Computed from what is drawn; the same array is what the control sends.
  const below = atOrBelow(live, threshold);
  // Never a proposed title or artist: those only by their own row (wbx-66).
  const acceptable = bulkAcceptable(live, threshold);
  const held = live.filter((f) => f.reason !== "waits_for_dj");
  const label = runTitle(run);
  const marked = board.marked;
  return (
    <section className={styles.run} role="group" aria-label={label} data-run={run?.id ?? ""}>
      <div className={styles.runHead}>
        <span className={styles.runInfo} title={label}>
        <span className={styles.runTitle}>{label}</span>
        <span className={styles.dim}>
          {" "}{run ? `${sourceText(run.source)} · ${when(run.startedAt)} · ` : ""}
          {live.length} waiting
          {run && run.finishedAt === null ? <span className={styles.working} data-testid="review-run-working"> · working</span> : null}
          {held.length > 0 ? ` · ${held.length} held: ${[...new Set(held.map((f) => reasonText(f).replace(/^held: /, "")))].join(", ")}` : ""}
        </span>
        </span>
        <span className={styles.bulk}>
          <label className={styles.threshold}>
            <span>Confidence</span>
            <ConfidenceInput value={threshold} onChange={onThreshold} label={`Confidence for ${label}`} />
          </label>
          <button type="button" className={styles.accept} data-testid="review-bulk-accept"
            disabled={busy || protectedLibrary || acceptable.length === 0}
            onClick={firstOfGesture(() => onDecide("accept", acceptable))}>
            {bulkLabel("accept", live, acceptable, threshold)}
          </button>
          <button type="button" className={styles.button} data-testid="review-bulk-reject"
            disabled={busy || below.length === 0}
            onClick={firstOfGesture(() => onDecide("reject", below))}>
            {bulkLabel("reject", live, below, threshold)}
          </button>
        </span>
      </div>
      <div className={styles.table} role="table" aria-label={`Facts waiting in ${label}`}>
        <div className={styles.header} role="row">
          <span role="columnheader" className={styles.pick}><span className={styles.hidden}>Choose</span></span>
          <span role="columnheader">Track</span>
          <span role="columnheader">Field</span>
          <span role="columnheader" className={styles.now}>Now</span>
          <span role="columnheader">Proposed</span>
          <span role="columnheader">Sure</span>
          <span role="columnheader" className={styles.why}>Why</span>
          <span role="columnheader"><span className={styles.hidden}>Decide</span></span>
        </div>
        {group.rows.map(({ fact: f, ghost }) => {
          const low = isLow(f.confidence);
          const mark = marked?.added.includes(f.fact) ? "added" : marked?.changed.includes(f.fact) ? "changed" : undefined;
          const afterText = valueText(f.field, f.after);
          const what = `${fieldText(f.field)} ${afterText} for ${f.title || f.track}`;
          // A tag's accept adds to the tags set, removes, or replaces (wbx-hpd and tag deltas).
          const rawNote = acceptNote(f.field, f.before, f.after);
          const note = rawNote && !afterText.includes("removes ") ? rawNote : "";
          return (
            <div key={f.fact} role="row" className={styles.row} data-fact={f.fact} data-track={f.track}
              data-low={low || undefined} data-ghost={ghost ?? undefined} data-marked={mark}
              data-loaded={loadedTrackId === f.track || undefined} aria-selected={board.selected.has(f.fact)}>
              <span role="cell" className={styles.pick}>
                {ghost ? null : (
                  <input type="checkbox" checked={board.selected.has(f.fact)} disabled={busy}
                    aria-label={`Choose ${what}`} onChange={() => onToggle(f.fact)} />
                )}
              </span>
              <span role="cell" className={styles.track} title={f.title}>{f.title || f.track}</span>
              <span role="cell" className={styles.dim}>{fieldText(f.field)}</span>
              <span role="cell" className={`${styles.dim} ${styles.now}`}><ValueDiff value={valueText(f.field, f.before)} other={valueText(f.field, f.after)} /></span>
              <span role="cell" className={styles.proposed}><ValueDiff value={valueText(f.field, f.after)} other={valueText(f.field, f.before)} />{note ? <span className={styles.acceptNote}> ({note})</span> : null}</span>
              <span role="cell" className={styles.sure}>
                <span className={styles.bar} aria-hidden="true"><span className={styles.fill} style={{ width: `${Math.round(f.confidence * 100)}%` }} /></span>
                <span>{f.confidence.toFixed(2)}</span>
                {f.held || low ? <span className={styles.lowTag}>{f.held ? "held" : "low"}</span> : null}
              </span>
              <span role="cell" className={`${styles.dim} ${styles.why}`} title={whyText(f)}>{whyText(f)}</span>
              <span role="cell" className={styles.decide}>
                {ghost ? (
                  <><span className={styles.ghostTag}>{ghost}</span>{undo?.fact === f.fact ? <button type="button" className={styles.button} disabled={busy || (undo.verb === "accept" && protectedLibrary)} title="Undo this decision (Enter or Space)" onClick={firstOfGesture(onUndo)}>Undo</button> : null}</>
                ) : (
                  <>
                    <button type="button" className={styles.icon} disabled={!canListen(f.track)}
                      aria-label={`Listen to ${f.title || f.track}`} title="Listen — Space or Enter on this button"
                      onClick={event => { event.currentTarget.focus(); onListen(f.track); }}>▶</button>
                    <button type="button" className={styles.yes} disabled={busy || protectedLibrary}
                      aria-label={`Accept ${what}${note ? ` (${note})` : ""}`} title={protectedLibrary ? "Library Protection is on — Accept (Y) unavailable" : "Accept — Y"}
                      onClick={firstOfGesture(() => onDecide("accept", [f.fact]))}>✓</button>
                    <button type="button" className={styles.no} disabled={busy}
                      aria-label={`Reject ${what}`} title="Reject — N"
                      onClick={firstOfGesture(() => onDecide("reject", [f.fact]))}>✕</button>
                  </>
                )}
              </span>
              {/* Narrow widths (where Field and Now give way): what will be replaced, on its own line. */}
              <span className={styles.fieldNow} data-part="field-now">{fieldText(f.field)}: <ValueDiff value={valueText(f.field, f.before)} other={valueText(f.field, f.after)} /></span>
            </div>
          );
        })}
      </div>
    </section>
  );
}

function ValueDiff({ value, other }: { value: string; other: string }) {
  const [start, change, end] = changedText(value, other);
  return <>{start}{change ? <mark className={styles.diff}>{change}</mark> : null}{end}</>;
}
