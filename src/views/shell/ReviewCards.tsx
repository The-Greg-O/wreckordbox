/**
 * Review as cards (DJ, hands-on 2026-11-28), laid out like Intake: the
 * tracks with something waiting in a list on the left, and on the right the
 * chosen track drawn twice across the whole panel, split down the middle
 * like a diff. On the left card the track as the Library holds it now; on
 * the right the track as it would be with what is proposed. The fields are
 * the same on both and in the same places, so the eye finds the difference
 * by position; the changed ones are highlighted, taken away on the left
 * and added on the right.
 *
 * Each changed line of the Proposed card carries its own Accept and Reject
 * and how sure the proposer was, like a hunk of a diff: a track with two
 * proposals is decided field by field where the change is drawn (first
 * version: one bar a proposal under the cards, which for two proposals read
 * as the same bar drawn twice). One bar under the pair accepts or rejects
 * everything shown for the track. The changed lines are the same rows as
 * the table's (`role="row"` with `data-fact`), so Y and N and Undo work
 * exactly as they do there. A track's changes are shown together whichever
 * Run proposed them. A before and after squeezed into one table
 * row was hard to read; the table is still there under "Rows", with each
 * Run's own bulk actions, for working through many at once.
 */
import { useEffect, useRef, useState, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";

import { getBackend } from "@/ipc/client";
import type { RowDto } from "@/ipc/types";
import { formatBpm, formatDuration } from "@/lib/format";
import { formatKey } from "@/lib/preferences";
import { acceptNote, fieldText, isLow, surestFirst, sourceText, valueText, whyText, type Board, type ShownRow, type WaitingFact } from "@/lib/reviewQueue";
import type { TagPanel } from "@/lib/tagPanel";
import { usePreferences } from "@/store/usePreferences";
import { TrackArtwork } from "./TrackArtwork";
import { firstBeatLineNodes } from "./reviewFirstBeat";
import styles from "./ReviewCards.module.css";

export interface ReviewCardsProps {
  rows: readonly ShownRow[];
  deckOf: (track: string) => RowDto | undefined;
  board: Board;
  busy: boolean;
  protectedLibrary: boolean;
  loadedTrackId: string | null;
  canListen: (track: string) => boolean;
  onListen: (track: string) => void;
  /** Loads the track if needed, seeks to the proposed first beat and opens the Wave. */
  onShowFirstBeat?: ((track: string, timeMs: number) => void) | undefined;
  /** A track of the list is being dragged to the Player band, or the drag is over. */
  onDragRow?: ((row: RowDto | null) => void) | undefined;
  /** The pointer or the focus is on a control that decides (or left it): the listing shown must not change under it. */
  onHold?: ((held: boolean) => void) | undefined;
  onDecide: (verb: "accept" | "reject", facts: number[]) => void;
  undo: { fact: number; verb: "accept" | "reject" } | null;
  onUndo: () => void;
  /** Runs a press once: a click's repeats and a held key do nothing more. */
  once: (run: () => void) => (event: MouseEvent) => void;
}

/** One line of a card: a field, what it holds, and whether a proposal changes it. */
export interface Line {
  key: string;
  label: string;
  value: ReactNode;
  changed: boolean;
  /** The proposer's plain-text reason, shown under the Proposed value and mirrored invisibly on Now so cards stay level. */
  reason?: string;
  /** The proposal that changes it. */
  row?: ShownRow;
}

function energy(value: unknown): ReactNode {
  const level = typeof value === "number" ? Math.max(0, Math.min(5, Math.round(value))) : 0;
  if (level === 0) return <span className={styles.none}>not set</span>;
  return (
    <span className={styles.energy} data-level={level} aria-label={`Energy ${level} of 5`}>
      {[1, 2, 3, 4, 5].map((at) => <span key={at} className={styles.pip} data-on={at <= level || undefined} aria-hidden />)}
      <span className={styles.energyNumber}>{level}</span>
    </span>
  );
}

function shown(field: string, value: unknown): ReactNode {
  if (field === "energy") return energy(value);
  const text = valueText(field, value);
  return text === "—" || text === "" ? <span className={styles.none}>not set</span> : text;
}

/** The track's lines as the Library holds it, then as the waiting Facts would make it. */
/** The names in a tag value's label ("Closer, Opener"), one a chip. */
function names(value: unknown, field = "label"): string[] {
  const label = typeof value === "object" && value !== null ? (value as Record<string, unknown>)[field] : "";
  return typeof label === "string" && label !== "" ? label.split(", ") : [];
}

/** A dimension's tags as chips; `mark` says which are being added or taken away, and `removedNote` names removals on the Proposed card. */
function chips(all: readonly string[], mark: readonly string[] = [], how?: "added" | "removed", removedNote: readonly string[] = []): ReactNode {
  if (all.length === 0 && removedNote.length === 0) return <span className={styles.none}>none</span>;
  return (
    <span className={styles.chips}>
      {all.length === 0 ? <span className={styles.none}>none</span>
        : all.map((name) => <span key={name} className={styles.chip} data-how={mark.includes(name) ? how : undefined}>{mark.includes(name) && how === "added" ? "+ " : ""}{name}</span>)}
      {removedNote.length > 0 ? <span className={styles.removedNote} data-part="removed-note">removes {removedNote.join(", ")}</span> : null}
    </span>
  );
}

/** Builds the Now and Proposed tag-chip nodes for one tag proposal (add, remove, or replace). */
function tagProposalNodes(fact: WaitingFact): { key: string; label: string; before: ReactNode; after: ReactNode } {
  const after = (typeof fact.after === "object" && fact.after !== null ? fact.after : {}) as Record<string, unknown>;
  const dimension = typeof after.dimension === "string" ? after.dimension : String(fact.fact);
  const label = typeof after.dimension_label === "string" && after.dimension_label !== "" ? after.dimension_label : "Tag";
  const before = names(fact.before);
  const proposedNames = names(fact.after);
  const added = names(fact.after, "adds_label");
  const explicitRemoved = names(fact.after, "removes_label");
  const isRemove = after.accept === "remove";
  const isReplace = after.accept === "replace";
  const hasDelta = isRemove || explicitRemoved.length > 0 || Array.isArray(after.proposed_remove);
  const removed = explicitRemoved.length > 0
    ? explicitRemoved
    : (isReplace || isRemove ? before.filter((name) => !proposedNames.includes(name)) : []);
  const shownAfter = hasDelta || isReplace
    ? proposedNames
    : [...before, ...proposedNames.filter((name) => !before.includes(name))];
  const addedMarks = isRemove
    ? []
    : (added.length > 0 ? added : shownAfter.filter((name) => !before.includes(name)));
  return {
    key: `dim:${dimension}`,
    label,
    before: chips(before, removed, "removed"),
    after: chips(shownAfter, addedMarks, "added", removed),
  };
}

/** Several short facts on one line, each under its own small label. */
function pairs(items: readonly (readonly [string, ReactNode])[]): ReactNode {
  return <span className={styles.pairs}>{items.map(([label, value], at) => <span key={label} className={styles.pair2}>{at > 0 ? <span className={styles.pairLabel}>{label}</span> : null}<span>{value}</span></span>)}</span>;
}

export function cardLines(
  deck: RowDto | undefined,
  title: string,
  rows: readonly ShownRow[],
  keyDisplay: Parameters<typeof formatKey>[1],
  panel: TagPanel | null,
  showFirstBeat?: { canShow: boolean; onShow?: ((track: string, timeMs: number) => void) | undefined },
): { now: Line[]; proposed: Line[] } {
  const facts: readonly WaitingFact[] = rows.map((row) => row.fact);
  const rowOf = (fact: WaitingFact) => rows.find((row) => row.fact.fact === fact.fact);
  const by = (field: string) => facts.filter((fact) => fact.field === field);
  const one = (field: string) => by(field)[0];
  const text = (value: string | undefined) => (value && value !== "" ? value : <span className={styles.none}>not set</span>);
  const base: Line[] = [
    { key: "title", label: "Title", value: text(deck?.title ?? title), changed: false },
    { key: "artist", label: "Artist", value: text(deck?.artist), changed: false },
    { key: "album", label: "Album", changed: false, value: by("label").length
      ? text(deck?.album)
      : pairs([["Album", text(deck?.album)], ["Label", text(deck?.label)]]) },
    { key: "genre_field", label: "Genre", value: text(deck?.genre), changed: false },
    { key: "bpm", label: "BPM", value: pairs([
      ["BPM", deck && deck.bpmX100 > 0 ? formatBpm(deck.bpmX100) : text(undefined)],
      ["Key", deck?.key ? formatKey(deck.key, keyDisplay) : text(undefined)],
      ["Time", deck && deck.durationSec > 0 ? formatDuration(deck.durationSec) : text(undefined)],
    ]), changed: false },
    { key: "energy", label: "Energy", value: energy(deck?.rating ?? 0), changed: false },
    // The track's tags, a line a dimension, as the Tag schema (or the Library's MyTags) names them.
    ...(panel?.track ? panel.dimensions.map((dimension): Line => {
      const set = new Set(panel.track?.set[dimension.id] ?? []);
      return { key: `dim:${dimension.id}`, label: dimension.label, value: chips(dimension.tags.filter((tag) => set.has(tag.id)).map((tag) => tag.name)), changed: false };
    }) : []),
  ];
  const now = base.map((line) => ({ ...line }));
  const proposed = base.map((line) => ({ ...line }));
  const put = (key: string, label: string, before: ReactNode, after: ReactNode, fact: WaitingFact) => {
    const row = rowOf(fact);
    const at = now.findIndex((line) => line.key === key);
    const reason = fact.factReason?.trim() || undefined;
    const was: Line = { key, label, value: before, changed: true, ...(reason ? { reason } : {}) };
    const will: Line = { key, label, value: after, changed: true, ...(reason ? { reason } : {}), ...(row ? { row } : {}) };
    if (at >= 0) {
      now[at] = was;
      proposed[at] = will;
    } else {
      now.push(was);
      proposed.push(will);
    }
  };
  for (const field of ["title", "artist", "genre_field", "label"] as const) {
    by(field).sort(surestFirst).forEach((fact, index) => {
      const key = index === 0 ? field : `${field}:${fact.fact}`;
      put(key, fieldText(field), shown(field, fact.before), shown(field, fact.after), fact);
    });
  }
  const energyFact = one("energy");
  if (energyFact) put("energy", fieldText("energy"), shown("energy", energyFact.before), shown("energy", energyFact.after), energyFact);
  const colour = one("prep_colour");
  if (colour) put("prep_colour", "Prep colour", shown("prep_colour", colour.before), shown("prep_colour", colour.after), colour);
  // A proposed tag change is a dimension's line: added chips marked on the right, removed ones struck on the left and noted on the right.
  by("tag").forEach((fact) => {
    const tagLine = tagProposalNodes(fact);
    put(tagLine.key, tagLine.label, tagLine.before, tagLine.after, fact);
  });
  const firstBeat = one("first_beat");
  if (firstBeat) {
    const nodes = firstBeatLineNodes(firstBeat, {
      canShow: showFirstBeat?.canShow ?? false,
      onShow: showFirstBeat?.onShow,
      styles: { firstBeat: styles.firstBeat ?? "", flags: styles.flags ?? "", button: styles.button ?? "" },
    });
    put("first_beat", "First beat", nodes.before, nodes.after, firstBeat);
  }
  // Any other field a later Fact kind brings: shown, never dropped.
  for (const fact of facts) {
    if (["title", "artist", "genre_field", "label", "energy", "prep_colour", "tag", "first_beat"].includes(fact.field)) continue;
    put(`${fact.field}:${fact.fact}`, fieldText(fact.field), shown(fact.field, fact.before), shown(fact.field, fact.after), fact);
  }
  return { now, proposed };
}

/** What the Proposed card needs to decide a changed line where it is drawn. */
interface Deciding {
  board: Board;
  busy: boolean;
  protectedLibrary: boolean;
  onDecide: (verb: "accept" | "reject", facts: number[]) => void;
  undo: { fact: number; verb: "accept" | "reject" } | null;
  onUndo: () => void;
  once: (run: () => void) => (event: MouseEvent) => void;
  /** Spread on whatever holds decision controls. */
  hold: HoldProps;
}

/** The handlers that tell the view the hand is on a decision. */
interface HoldProps { onPointerEnter: () => void; onPointerLeave: () => void; onFocus: () => void; onBlur: () => void }

function Card({ side, deck, lines, deciding }: { side: "now" | "proposed"; deck: RowDto | undefined; lines: readonly Line[]; deciding?: Deciding }) {
  return (
    <article className={styles.card} data-side={side} data-testid={`review-card-${side}`}>
      <header className={styles.cardHead}>
        <span className={styles.sideName}>{side === "now" ? "Now" : "Proposed"}</span>
      </header>
      <div className={styles.cardBody}>
        <span className={styles.art}>{deck ? <TrackArtwork row={deck} /> : null}</span>
        <dl className={styles.lines} role={deciding ? "table" : undefined} aria-label={deciding ? "Proposed changes to this track" : undefined}>
          {lines.map((line) => {
            const row = deciding ? line.row : undefined;
            if (!row || !deciding) {
              return (
                <div key={line.key} className={styles.line} data-changed={line.changed || undefined} data-field={line.key.split(":")[0]}>
                  <dt>{line.label}</dt>
                  <dd>{line.value}</dd>
                  {line.reason ? <p className={`${styles.reason} ${styles.reasonSpacer}`} aria-hidden="true">{line.reason}</p> : null}
                </div>
              );
            }
            // A changed line of the Proposed card is the proposal itself: decided here, like a hunk of a diff.
            const { fact: f, ghost } = row;
            const low = isLow(f.confidence);
            const marked = deciding.board.marked;
            const mark = marked?.added.includes(f.fact) ? "added" : marked?.changed.includes(f.fact) ? "changed" : undefined;
            const afterText = valueText(f.field, f.after);
            const rawNote = acceptNote(f.field, f.before, f.after);
            const note = rawNote && !afterText.includes("removes ") ? rawNote : "";
            const what = `${fieldText(f.field)} ${afterText} for ${f.title || f.track}`;
            return (
              <div key={line.key} role="row" className={`${styles.line} ${styles.hunk}`} data-changed="" data-field={line.key.split(":")[0]}
                data-fact={f.fact} data-track={f.track} data-low={low || undefined} data-ghost={ghost ?? undefined} data-marked={mark}>
                <dt role="cell">{line.label}</dt>
                <dd role="cell">{line.value}</dd>
                <span role="cell" className={styles.sure} title={whyText(f)}>
                  <span className={styles.bar} aria-hidden><span className={styles.fill} style={{ width: `${Math.round(f.confidence * 100)}%` }} /></span>
                  <span>{f.confidence.toFixed(2)}</span>
                  {f.held || low ? <span className={styles.lowTag}>{f.held ? "held" : "low"}</span> : null}
                </span>
                <span role="cell" className={styles.decide} {...deciding.hold}>
                  {ghost ? (
                    <><span className={styles.ghostTag}>{ghost}</span>{deciding.undo?.fact === f.fact ? <button type="button" className={styles.button} disabled={deciding.busy || (deciding.undo.verb === "accept" && deciding.protectedLibrary)} title="Undo this decision" onClick={deciding.once(deciding.onUndo)}>Undo</button> : null}</>
                  ) : (
                    <>
                      <button type="button" className={styles.yes} disabled={deciding.busy || deciding.protectedLibrary}
                        aria-label={`Accept ${what}${note ? ` (${note})` : ""}`} title={deciding.protectedLibrary ? "Library Protection is on — Accept (Y) unavailable" : "Accept this change — Y"}
                        onClick={deciding.once(() => deciding.onDecide("accept", [f.fact]))}>✓</button>
                      <button type="button" className={styles.no} disabled={deciding.busy}
                        aria-label={`Reject ${what}`} title="Reject this change — N"
                        onClick={deciding.once(() => deciding.onDecide("reject", [f.fact]))}>✕</button>
                    </>
                  )}
                </span>
                {line.reason ? <p className={styles.reason} data-part="reason">{line.reason}</p> : null}
              </div>
            );
          })}
        </dl>
      </div>
    </article>
  );
}

export function ReviewCards({ rows, deckOf, board, busy, protectedLibrary, loadedTrackId, canListen, onListen, onShowFirstBeat, onDragRow, onHold, onDecide, undo, onUndo, once }: ReviewCardsProps) {
  const { keyDisplay } = usePreferences().view;
  // One entry a track, in the order its first row comes, whichever Run its rows are from.
  const tracks: { track: string; rows: ShownRow[] }[] = [];
  for (const row of rows) {
    const held = tracks.find((entry) => entry.track === row.fact.track);
    if (held) held.rows.push(row);
    else tracks.push({ track: row.fact.track, rows: [row] });
  }
  const [chosen, setChosen] = useState<string | null>(null);
  // The chosen track, or the first: a track that left the listing gives way to the one that took its place.
  const lastIndex = useRef(0);
  const found = tracks.findIndex((entry) => entry.track === chosen);
  const index = tracks.length === 0 ? -1 : found >= 0 ? found : Math.min(lastIndex.current, tracks.length - 1);
  useEffect(() => { if (index >= 0) lastIndex.current = index; }, [index]);
  const current = index >= 0 ? tracks[index] : undefined;
  const listRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!current) return;
    listRef.current?.querySelector<HTMLElement>(`[data-track="${CSS.escape(current.track)}"]`)?.scrollIntoView?.({ block: "nearest" });
  }, [current]);

  // The chosen track's tags by dimension, from the description Intake's tag panel is drawn from.
  const [panel, setPanel] = useState<TagPanel | null>(null);
  const currentTrack = current?.track ?? null;
  let decided = 0;
  for (const row of rows) if (row.ghost) decided += 1;
  useEffect(() => {
    if (currentTrack === null) return undefined;
    let gone = false;
    void getBackend().then((backend) => backend.intakeTagPanel(currentTrack)).then((next) => { if (!gone) setPanel(next); }).catch(() => { if (!gone) setPanel(null); });
    return () => { gone = true; };
    // Read again when a decision lands: an accepted tag is then one of the track's own.
  }, [currentTrack, decided]);

  // Held while the hand is on a decision; let go when it leaves, and also when the
  // track or what is decided changes, since a control that is removed never says it was left.
  const hold: HoldProps = {
    onPointerEnter: () => onHold?.(true), onPointerLeave: () => onHold?.(false),
    onFocus: () => onHold?.(true), onBlur: () => onHold?.(false),
  };
  useEffect(() => { onHold?.(false); }, [currentTrack, decided, onHold]);
  useEffect(() => () => onHold?.(false), [onHold]);

  const onListKey = (event: KeyboardEvent<HTMLDivElement>) => {
    if (tracks.length === 0) return;
    const last = tracks.length - 1;
    const to = event.key === "ArrowDown" ? Math.min(last, index + 1)
      : event.key === "ArrowUp" ? Math.max(0, index - 1)
      : event.key === "Home" ? 0 : event.key === "End" ? last : -1;
    // Enter on the queue is Listen: the track under judgement goes to the player without leaving the list.
    if (event.key === "Enter" && !event.repeat && current && canListen(current.track)) {
      event.preventDefault();
      event.stopPropagation();
      onListen(current.track);
      return;
    }
    if (to < 0) return;
    event.preventDefault();
    event.stopPropagation();
    setChosen(tracks[to]?.track ?? null);
  };

  const deck = current ? deckOf(current.track) : undefined;
  const title = current?.rows[0]?.fact.title ?? "";
  const lines = current
    ? cardLines(deck, title, current.rows, keyDisplay, panel?.track?.id === current.track ? panel : null, {
        canShow: canListen(current.track),
        onShow: onShowFirstBeat,
      })
    : null;
  const live = current ? current.rows.filter((row) => !row.ghost).map((row) => row.fact) : [];
  const liveIds = live.map((fact) => fact.fact);
  // Accept all takes everything shown for the track, the first beat and its
  // entry cue included: the DJ sees every line it covers (2026-11-28).
  const barAcceptIds = liveIds;
  const sources = [...new Set(live.map((fact) => sourceText(fact.source)))].join(", ");

  // When the last change of a track is decided, the next track with something waiting comes up, as Intake moves on.
  const liveCount = live.length;
  const hadLive = useRef(false);
  useEffect(() => {
    if (liveCount > 0) { hadLive.current = true; return; }
    if (!hadLive.current) return;
    hadLive.current = false;
    const waiting = (entry: { rows: ShownRow[] }) => entry.rows.some((row) => !row.ghost);
    const next = tracks.slice(index + 1).find(waiting) ?? tracks.find(waiting);
    if (next) setChosen(next.track);
    // `tracks` is rebuilt each render; the count is what this answers to.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [liveCount]);

  return (
    <div className={styles.desk} data-testid="review-cards">
      <div
        ref={listRef}
        className={styles.queue}
        role="listbox"
        tabIndex={0}
        aria-label="Tracks with something proposed"
        aria-activedescendant={current ? `review-track-${current.track}` : undefined}
        onKeyDown={onListKey}
      >
        {tracks.map((entry) => {
          const row = deckOf(entry.track);
          const live = entry.rows.filter((r) => !r.ghost);
          const fields = [...new Set(entry.rows.map((r) => fieldText(r.fact.field)))].join(", ");
          const least = Math.min(...entry.rows.map((r) => r.fact.confidence));
          const facts = [row?.artist ?? "", row && row.bpmX100 > 0 ? String(Math.round(row.bpmX100 / 100)) : "", row?.key ? formatKey(row.key, keyDisplay) : ""].filter((part) => part !== "").join(" · ");
          return (
            <div
              key={entry.track}
              id={`review-track-${entry.track}`}
              role="option"
              className={styles.queueRow}
              aria-selected={entry.track === current?.track}
              data-track={entry.track}
              data-decided={live.length === 0 || undefined}
              data-low={isLow(least) || undefined}
              data-loaded={loadedTrackId === entry.track || undefined}
              onPointerDown={(event) => { if (event.button === 0) setChosen(entry.track); }}
              // Carried to the Player band it loads there, as a row of the List or of Intake does.
              draggable={onDragRow !== undefined && row !== undefined}
              onDragStart={(event) => {
                if (!row) return;
                event.dataTransfer.effectAllowed = "copy";
                event.dataTransfer.setData("text/plain", row.id);
                onDragRow?.(row);
              }}
              onDragEnd={() => onDragRow?.(null)}
            >
              <span className={styles.queueTitle}>{row?.title || entry.rows[0]?.fact.title || `Track ${entry.track}`}</span>
              <span className={styles.queueFacts}>{facts}</span>
              <span className={styles.queueNeeds}>
                {live.length === 0 ? "decided" : `${live.length} ${live.length === 1 ? "change" : "changes"}: ${fields}`}
              </span>
            </div>
          );
        })}
      </div>

      {current && lines ? (
        <section className={styles.detail} data-track={current.track} aria-label={title || `Track ${current.track}`}>
          <div className={styles.pair}>
            <Card side="now" deck={deck} lines={lines.now} />
            <Card side="proposed" deck={deck} lines={lines.proposed} deciding={{ board, busy, protectedLibrary, onDecide, undo, onUndo, once, hold }} />
          </div>
          {/* One bar for the track: each change is decided on its own line above, or all of them here. */}
          <div className={styles.trackBar} data-testid="review-track-bar" {...hold}>
            <span className={styles.barSummary}>
              {live.length === 0 ? "Nothing left to decide on this track."
                : `${live.length} ${live.length === 1 ? "change" : "changes"} proposed by ${sources}. Decide each on its line (Y accepts, N rejects), or all here.`}
            </span>
            {protectedLibrary && live.length > 0 ? <span className={styles.locked} data-testid="review-locked">Library is read-only: Accept is off</span> : null}
            <span className={styles.inPlayer} data-testid="review-in-player" data-state={loadedTrackId === current.track ? "this" : loadedTrackId === null ? "empty" : "other"}>
              {loadedTrackId === current.track ? "In the player" : loadedTrackId === null ? "Player empty" : "Player has another track"}
            </span>
            <button type="button" className={styles.button} disabled={!canListen(current.track)} title="Load this track and play it (Enter in the queue)"
              onClick={(event) => { event.currentTarget.focus(); onListen(current.track); }}>▶ Listen <kbd className={styles.keyHint} aria-hidden>↵</kbd></button>
            <button type="button" className={styles.yes} data-testid="review-accept-all" disabled={busy || protectedLibrary || barAcceptIds.length === 0}
              title={protectedLibrary ? "Library Protection is on — Accept unavailable" : barAcceptIds.length === 0 && live.length > 0 ? "Accept First beat on its own line above" : "Accept every change shown for this track"}
              onClick={once(() => onDecide("accept", barAcceptIds))}>✓ {barAcceptIds.length > 1 ? `Accept all ${barAcceptIds.length}` : "Accept"}</button>
            <button type="button" className={styles.no} data-testid="review-reject-all" disabled={busy || live.length === 0}
              title="Reject every change shown for this track"
              onClick={once(() => onDecide("reject", liveIds))}>✕ {live.length > 1 ? `Reject all ${live.length}` : "Reject"}</button>
          </div>
        </section>
      ) : null}
    </div>
  );
}
