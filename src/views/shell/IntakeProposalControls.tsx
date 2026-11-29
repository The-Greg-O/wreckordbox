/**
 * Compact proposal UI controls for the Intake view:
 * - `IntakeQueueSwitcher`: switches between the present queue (Intake / Problems)
 *   and the Suggestions queue (tracks with waiting proposals, with count).
 * - `ProposalMeta`: provenance, confidence, current saved value, agent reason,
 *   per-field Accept/Reject/Save/Reset buttons, and live-arrival notice.
 * - `FirstBeatProposalSection`: reuses `reviewFirstBeat.tsx`'s wording and
 *   "Show proposed" Wave switch through `src/lib/proposedGrid.ts`.
 * - `useProposalKeys`: guarded Y (accept) and N (reject) keys on any focused
 *   proposal control inside Intake, keeping Review's safety guards.
 */
import { useCallback, useEffect, useRef, useState, type FocusEvent, type KeyboardEvent } from "react";

import { useTranslation } from "@/i18n";
import type { BoundProposal, ProposalDraft, ProposalKey } from "@/lib/intakeProposals";
import { isLow, sourceText, valueText } from "@/lib/reviewQueue";
import { isTyping } from "@/lib/shortcuts";
import { modalOwnsInput } from "@/views/palette/CommandPaletteHost";
import { firstBeatLineNodes } from "./reviewFirstBeat";
import styles from "./IntakeProposalControls.module.css";

export type IntakeQueueMode = "queue" | "suggestions";

export interface IntakeQueueSwitcherProps {
  mode: IntakeQueueMode;
  onMode: (mode: IntakeQueueMode) => void;
  /** The present queue's title ("Intake" or "Problems"). */
  queueLabel: string;
  queueCount: number | null;
  suggestionsCount: number | null;
}

export function IntakeQueueSwitcher({ mode, onMode, queueLabel, queueCount, suggestionsCount }: IntakeQueueSwitcherProps) {
  const t = useTranslation();
  return (
    <div className={styles.switcher} role="group" aria-label={t("Intake queues")} data-testid="intake-queue-switcher">
      <button
        type="button"
        className={styles.switchBtn}
        aria-pressed={mode === "queue"}
        data-testid="intake-switch-queue"
        onClick={() => onMode("queue")}
      >
        <span>{queueLabel}</span>
        {queueCount !== null ? <span className={styles.switchCount} data-testid="intake-switch-queue-count">{queueCount}</span> : null}
      </button>
      <button
        type="button"
        className={styles.switchBtn}
        aria-pressed={mode === "suggestions"}
        data-testid="intake-switch-suggestions"
        onClick={() => onMode("suggestions")}
      >
        <span>{t("Suggestions")}</span>
        {suggestionsCount !== null ? <span className={styles.switchCount} data-testid="intake-switch-suggestions-count">{suggestionsCount}</span> : null}
      </button>
    </div>
  );
}

export type FieldDecisionAction = "accept" | "reject" | "save" | "reset";

export interface ProposalMetaProps {
  proposalKey: ProposalKey;
  /** Human label for aria-labels ("Title", "Energy", "Situation"). */
  fieldLabel: string;
  bound: BoundProposal;
  draft: ProposalDraft | undefined;
  /** Readable text for what the Library currently holds ("not set", "Old Title", "Energy 2"). */
  savedText: string;
  busy: boolean;
  protectLibrary: boolean;
  compact?: boolean | undefined;
  onAction: (key: ProposalKey, action: FieldDecisionAction) => void;
  onResolveNewer?: ((key: ProposalKey, useNewer: boolean) => void) | undefined;
}

export function ProposalMeta({
  proposalKey,
  fieldLabel,
  bound,
  draft,
  savedText,
  busy,
  protectLibrary,
  compact = false,
  onAction,
  onResolveNewer,
}: ProposalMetaProps) {
  const t = useTranslation();
  const status = draft?.status ?? "proposed";
  const { fact, token } = bound;
  const low = isLow(fact.confidence);
  const who = sourceText(fact.source);
  const conf = fact.confidence.toFixed(2);
  const reason = fact.factReason?.trim() || "";
  const newer = draft?.newerArrival;

  return (
    <div
      className={`${styles.meta}${compact ? ` ${styles.metaCompact}` : ""}`}
      data-testid={`intake-proposal-meta-${proposalKey}`}
      data-proposal-key={proposalKey}
      data-suggestion={fact.fact}
      data-proposal-token={token}
      data-status={status}
      data-low={low ? "true" : undefined}
      tabIndex={0}
      role="group"
      aria-label={`${fieldLabel} ${status === "proposed" ? t("proposed") : status === "edited" ? t("edited") : t("dismissed")} ${t("by")} ${who} (${conf}), ${t("currently")} ${savedText}`}
    >
      <span className={styles.badge}>
        {status === "proposed" ? t("proposed") : status === "edited" ? t("edited") : t("dismissed")}
      </span>
      <span className={styles.source}>{who} · {conf}</span>
      {low ? <span className={styles.lowTag}>{t("low")}</span> : null}
      <span className={styles.saved} data-part="saved" title={`${t("Currently saved")}: ${savedText}`}>
        {t("now")}: {savedText}
      </span>

      <span className={styles.controls}>
        {status === "proposed" ? (
          <>
            <button
              type="button"
              className={`${styles.btn} ${styles.btnAccept}`}
              disabled={busy || protectLibrary}
              aria-label={`${t("Accept proposed")} ${fieldLabel}`}
              title={protectLibrary ? t("Library Protection is on") : `${t("Accept")} (Y)`}
              onClick={() => onAction(proposalKey, "accept")}
            >
              ✓
            </button>
            <button
              type="button"
              className={`${styles.btn} ${styles.btnReject}`}
              disabled={busy}
              aria-label={`${t("Reject proposed")} ${fieldLabel}`}
              title={`${t("Reject")} (N)`}
              onClick={() => onAction(proposalKey, "reject")}
            >
              ✕
            </button>
          </>
        ) : status === "edited" ? (
          <>
            <button
              type="button"
              className={`${styles.btn} ${styles.btnAccept}`}
              disabled={busy || protectLibrary}
              aria-label={`${t("Save edited")} ${fieldLabel}`}
              title={protectLibrary ? t("Library Protection is on") : t("Reject proposal and save your edit")}
              onClick={() => onAction(proposalKey, "save")}
            >
              ✓ {t("Save")}
            </button>
            <button
              type="button"
              className={styles.btn}
              disabled={busy}
              aria-label={`${t("Reset")} ${fieldLabel} ${t("to proposed")}`}
              title={t("Reset to proposed value")}
              onClick={() => onAction(proposalKey, "reset")}
            >
              ↺
            </button>
            <button
              type="button"
              className={`${styles.btn} ${styles.btnReject}`}
              disabled={busy}
              aria-label={`${t("Reject proposed")} ${fieldLabel}`}
              title={`${t("Keep saved value and reject proposal")} (N)`}
              onClick={() => onAction(proposalKey, "reject")}
            >
              ✕
            </button>
          </>
        ) : (
          <>
            <button
              type="button"
              className={`${styles.btn} ${styles.btnReject}`}
              disabled={busy}
              aria-label={`${t("Reject proposed")} ${fieldLabel}`}
              title={`${t("Reject proposal")} (N)`}
              onClick={() => onAction(proposalKey, "reject")}
            >
              ✕ {t("Reject")}
            </button>
            <button
              type="button"
              className={styles.btn}
              disabled={busy}
              aria-label={`${t("Restore proposed")} ${fieldLabel}`}
              title={t("Restore proposed value")}
              onClick={() => onAction(proposalKey, "reset")}
            >
              ↺
            </button>
          </>
        )}
      </span>

      {reason !== "" ? <p className={styles.reason} data-part="reason">{reason}</p> : null}

      {newer && onResolveNewer ? (
        <div className={styles.newer} role="status" data-testid={`intake-proposal-newer-${proposalKey}`}>
          <span>
            {t("Newer proposal arrived")}: {valueText(newer.fact.field, newer.fact.after)} ({sourceText(newer.fact.source)} · {newer.fact.confidence.toFixed(2)})
          </span>
          <button type="button" className={styles.btn} onClick={() => onResolveNewer(proposalKey, true)}>
            {t("Use newer")}
          </button>
          <button type="button" className={styles.btn} onClick={() => onResolveNewer(proposalKey, false)}>
            {t("Keep mine")}
          </button>
        </div>
      ) : null}
    </div>
  );
}

/** Shown when a proposal arrives for a text field the DJ was already typing by hand. */
export function NewerHandArrival({
  proposalKey,
  bound,
  onUseProposal,
  onKeepTyping,
}: {
  proposalKey: ProposalKey;
  bound: BoundProposal;
  onUseProposal: () => void;
  onKeepTyping: () => void;
}) {
  const t = useTranslation();
  return (
    <div className={styles.newer} role="status" data-testid={`intake-proposal-newer-${proposalKey}`}>
      <span>
        {t("Newer proposal arrived")}: {valueText(bound.fact.field, bound.fact.after)} ({sourceText(bound.fact.source)} · {bound.fact.confidence.toFixed(2)})
      </span>
      <button type="button" className={styles.btn} onClick={onUseProposal}>{t("Use newer")}</button>
      <button type="button" className={styles.btn} onClick={onKeepTyping}>{t("Keep mine")}</button>
    </div>
  );
}

export interface FirstBeatProposalSectionProps {
  bound: BoundProposal;
  draft: ProposalDraft | undefined;
  canShow: boolean;
  onShow?: ((track: string, timeMs: number) => void) | undefined;
  busy: boolean;
  protectLibrary: boolean;
  onAction: (key: ProposalKey, action: FieldDecisionAction) => void;
  onResolveNewer?: ((key: ProposalKey, useNewer: boolean) => void) | undefined;
}

export function FirstBeatProposalSection({
  bound,
  draft,
  canShow,
  onShow,
  busy,
  protectLibrary,
  onAction,
  onResolveNewer,
}: FirstBeatProposalSectionProps) {
  const t = useTranslation();
  const nodes = firstBeatLineNodes(bound.fact, {
    canShow,
    onShow,
    styles: {
      firstBeat: styles.firstBeatLine ?? "",
      flags: styles.firstBeatFlags ?? "",
      button: styles.waveBtn ?? "",
    },
  });
  const savedText = typeof nodes.before === "string" ? nodes.before : "—";
  const status = draft?.status ?? "proposed";

  return (
    <div className={styles.firstBeatBox} data-testid="intake-first-beat-proposal" data-status={status}>
      <div className={styles.firstBeatHead}>
        <span className={styles.firstBeatTitle}>{t("First beat")}</span>
        <span className={styles.firstBeatNow}>{t("now")}: {nodes.before}</span>
      </div>
      <div>{nodes.after}</div>
      <ProposalMeta
        proposalKey="first_beat"
        fieldLabel={t("First beat")}
        bound={bound}
        draft={draft}
        savedText={savedText}
        busy={busy}
        protectLibrary={protectLibrary}
        onAction={onAction}
        onResolveNewer={onResolveNewer}
      />
    </div>
  );
}

// ---------------------------------------------------------------------------
// Guarded Y / N keyboard handling on focused proposal controls in Intake
// ---------------------------------------------------------------------------

const PROPOSAL_EL = "[data-suggestion]";

interface ProposalSnapshot {
  fact: number;
  token: string;
}

export function proposalKeyVerb(event: { key: string; ctrlKey: boolean; metaKey: boolean; altKey: boolean }): "accept" | "reject" | null {
  if (event.ctrlKey || event.metaKey || event.altKey) return null;
  const k = event.key.toLowerCase();
  if (k === "y") return "accept";
  if (k === "n") return "reject";
  return null;
}

export interface ProposalKeysState {
  proposals: readonly BoundProposal[];
  busy: boolean;
  protectedLibrary: boolean;
  onDecide: (verb: "accept" | "reject", bound: BoundProposal) => void;
}

/**
 * Guarded Y (accept) and N (reject) on any focused proposal element inside Intake.
 * Follows Review's safety guards: single focused proposal, no held-key bleed,
 * no repeats, refuses if the proposal changed since focus, never from text fields,
 * and stops Y/N from reaching the deck.
 */
export function useProposalKeys(state: ProposalKeysState) {
  const [refused, setRefused] = useState<string | null>(null);
  const live = useRef(state);
  live.current = state;
  const down = useRef(new Set<string>());
  const wasDown = useRef(false);
  const atFocus = useRef<{ snap: ProposalSnapshot; held: Set<string> } | null>(null);
  const claimed = useRef(new Set<string>());

  useEffect(() => {
    const onDown = (event: globalThis.KeyboardEvent) => {
      const key = event.key.toLowerCase();
      wasDown.current = down.current.has(key);
      down.current.add(key);
      const target = event.target as Element | null;
      if (claimed.current.has(key) && !target?.closest?.(PROPOSAL_EL)) {
        event.preventDefault();
        event.stopPropagation();
      }
    };
    const onUp = (event: globalThis.KeyboardEvent) => {
      const key = event.key.toLowerCase();
      claimed.current.delete(key);
      down.current.delete(key);
      atFocus.current?.held.delete(key);
    };
    const onBlur = () => {
      claimed.current.clear();
      down.current.clear();
      atFocus.current?.held.clear();
    };
    window.addEventListener("keydown", onDown, true);
    window.addEventListener("keyup", onUp, true);
    window.addEventListener("blur", onBlur);
    return () => {
      window.removeEventListener("keydown", onDown, true);
      window.removeEventListener("keyup", onUp, true);
      window.removeEventListener("blur", onBlur);
    };
  }, []);

  const findBound = (factId: number): BoundProposal | null =>
    live.current.proposals.find((p) => p.fact.fact === factId) ?? null;

  const onFocusCapture = useCallback((event: FocusEvent<HTMLElement>) => {
    const el = (event.target as Element).closest?.<HTMLElement>(PROPOSAL_EL) ?? null;
    const factId = el ? Number(el.dataset.suggestion) : null;
    if (el && factId !== null && atFocus.current?.snap.fact === factId) return;
    const found = factId !== null ? findBound(factId) : null;
    atFocus.current = found
      ? { snap: { fact: found.fact.fact, token: found.token }, held: new Set(down.current) }
      : null;
    setRefused(null);
  }, []);

  const onKeyDown = useCallback((event: KeyboardEvent<HTMLElement>) => {
    const verb = proposalKeyVerb(event);
    if (verb === null) return;
    const target = event.target as HTMLElement;
    if (modalOwnsInput(target) || isTyping(target)) return;
    const el = target.closest?.<HTMLElement>(PROPOSAL_EL) ?? null;
    if (!el) return;
    event.preventDefault();
    event.stopPropagation();
    const key = event.key.toLowerCase();
    const keyName = verb === "accept" ? "Y" : "N";
    claimed.current.add(key);

    const focus = atFocus.current;
    if (!focus || focus.held.has(key)) {
      setRefused(`${keyName} did nothing: it was already held down when this proposal took focus. Release it and press it again.`);
      return;
    }
    if (event.repeat || wasDown.current) return;

    const current = findBound(Number(el.dataset.suggestion));
    if (!current || current.fact.fact !== focus.snap.fact) {
      setRefused(`${keyName} did nothing: this proposal is no longer waiting.`);
      return;
    }
    if (current.token !== focus.snap.token) {
      setRefused(`${keyName} did nothing: this proposal changed since it took focus. Move the focus off it and back to decide it as it is now.`);
      return;
    }
    const { busy, protectedLibrary, onDecide } = live.current;
    if (busy) {
      setRefused(`${keyName} did nothing: an edit is still being made.`);
      return;
    }
    if (verb === "accept" && protectedLibrary) {
      setRefused(`${keyName} did nothing: Library Protection is on, so nothing can be accepted.`);
      return;
    }
    setRefused(null);
    onDecide(verb, current);
  }, []);

  return { onFocusCapture, onKeyDown, refused, dismissRefused: useCallback(() => setRefused(null), []) };
}
