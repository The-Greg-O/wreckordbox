/**
 * The Intake view's track panel (wbx-63): the chosen track's title and
 * artist edited in place, Energy 1 to 5, the Prep colour as any of the
 * DJ's labels, and the row of actions: "Mark Clean and next", mark Problem,
 * skip, beside the line saying what is still empty. Nothing here blocks:
 * the DJ works in any order and decides what "done" means.
 *
 * The panel holds no Library state of its own. Every value it shows is the
 * queue's latest read (re-read after every change, so an edit made by the
 * CLI or an agent shows at once), except while the DJ is typing in a field
 * (the draft is theirs until committed) and between a commit and the read
 * that carries it (shown as pending; a refused write drops it again).
 *
 * The edits themselves are `IntakeView`'s (`onTitle` and so on): they go
 * through the window's single edit path and Library Protection.
 */
import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";

import { useTranslation } from "@/i18n";
import type { IntakeColours, PrepColour } from "@/lib/intakeEdits";
import { INTAKE_RULE, needsLine, type IntakeSuggestion, type QueuedTrack } from "@/lib/intakeQueue";
import { describeChord, type KeyChord, type Platform } from "@/lib/shortcuts";
import { FieldSuggestions, useSuggestionKeys } from "./IntakeSuggestions";
import { IntakeColourSettings } from "./IntakeColourSettings";
import styles from "./IntakeTrackPanel.module.css";

export interface IntakeTrackPanelProps {
  track: QueuedTrack;
  /** The track's Energy as the Library holds it (0: not set). */
  energy: number;
  /** The track's Prep colour as its queue says: none in Intake, Problem in Problems. */
  prepColour: PrepColour | null;
  colours: IntakeColours | null;
  coloursFailed: string | null;
  onRetryColours: () => void;
  /** Each resolves whether the edit was written. */
  onTitle: (value: string) => Promise<boolean>;
  onArtist: (value: string) => Promise<boolean>;
  onEnergy: (level: number) => Promise<boolean>;
  onPrepColour: (colour: PrepColour | null) => void;
  onMarkClean: () => void;
  /** Ctrl+Enter in a field: its save, then (only if it saved, and still on this track) the mark. */
  onSaveThenMark: (save: () => Promise<boolean>) => void;
  onMarkProblem: () => void;
  onSkip: () => void;
  /** An edit is being written: the actions wait for it. */
  busy: boolean;
  /** Why the last edit or move did not happen; `null` when it did. */
  failure: string | null;
  /** A note that is not a failure ("That was the last track in the queue."). */
  note: string | null;
  /** The keys, as the palette shows them. */
  keys: { markClean: KeyChord; markProblem: KeyChord; skip: KeyChord };
  platform: Platform;
  /** Why proposed titles and artists could not be read; `null` when they were. */
  suggestionsUnavailable: string | null;
  /** The tag panel (wbx-65), between the pickers and the actions. */
  tags?: ReactNode;
  /** Accepts a proposed title or artist: Review's own decision (wbx-66). */
  onAcceptSuggestion?: (suggestion: IntakeSuggestion) => void;
  /** The proposal being accepted now, if any. */
  accepting?: number | null;
  /** Library Protection is on: nothing can be accepted. */
  protectLibrary?: boolean;
}

/** A title or artist proposal the DJ accepted in this panel, until the queue's read carries it. */
interface AcceptedHere {
  fact: number;
  value: string;
  /** The queue's read the panel held when the DJ accepted. */
  readAtAccept: QueuedTrack;
}

export function IntakeTrackPanel(props: IntakeTrackPanelProps) {
  const { track, energy, prepColour, colours, coloursFailed, onRetryColours, busy, failure, note, keys, platform } = props;
  const t = useTranslation();
  const [pendingEnergy, setPendingEnergy] = useState<number | null>(null);
  // The Library's value arriving (or another track) ends the pending one.
  useEffect(() => { setPendingEnergy(null); }, [energy, track.id]);
  const shownEnergy = pendingEnergy ?? energy;
  const clean = colours?.clean ?? null;

  const setEnergy = (level: number) => {
    const to = level === shownEnergy ? 0 : level;
    setPendingEnergy(to);
    void props.onEnergy(to).then((written) => { if (!written) setPendingEnergy(null); });
  };

  const accepting = props.accepting ?? null;
  const proposed = (field: string) => track.suggestions.filter((s) => s.field === field);
  // What this track's title and artist proposals have been while it is
  // shown (round 3 of the user tests: an accepted proposal's row vanished
  // and the next "accept" moved up under the pointer, and the field showed
  // the old value until the queue was read again). Each field keeps the
  // rows it has shown, and shows a proposal being accepted at once.
  const shown = useRef<{ id: string; rows: Record<string, number>; picks: Map<string, AcceptedHere>; accepted: Set<string> }>(
    { id: track.id, rows: {}, picks: new Map(), accepted: new Set() });
  if (shown.current.id !== track.id) shown.current = { id: track.id, rows: {}, picks: new Map(), accepted: new Set() };
  const reserve = (field: string) => {
    const rows = Math.max(shown.current.rows[field] ?? 0, proposed(field).length);
    shown.current.rows[field] = rows;
    return rows;
  };
  const accept = (suggestion: IntakeSuggestion) => {
    // Only an accept that will be made (nothing else under way) is shown ahead of its answer.
    if ((suggestion.field === "title" || suggestion.field === "artist") && !busy && accepting === null) {
      shown.current.picks.set(suggestion.field, { fact: suggestion.fact, value: suggestion.value, readAtAccept: track });
    }
    props.onAcceptSuggestion?.(suggestion);
  };
  /** The value of a proposal accepted here and not yet in the queue's read; `null` once it is, or it was refused. */
  const acceptedValue = (field: "title" | "artist"): string | null => {
    const pick = shown.current.picks.get(field);
    if (!pick) return null;
    if (!track.suggestions.some((s) => s.fact === pick.fact)) {
      // Decided: the queue's own read carries the value now.
      shown.current.picks.delete(field);
      shown.current.accepted.add(field);
      return null;
    }
    // On its way, or answered and the queue not read again yet: the value
    // stays. A newer read that still lists the proposal means it was refused.
    // A refusal already said (`failure`) ends it at once.
    if (accepting === pick.fact || (pick.readAtAccept === track && failure === null)) return pick.value;
    shown.current.picks.delete(field);
    return null;
  };
  const titleValue = acceptedValue("title") ?? track.title;
  const artistValue = acceptedValue("artist") ?? track.artist;
  const settled = (field: string) => (shown.current.accepted.has(field) ? "Accepted" : "No longer waiting");
  const proposalKeys = useSuggestionKeys({
    shown: track.suggestions,
    busy: busy || accepting !== null,
    protectedLibrary: props.protectLibrary ?? false,
    accept,
  });

  const key = (chord: KeyChord) => (chord.key === "" ? null : <kbd className={styles.key}>{describeChord(chord, platform)}</kbd>);

  return (
    <section
      className={styles.panel}
      aria-label={t("Track")}
      data-testid="intake-panel"
      onFocusCapture={proposalKeys.onFocusCapture}
      onKeyDown={proposalKeys.onKeyDown}
    >
      <div className={styles.scroll} data-testid="intake-editor">
      <div className={styles.fields}>
        <div className={styles.fieldWithProposals}>
          <InPlaceField key={`title:${track.id}`} label={t("Title")} value={titleValue} onCommit={props.onTitle} onSaveThenMark={props.onSaveThenMark} />
          <FieldSuggestions field={t("Title")} suggestions={proposed("title")} accepting={accepting} busy={busy || accepting !== null} onAccept={accept}
            reserve={reserve("title")} settled={settled("title")} />
        </div>
        <div className={styles.fieldWithProposals}>
          <InPlaceField key={`artist:${track.id}`} label={t("Artist")} value={artistValue} onCommit={props.onArtist} onSaveThenMark={props.onSaveThenMark} />
          <FieldSuggestions field={t("Artist")} suggestions={proposed("artist")} accepting={accepting} busy={busy || accepting !== null} onAccept={accept}
            reserve={reserve("artist")} settled={settled("artist")} />
        </div>
      </div>
      {proposalKeys.refused !== null ? <p className={styles.note} data-testid="intake-suggestion-key-refused" role="status">{t(proposalKeys.refused)}</p> : null}

      <div className={styles.pickers}>
        <div className={styles.picker}>
          <span className={styles.label} id="intake-energy-label">{t("Energy")}</span>
          <div className={styles.energy} role="radiogroup" aria-labelledby="intake-energy-label">
            {[1, 2, 3, 4, 5].map((level) => (
              <button
                key={level}
                type="button"
                role="radio"
                aria-checked={shownEnergy === level}
                aria-label={`${t("Energy")} ${level}`}
                title={`${t("Energy")} ${level} (Shift+${level})`}
                data-level={level}
                className={styles.level}
                onClick={() => setEnergy(level)}
              >
                {level}
              </button>
            ))}
          </div>
        </div>
        <div className={styles.picker}>
          <span className={styles.label} id="intake-prep-label">{t("Prep colour")}</span>
          {colours ? (
            <div className={styles.prep} role="radiogroup" aria-labelledby="intake-prep-label">
              {colours.labels.map((colour) => {
                const on = prepColour?.id === colour.id;
                return (
                  <button
                    key={colour.id}
                    type="button"
                    role="radio"
                    aria-checked={on}
                    aria-label={colour.label}
                    title={colour.label === colour.colour ? colour.colour : `${colour.label} (${colour.colour})`}
                    className={styles.chip}
                    disabled={busy}
                    onClick={() => props.onPrepColour(on ? null : colour)}
                  >
                    <span className={styles.swatch} data-prep={colour.colour} aria-hidden="true" />
                    {colour.label}
                  </button>
                );
              })}
            </div>
          ) : (
            <p className={styles.hint} data-testid="intake-colours-unavailable">
              {coloursFailed !== null ? (
                <>
                  {t("The Prep colours could not be read")}: {coloursFailed}{" "}
                  <button type="button" className={styles.small} onClick={onRetryColours}>{t("Retry")}</button>
                </>
              ) : t("Reading the Prep colours…")}
            </p>
          )}
        </div>
      </div>

      {props.tags}

      {props.suggestionsUnavailable !== null ? (
        <p className={styles.hint} data-testid="intake-suggestions-unavailable">{t("Proposed titles, artists and tags could not be read")}: {props.suggestionsUnavailable}</p>
      ) : null}
      {failure !== null ? <p className={styles.failed} data-testid="intake-edit-failed" role="alert">{failure}</p> : null}
      {note !== null ? <p className={styles.note} data-testid="intake-note" role="status">{note}</p> : null}

      </div>
      <footer className={styles.footer}>
      {(!colours?.clean || !colours?.problem) ? <IntakeColourSettings /> : null}
      <div className={styles.actions} data-testid="intake-actions">
        <button
          type="button"
          className={styles.markClean}
          data-choose={clean === null || undefined}
          disabled={busy || !colours}
          title={clean === null ? t("Choose a Done colour below to mark this track done.") : `${clean.label} (${clean.colour})`}
          onClick={props.onMarkClean}
        >
          {t("Mark done and next")}
        </button>
        {key(keys.markClean)}
        <span className={styles.open} data-testid="intake-panel-needs" title={`${needsLine(track, true)}. ${t(INTAKE_RULE)}`}>{needsLine(track, true)}</span>

        <span className={styles.secondary}>
          {key(keys.markProblem)}
          <button type="button" className={styles.small} disabled={busy || !colours} onClick={props.onMarkProblem}>
            {t("Mark Problem")}
          </button>
          {key(keys.skip)}
          <button type="button" className={styles.small} disabled={busy} onClick={props.onSkip}>{t("Skip")}</button>
        </span>
      </div>
      </footer>
    </section>
  );
}

/**
 * A field edited in place. What the DJ types is a draft; Enter or leaving
 * the field saves it, Escape drops it and shows the latest saved value.
 * The baseline a draft is compared with is the latest saved value: the
 * Library's (a value arriving from an agent or the CLI moves it) or the
 * DJ's own last save, so consecutive saves without leaving the field each
 * write. A draft the DJ has typed is never overwritten by a value from
 * elsewhere; with nothing typed, the field shows the new value.
 *
 * One save at a time: a second asks after the first. Ctrl+Enter saves and
 * then marks the track Clean (`onSaveThenMark`, which guards the whole
 * operation); a held key's repeats do nothing. A draft still unsaved when
 * the track changes (another row chosen) is saved for the track it was
 * typed for.
 */
function InPlaceField({ label, value, onCommit, onSaveThenMark }: {
  label: string;
  value: string;
  onCommit: (value: string) => Promise<boolean>;
  onSaveThenMark: (save: () => Promise<boolean>) => void;
}) {
  // The DJ's own text; `null` when they have typed nothing of their own.
  const [draft, setDraft] = useState<string | null>(null);
  // The latest saved value: what a draft is compared with, and what Escape shows.
  const [saved, setSaved] = useState(value);
  const [saving, setSaving] = useState(false);
  const latest = useRef({ draft, saved, commit: onCommit });
  latest.current = { ...latest.current, draft, commit: onCommit };
  const inFlight = useRef<Promise<boolean> | null>(null);

  // A new value from the Library moves the baseline.
  useEffect(() => {
    latest.current.saved = value;
    setSaved(value);
  }, [value]);

  const save = async (): Promise<boolean> => {
    // After any save already on its way.
    if (inFlight.current) await inFlight.current;
    const typed = latest.current.draft;
    if (typed === null || typed === latest.current.saved) {
      if (typed !== null) { latest.current.draft = null; setDraft(null); }
      return true;
    }
    const writing = (async () => {
      setSaving(true);
      const written = await latest.current.commit(typed);
      if (written) {
        latest.current.saved = typed;
        setSaved(typed);
      }
      // Unless the DJ has typed on since, the draft is done with (saved, or
      // refused and back to the saved value).
      if (latest.current.draft === typed) {
        latest.current.draft = null;
        setDraft(null);
      }
      setSaving(false);
      return written;
    })();
    inFlight.current = writing;
    try {
      return await writing;
    } finally {
      if (inFlight.current === writing) inFlight.current = null;
    }
  };

  // Unmounted with a change typed (another track chosen): save it for this one.
  useEffect(() => () => {
    const left = latest.current;
    if (left.draft !== null && left.draft !== left.saved) void left.commit(left.draft);
  }, []);

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    // Every key typed here is the field's: never the deck's, the list's or the view's.
    event.stopPropagation();
    if (event.key === "Enter") {
      event.preventDefault();
      if (event.repeat) return;
      if (event.ctrlKey || event.metaKey) onSaveThenMark(save);
      else void save();
    } else if (event.key === "Escape") {
      event.preventDefault();
      latest.current.draft = null;
      setDraft(null);
    }
  };

  const id = `intake-field-${label}`;
  return (
    <label className={styles.field} htmlFor={id}>
      <span className={styles.label}>{label}</span>
      <input
        id={id}
        className={styles.input}
        type="text"
        spellCheck={false}
        value={draft ?? saved}
        data-pending={saving ? "" : undefined}
        onChange={(event) => {
          latest.current.draft = event.target.value;
          setDraft(event.target.value);
        }}
        onBlur={() => { void save(); }}
        onKeyDown={onKeyDown}
      />
    </label>
  );
}
