/**
 * The Intake view's track panel (wbx-63): the chosen track's title, artist
 * and genre edited in place, Energy 1 to 5, the Prep colour as any of the
 * DJ's labels, tags by dimension, and the row of actions.
 *
 * When an agent has proposals waiting for the chosen track, each proposed
 * value appears pre-filled in its own control (marked as proposed with
 * provenance, confidence, agent reason, and the currently saved value),
 * editable before saving. Nothing is saved just by showing a proposal.
 * Saving resolves untouched proposals via `review.accept`, changed proposals
 * via `review.reject` + the DJ's own edit, and dismissed proposals via
 * `review.reject` alone. Each field can also be decided on its own (or via
 * Y / N when focused).
 */
import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";

import { useTranslation } from "@/i18n";
import type { IntakeColours, PrepColour } from "@/lib/intakeEdits";
import {
  proposedEnergyValue,
  proposedPrepColourId,
  proposedTextValue,
  type BoundProposal,
  type IndexedTrackProposals,
  type ProposalDraft,
  type ProposalDraftMap,
  type ProposalKey,
} from "@/lib/intakeProposals";
import { INTAKE_RULE, needsLine, type QueuedTrack } from "@/lib/intakeQueue";
import { describeChord, type KeyChord, type Platform } from "@/lib/shortcuts";
import { IntakeColourSettings } from "./IntakeColourSettings";
import {
  FirstBeatProposalSection,
  NewerHandArrival,
  ProposalMeta,
  useProposalKeys,
  type FieldDecisionAction,
} from "./IntakeProposalControls";
import styles from "./IntakeTrackPanel.module.css";

export interface IntakeTrackPanelProps {
  track: QueuedTrack;
  /** The track's Genre field as the Library holds it. */
  genre: string;
  /** The track's Energy as the Library holds it (0: not set). */
  energy: number;
  /** The track's Prep colour as the Library holds it (`null`: none). */
  prepColour: PrepColour | null;
  colours: IntakeColours | null;
  coloursFailed: string | null;
  onRetryColours: () => void;
  /** Each resolves whether the edit was written. */
  onTitle: (value: string) => Promise<boolean>;
  onArtist: (value: string) => Promise<boolean>;
  onGenre: (value: string) => Promise<boolean>;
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
  /** Library Protection is on: saving/accepting proposals is disabled. */
  protectLibrary?: boolean;
  /** Waiting proposals for this track, pre-filled in the form. */
  proposals: IndexedTrackProposals;
  proposalDrafts: ProposalDraftMap;
  editedCount: number;
  dismissedCount: number;
  onTextDraft: (field: "title" | "artist" | "genre_field", value: string) => void;
  onEnergyDraft: (level: number) => void;
  onPrepColourDraft: (colourId: number | null) => void;
  onDecideProposal: (key: ProposalKey, action: FieldDecisionAction) => void;
  onDecideProposalKey: (verb: "accept" | "reject", bound: BoundProposal) => void;
  onResolveNewer: (key: ProposalKey, useNewer: boolean) => void;
  onSaveProposals: () => void;
  onRejectAllProposals: () => void;
  inSuggestionsQueue?: boolean;
  canShowFirstBeat?: boolean;
  onShowFirstBeat?: ((track: string, timeMs: number) => void) | undefined;
}

export function IntakeTrackPanel(props: IntakeTrackPanelProps) {
  const {
    track,
    genre,
    energy,
    prepColour,
    colours,
    coloursFailed,
    onRetryColours,
    busy,
    failure,
    note,
    keys,
    platform,
    proposals,
    proposalDrafts,
    editedCount,
    dismissedCount,
    inSuggestionsQueue = false,
  } = props;
  const t = useTranslation();
  const protectLibrary = props.protectLibrary ?? false;
  const hasProposals = proposals.all.length > 0;

  // Hand-set pending Energy (when there is NO Energy proposal).
  const [pendingEnergy, setPendingEnergy] = useState<number | null>(null);
  useEffect(() => { setPendingEnergy(null); }, [energy, track.id]);

  const energyProposal = proposals.energy;
  const energyDraft = proposalDrafts.get("energy");
  const proposedEnergy = energyProposal ? proposedEnergyValue(energyProposal) : null;
  const shownEnergy = energyProposal
    ? energyDraft?.status === "dismissed"
      ? energy
      : energyDraft
        ? Number(energyDraft.value)
        : proposedEnergy!
    : (pendingEnergy ?? energy);
  const energyIsProposed = energyProposal !== null && energyDraft === undefined;

  const pickEnergy = (level: number) => {
    const to = level === shownEnergy ? 0 : level;
    if (energyProposal) {
      props.onEnergyDraft(to);
      return;
    }
    setPendingEnergy(to);
    void props.onEnergy(to).then((written) => { if (!written) setPendingEnergy(null); });
  };

  // Prep colour (pre-filled when proposed, else immediate write).
  const prepProposal = proposals.prep_colour;
  const prepDraft = proposalDrafts.get("prep_colour");
  const proposedColourId = prepProposal ? proposedPrepColourId(prepProposal) : null;
  const shownPrepColourId = prepProposal
    ? prepDraft?.status === "dismissed"
      ? (prepColour?.id ?? null)
      : prepDraft
        ? (prepDraft.value === null ? null : Number(prepDraft.value))
        : proposedColourId
    : (prepColour?.id ?? null);
  const prepIsProposed = prepProposal !== null && prepDraft === undefined;

  const pickPrepColour = (colour: PrepColour) => {
    const on = shownPrepColourId === colour.id;
    if (prepProposal) {
      props.onPrepColourDraft(on ? null : colour.id);
      return;
    }
    props.onPrepColour(on ? null : colour);
  };

  const clean = colours?.clean ?? null;

  // Guarded Y (accept) and N (reject) on any focused proposal in the panel.
  const proposalKeys = useProposalKeys({
    proposals: proposals.all,
    busy,
    protectedLibrary: protectLibrary,
    onDecide: props.onDecideProposalKey,
  });

  const key = (chord: KeyChord) => (chord.key === "" ? null : <kbd className={styles.key}>{describeChord(chord, platform)}</kbd>);

  const proposalSummaryParts: string[] = [];
  if (hasProposals) {
    proposalSummaryParts.push(`${proposals.all.length} ${proposals.all.length === 1 ? t("proposal") : t("proposals")}`);
    if (editedCount > 0) proposalSummaryParts.push(`${editedCount} ${t("edited")}`);
    if (dismissedCount > 0) proposalSummaryParts.push(`${dismissedCount} ${t("dismissed")}`);
  }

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
          <ProposalTextField
            key={`title:${track.id}`}
            proposalKey="title"
            label={t("Title")}
            savedValue={track.title}
            bound={proposals.title}
            draft={proposalDrafts.get("title")}
            busy={busy}
            protectLibrary={protectLibrary}
            onCommit={props.onTitle}
            onSaveThenMark={props.onSaveThenMark}
            onDraft={(value) => props.onTextDraft("title", value)}
            onAction={props.onDecideProposal}
            onResolveNewer={props.onResolveNewer}
            onCtrlEnterProposed={inSuggestionsQueue ? props.onSaveProposals : props.onMarkClean}
          />
          <div className={styles.fieldPair}>
            <ProposalTextField
              key={`artist:${track.id}`}
              proposalKey="artist"
              label={t("Artist")}
              savedValue={track.artist}
              bound={proposals.artist}
              draft={proposalDrafts.get("artist")}
              busy={busy}
              protectLibrary={protectLibrary}
              onCommit={props.onArtist}
              onSaveThenMark={props.onSaveThenMark}
              onDraft={(value) => props.onTextDraft("artist", value)}
              onAction={props.onDecideProposal}
              onResolveNewer={props.onResolveNewer}
              onCtrlEnterProposed={inSuggestionsQueue ? props.onSaveProposals : props.onMarkClean}
            />
            <ProposalTextField
              key={`genre:${track.id}`}
              proposalKey="genre_field"
              label={t("Genre")}
              savedValue={genre}
              bound={proposals.genre_field}
              draft={proposalDrafts.get("genre_field")}
              busy={busy}
              protectLibrary={protectLibrary}
              onCommit={props.onGenre}
              onSaveThenMark={props.onSaveThenMark}
              onDraft={(value) => props.onTextDraft("genre_field", value)}
              onAction={props.onDecideProposal}
              onResolveNewer={props.onResolveNewer}
              onCtrlEnterProposed={inSuggestionsQueue ? props.onSaveProposals : props.onMarkClean}
            />
          </div>
        </div>
        {proposalKeys.refused !== null ? (
          <p className={styles.note} data-testid="intake-suggestion-key-refused" role="status">{t(proposalKeys.refused)}</p>
        ) : null}

        <div className={styles.pickers}>
          <div className={styles.picker}>
            <span className={styles.label} id="intake-energy-label">{t("Energy")}</span>
            <div className={styles.energy} role="radiogroup" aria-labelledby="intake-energy-label">
              {[1, 2, 3, 4, 5].map((level) => {
                const checked = shownEnergy === level;
                const isProposedHere = checked && energyIsProposed;
                const isSavedHere = energyProposal !== null && energy === level && !checked;
                return (
                  <button
                    key={level}
                    type="button"
                    role="radio"
                    aria-checked={checked}
                    aria-label={`${t("Energy")} ${level}`}
                    title={`${t("Energy")} ${level} (Shift+${level})${isProposedHere ? ` — ${t("proposed")}` : isSavedHere ? ` — ${t("currently saved")}` : ""}`}
                    data-level={level}
                    data-proposed={isProposedHere ? "true" : undefined}
                    data-saved={isSavedHere ? "true" : undefined}
                    data-suggestion={isProposedHere && energyProposal ? energyProposal.fact.fact : undefined}
                    data-proposal-token={isProposedHere && energyProposal ? energyProposal.token : undefined}
                    className={styles.level}
                    onClick={() => pickEnergy(level)}
                  >
                    {level}
                  </button>
                );
              })}
            </div>
            {energyProposal ? (
              <ProposalMeta
                compact
                proposalKey="energy"
                fieldLabel={t("Energy")}
                bound={energyProposal}
                draft={energyDraft}
                savedText={energy > 0 ? `${t("Energy")} ${energy}` : t("not set")}
                busy={busy}
                protectLibrary={protectLibrary}
                onAction={props.onDecideProposal}
                onResolveNewer={props.onResolveNewer}
              />
            ) : null}
          </div>

          <div className={styles.picker}>
            <span className={styles.label} id="intake-prep-label">{t("Prep colour")}</span>
            {colours ? (
              <div className={styles.prep} role="radiogroup" aria-labelledby="intake-prep-label">
                {colours.labels.map((colour) => {
                  const on = shownPrepColourId === colour.id;
                  const isProposedHere = on && prepIsProposed;
                  const isSavedHere = prepProposal !== null && prepColour?.id === colour.id && !on;
                  return (
                    <button
                      key={colour.id}
                      type="button"
                      role="radio"
                      aria-checked={on}
                      aria-label={colour.label}
                      title={`${colour.label === colour.colour ? colour.colour : `${colour.label} (${colour.colour})`}${isProposedHere ? ` — ${t("proposed")}` : isSavedHere ? ` — ${t("currently saved")}` : ""}`}
                      data-proposed={isProposedHere ? "true" : undefined}
                      data-saved={isSavedHere ? "true" : undefined}
                      data-suggestion={isProposedHere && prepProposal ? prepProposal.fact.fact : undefined}
                      data-proposal-token={isProposedHere && prepProposal ? prepProposal.token : undefined}
                      className={styles.chip}
                      disabled={busy}
                      onClick={() => pickPrepColour(colour)}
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
            {prepProposal ? (
              <ProposalMeta
                compact
                proposalKey="prep_colour"
                fieldLabel={t("Prep colour")}
                bound={prepProposal}
                draft={prepDraft}
                savedText={prepColour?.label ?? t("none")}
                busy={busy}
                protectLibrary={protectLibrary}
                onAction={props.onDecideProposal}
                onResolveNewer={props.onResolveNewer}
              />
            ) : null}
          </div>
        </div>

        {proposals.first_beat ? (
          <FirstBeatProposalSection
            bound={proposals.first_beat}
            draft={proposalDrafts.get("first_beat")}
            canShow={props.canShowFirstBeat ?? false}
            onShow={props.onShowFirstBeat}
            busy={busy}
            protectLibrary={protectLibrary}
            onAction={props.onDecideProposal}
            onResolveNewer={props.onResolveNewer}
          />
        ) : null}

        {props.tags}

        {props.suggestionsUnavailable !== null ? (
          <p className={styles.hint} data-testid="intake-suggestions-unavailable">{t("Proposed titles, artists and tags could not be read")}: {props.suggestionsUnavailable}</p>
        ) : null}
        {failure !== null ? <p className={styles.failed} data-testid="intake-edit-failed" role="alert">{failure}</p> : null}
        {note !== null ? <p className={styles.note} data-testid="intake-note" role="status">{note}</p> : null}
      </div>

      <footer className={styles.footer}>
        {(!inSuggestionsQueue && (!colours?.clean || !colours?.problem)) ? <IntakeColourSettings /> : null}
        {hasProposals && protectLibrary ? (
          <p className={styles.protectedNote} data-testid="intake-protected-note">
            {t("Library Protection is on: saving and accepting are disabled until you turn it off. Rejecting writes only the Sidecar.")}
          </p>
        ) : null}
        <div className={styles.actions} data-testid="intake-actions">
          {inSuggestionsQueue ? (
            <>
              <button
                type="button"
                className={styles.markClean}
                data-testid="intake-save-proposals"
                disabled={busy || protectLibrary || !hasProposals}
                title={protectLibrary ? t("Library Protection is on — saving is disabled") : t("Save proposals and edits for this track, then open the next track")}
                onClick={props.onSaveProposals}
              >
                {t("Save and next")}
              </button>
              {key(keys.markClean)}
              <span className={styles.open} data-testid="intake-proposal-summary">
                {proposalSummaryParts.join(" · ")}
              </span>
              <span className={styles.secondary}>
                <button
                  type="button"
                  className={styles.small}
                  data-testid="intake-reject-all"
                  disabled={busy || !hasProposals}
                  onClick={props.onRejectAllProposals}
                >
                  {t("Reject all")}
                </button>
                {key(keys.skip)}
                <button type="button" className={styles.small} disabled={busy} onClick={props.onSkip}>{t("Skip")}</button>
              </span>
            </>
          ) : (
            <>
              <button
                type="button"
                className={styles.markClean}
                data-choose={clean === null || undefined}
                disabled={busy || !colours || (hasProposals && protectLibrary)}
                title={
                  hasProposals && protectLibrary
                    ? t("Library Protection is on — saving is disabled")
                    : clean === null
                      ? t("Choose a Done colour below to mark this track done.")
                      : `${clean.label} (${clean.colour})`
                }
                onClick={props.onMarkClean}
              >
                {t("Mark done and next")}
              </button>
              {key(keys.markClean)}
              {hasProposals ? (
                <button
                  type="button"
                  className={styles.small}
                  data-testid="intake-save-proposals"
                  disabled={busy || protectLibrary}
                  title={protectLibrary ? t("Library Protection is on — saving is disabled") : t("Save proposals and edits without changing Prep colour")}
                  onClick={props.onSaveProposals}
                >
                  {t("Save")}
                </button>
              ) : null}
              <span className={styles.open} data-testid="intake-panel-needs" title={`${needsLine(track, true)}. ${t(INTAKE_RULE)}`}>
                {needsLine(track, true)}
              </span>

              <span className={styles.secondary}>
                {key(keys.markProblem)}
                <button type="button" className={styles.small} disabled={busy || !colours} onClick={props.onMarkProblem}>
                  {t("Mark Problem")}
                </button>
                {key(keys.skip)}
                <button type="button" className={styles.small} disabled={busy} onClick={props.onSkip}>{t("Skip")}</button>
              </span>
            </>
          )}
        </div>
      </footer>
    </section>
  );
}

/**
 * A text field (Title, Artist, Genre) supporting BOTH:
 * - normal in-place editing (saves on Enter/blur/unmount) when no proposal waits;
 * - pre-filled proposal editing (staged until field Save/Accept or track Save)
 *   when a proposal waits, with `ProposalMeta` beside it;
 * - live-arrival protection: if a proposal arrives while the DJ has typed a
 *   hand draft, never overwrite their text — show `NewerHandArrival` instead.
 */
function ProposalTextField({
  proposalKey,
  label,
  savedValue,
  bound,
  draft,
  busy,
  protectLibrary,
  onCommit,
  onSaveThenMark,
  onDraft,
  onAction,
  onResolveNewer,
  onCtrlEnterProposed,
}: {
  proposalKey: "title" | "artist" | "genre_field";
  label: string;
  savedValue: string;
  bound: BoundProposal | null;
  draft: ProposalDraft | undefined;
  busy: boolean;
  protectLibrary: boolean;
  onCommit: (value: string) => Promise<boolean>;
  onSaveThenMark: (save: () => Promise<boolean>) => void;
  onDraft: (value: string) => void;
  onAction: (key: ProposalKey, action: FieldDecisionAction) => void;
  onResolveNewer: (key: ProposalKey, useNewer: boolean) => void;
  onCtrlEnterProposed: () => void;
}) {
  const t = useTranslation();
  // Hand-typed draft when there was no proposal (kept safe if a proposal arrives mid-edit).
  const [handDraft, setHandDraft] = useState<string | null>(null);
  const [saved, setSaved] = useState(savedValue);
  const [saving, setSaving] = useState(false);
  const latest = useRef({ handDraft, saved, commit: onCommit, hasBound: bound !== null });
  latest.current = { ...latest.current, handDraft, commit: onCommit, hasBound: bound !== null };
  const inFlight = useRef<Promise<boolean> | null>(null);

  useEffect(() => {
    latest.current.saved = savedValue;
    setSaved(savedValue);
  }, [savedValue]);

  const saveHand = async (): Promise<boolean> => {
    if (inFlight.current) await inFlight.current;
    const typed = latest.current.handDraft;
    if (typed === null || typed === latest.current.saved) {
      if (typed !== null) { latest.current.handDraft = null; setHandDraft(null); }
      return true;
    }
    const writing = (async () => {
      setSaving(true);
      const written = await latest.current.commit(typed);
      if (written) {
        latest.current.saved = typed;
        setSaved(typed);
      }
      if (latest.current.handDraft === typed) {
        latest.current.handDraft = null;
        setHandDraft(null);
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

  // Unmounted with an unsaved hand change (no proposal mode): save for this track.
  useEffect(() => () => {
    const left = latest.current;
    if (!left.hasBound && left.handDraft !== null && left.handDraft !== left.saved) {
      void left.commit(left.handDraft);
    }
  }, []);

  const id = `intake-field-${label}`;

  // Case 1: A proposal arrived while the DJ was typing a hand draft — never overwrite their text!
  if (bound !== null && handDraft !== null) {
    const takeProposal = () => {
      latest.current.handDraft = null;
      setHandDraft(null);
    };
    const keepTyping = () => {
      const text = handDraft;
      latest.current.handDraft = null;
      setHandDraft(null);
      onDraft(text);
    };
    return (
      <div className={styles.fieldWithProposals}>
        <label className={styles.field} htmlFor={id}>
          <span className={styles.label}>{label}</span>
          <input
            id={id}
            className={styles.input}
            type="text"
            spellCheck={false}
            value={handDraft}
            data-edited="true"
            onChange={(event) => {
              latest.current.handDraft = event.target.value;
              setHandDraft(event.target.value);
            }}
            onKeyDown={(event) => {
              event.stopPropagation();
              if (event.key === "Escape") { event.preventDefault(); takeProposal(); }
            }}
          />
        </label>
        <div className={styles.fieldMeta}>
          <NewerHandArrival proposalKey={proposalKey} bound={bound} onUseProposal={takeProposal} onKeepTyping={keepTyping} />
        </div>
      </div>
    );
  }

  // Case 2: Pre-filled proposal mode.
  if (bound !== null) {
    const proposed = proposedTextValue(bound);
    const status = draft?.status ?? "proposed";
    const shownText = status === "dismissed" ? saved : draft ? (typeof draft.value === "string" ? draft.value : "") : proposed;
    const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
      event.stopPropagation();
      if (event.key === "Enter") {
        event.preventDefault();
        if (event.repeat) return;
        if (event.ctrlKey || event.metaKey) {
          if (!protectLibrary && !busy) onCtrlEnterProposed();
        } else if (status === "edited" && !protectLibrary && !busy) {
          onAction(proposalKey, "save");
        }
      } else if (event.key === "Escape") {
        event.preventDefault();
        onAction(proposalKey, "reset");
      }
    };
    return (
      <div className={styles.fieldWithProposals}>
        <label className={styles.field} htmlFor={id}>
          <span className={styles.label}>{label}</span>
          <input
            id={id}
            className={styles.input}
            type="text"
            spellCheck={false}
            value={shownText}
            data-proposed={status === "proposed" ? "true" : undefined}
            data-edited={status === "edited" ? "true" : undefined}
            onChange={(event) => onDraft(event.target.value)}
            onKeyDown={onKeyDown}
          />
        </label>
        <div className={styles.fieldMeta}>
          <ProposalMeta
            proposalKey={proposalKey}
            fieldLabel={label}
            bound={bound}
            draft={draft}
            savedText={saved.trim() !== "" ? `“${saved}”` : t("empty")}
            busy={busy}
            protectLibrary={protectLibrary}
            onAction={onAction}
            onResolveNewer={onResolveNewer}
          />
        </div>
      </div>
    );
  }

  // Case 3: Plain hand-edited field (no proposal waiting).
  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    event.stopPropagation();
    if (event.key === "Enter") {
      event.preventDefault();
      if (event.repeat) return;
      if (event.ctrlKey || event.metaKey) onSaveThenMark(saveHand);
      else void saveHand();
    } else if (event.key === "Escape") {
      event.preventDefault();
      latest.current.handDraft = null;
      setHandDraft(null);
    }
  };
  return (
    <div className={styles.fieldWithProposals}>
      <label className={styles.field} htmlFor={id}>
        <span className={styles.label}>{label}</span>
        <input
          id={id}
          className={styles.input}
          type="text"
          spellCheck={false}
          value={handDraft ?? saved}
          data-pending={saving ? "" : undefined}
          onChange={(event) => {
            latest.current.handDraft = event.target.value;
            setHandDraft(event.target.value);
          }}
          onBlur={() => { void saveHand(); }}
          onKeyDown={onKeyDown}
        />
      </label>
    </div>
  );
}
