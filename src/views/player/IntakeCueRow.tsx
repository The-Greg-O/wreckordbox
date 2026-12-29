/**
 * The large player's control row (wbx-64): eight hot cue pads, then the
 * beat grid's nudge and tap tempo, under the detail waveform. The render is
 * `docs/design/screens/intake/intake-1280.png`: pads A to H with the cue's
 * time or "unset", then GRID ◀ 125.00 ▶ Tap. Beat jump is the strip's.
 *
 * Presentational: `Player` owns the deck and hands this its `useHotCues`
 * and `useGridEditor` results, so every edit is the deck's existing one,
 * and every one a step of the shared Undo history. Pads show letters; role
 * labels wait on the DJ's cue convention.
 *
 * Nothing acts until the loaded track's own cues (`ready`) and grid
 * (`grid.ready`) are read: until then the controls are off and say so, so a
 * press can never reach the previous track's cue. A slot whose write is on
 * its way says so and takes no second press.
 *
 * Keys. No new key is bound to the deck: every control here is a button
 * that owns its activation (the large player carries `data-own-activation`),
 * so Space and Enter press it and never reach the deck. A held key does not
 * repeat a pad, its ✕ or Tap (a repeated key down is dropped). The nudge
 * buttons are meant to repeat: a key moves the grid 1 ms a press and a
 * repeat, a pointer 1 ms a press and, held, 10 ms every 0.1 s after a
 * second; either way one hold is one Undo step. The palette has them all.
 */
import { memo, useState } from "react";

import type { Cue } from "@/ipc/types";
import { formatBpm } from "@/lib/format";
import { HELD_SHIFT_MS, SHIFT_MS } from "@/lib/gridEdit";
import type { GridOff } from "@/lib/gridOffReason";
import { HOLD_DELAY_MS, HOLD_REPEAT_MS, type HoldHandlers } from "./useHoldRepeat";
import { deckWrites, type TrackWriteFailure } from "@/lib/trackWrites";
import { padTime } from "./cueRowShared";
import styles from "./IntakeCueRow.module.css";

export { padTime, useTrackWriteFailures } from "./cueRowShared";

export const INTAKE_PADS = ["A", "B", "C", "D", "E", "F", "G", "H"] as const;

/** The checked button's two labels; it is as wide as the wider in both states. */
const MARK_CHECKED = "Mark grid checked";
const CHECKED_UNLOCK = "✓ Checked · Unlock";

/** What one press of a nudge moves, as its tooltip says. */
export const NUDGE_TITLE = (way: "earlier" | "later") =>
  `Shift the grid ${SHIFT_MS} ms ${way} a click or key press. Held: a key repeats ${SHIFT_MS} ms; `
  + `the pointer moves ${HELD_SHIFT_MS} ms every ${HOLD_REPEAT_MS / 1000} s after ${HOLD_DELAY_MS / 1000} s. One hold is one Undo.`;

export interface IntakeCueRowProps {
  /** Library already shows its named cue chips; keep just the shared grid tools. */
  gridOnly?: boolean;
  /** The loaded track's cues are read: until then no pad acts. */
  ready: boolean;
  /** The hot cue in a slot, or `null`. */
  at: (letter: string) => Cue | null;
  /** What is on its way for a slot, or `null`. */
  pending: (letter: string) => "set" | "clear" | "move" | null;
  /** Sets an empty pad at the playhead, calls a set one. */
  press: (letter: string) => void;
  clear: (letter: string) => void;
  /** Whether a cue can be written; `editReason` says why not. */
  canEdit: boolean;
  editReason: string | undefined;
  /** The pad's key as printed ("1"), or `null` for a pad with none: shown on the pad so nobody guesses. */
  padKey?: (letter: string) => string | null;
  /** The pad's colour, as the deck's markers draw it (`cueStyle`). */
  padStyle: (cue: Cue) => React.CSSProperties;
  grid: {
    /** The loaded track's grid is read: until then nothing here acts. */
    ready: boolean;
    bpmX100: number;
    tapping: boolean;
    canEdit: boolean;
    /**
     * Why the grid buttons are off, when they are (`gridOffReason`): said
     * in their tooltips and, unless it is `quiet`, beside them with the
     * button that lifts it.
     */
    off: GridOff | null;
    /** Does `off.action`. */
    onOffAction: () => void;
    /** rekordbox's Analysis Lock: how the Library records "the DJ checked this grid". */
    locked: boolean;
    /** Whether the lock can be changed now (a grid, and a Library that takes edits). */
    canLock: boolean;
    toggleLock: () => void;
    /** Jumps to the grid's first downbeat; `key` is its key as printed, or `null`. */
    firstBeat: { ready: boolean; run: () => void; key: string | null };
    earlier: HoldHandlers;
    later: HoldHandlers;
    /** A nudge by key: `repeat` keeps it in the hold the first press began. */
    key: (direction: -1 | 1, repeat: boolean) => void;
    tap: () => void;
    setBpm: (value: string) => void;
    double: () => void;
    halve: () => void;
  };
  /** The loaded track's cue and grid writes that failed. */
  failures: readonly TrackWriteFailure[];
}

/** A repeated key down presses nothing: the first one did. */
const noRepeat = (event: React.KeyboardEvent<HTMLButtonElement>) => {
  if (event.repeat && (event.key === "Enter" || event.key === " ")) event.preventDefault();
};

export const IntakeCueRow = memo(function IntakeCueRow({ gridOnly = false, ready, at, pending, press, clear, canEdit, editReason, padKey, padStyle, grid, failures }: IntakeCueRowProps) {
  const gridOn = grid.ready && grid.canEdit;
  const why = grid.off?.text ?? "";
  const [bpmDraft, setBpmDraft] = useState<string | null>(null);
  const bpmText = grid.ready && grid.bpmX100 > 0 ? formatBpm(grid.bpmX100) : "";
  // Enter and Space nudge on the key going down, each repeat too, as the
  // panel's Ctrl+arrow keys do; the click a key would make is not made.
  const nudgeKey = (direction: -1 | 1) => (event: React.KeyboardEvent<HTMLButtonElement>) => {
    if (event.key !== "Enter" && event.key !== " ") return;
    event.preventDefault();
    if (gridOn) grid.key(direction, event.repeat);
  };
  return (
    <div className={styles.row} data-testid="intake-cue-row" data-grid-only={gridOnly || undefined}>
      {!gridOnly ? <div className={styles.pads} role="group" aria-label="Hot cue pads" data-ready={ready || undefined}>
        {INTAKE_PADS.map((letter) => {
          const cue = ready ? at(letter) : null;
          const onItsWay = ready ? pending(letter) : null;
          const padKeyName = padKey?.(letter) ?? null;
          const keyed = padKeyName === null ? " (no key: give it one in Preferences, Keyboard)" : ` (key ${padKeyName})`;
          const title = !ready ? "Reading this track's cues"
            : onItsWay === "set" ? `Setting Hot Cue ${letter}`
              : onItsWay !== null ? `Saving Hot Cue ${letter}`
                : cue ? `Jump to Hot Cue ${letter} and play${keyed}` : editReason ?? `Set Hot Cue ${letter} at the playhead${keyed}`;
          return (
            <span key={letter} className={styles.slot}>
              <button
                type="button"
                className={styles.pad}
                data-set={cue ? "" : undefined}
                data-pending={onItsWay ?? undefined}
                style={cue ? padStyle(cue) : undefined}
                aria-label={`Hot cue ${letter}`}
                aria-busy={onItsWay !== null || undefined}
                title={title}
                disabled={!ready || onItsWay !== null || (!cue && !canEdit)}
                onKeyDown={noRepeat}
                onClick={() => press(letter)}
              >
                <b>{letter}{padKeyName !== null ? <kbd className={styles.padKey} aria-hidden="true">{padKeyName}</kbd> : null}</b>
                <span>{!ready ? "…" : onItsWay === "set" ? "setting" : cue ? padTime(cue.positionMs) : "unset"}</span>
              </button>
              {ready && cue && canEdit && cue.id !== "" && onItsWay === null ? (
                <button
                  type="button"
                  className={styles.clear}
                  aria-label={`Clear hot cue ${letter}`}
                  title={`Clear Hot Cue ${letter}`}
                  onKeyDown={noRepeat}
                  onClick={() => clear(letter)}
                >
                  ✕
                </button>
              ) : null}
            </span>
          );
        })}
      </div> : null}
      <div className={styles.grid} role="group" aria-label="Beat grid" data-ready={grid.ready || undefined}>
        <span className={styles.label} aria-hidden>Grid</span>
        <button
          type="button"
          className={styles.button}
          aria-label="Shift the grid earlier"
          title={gridOn ? NUDGE_TITLE("earlier") : why}
          disabled={!gridOn}
          {...grid.earlier}
          onKeyDown={nudgeKey(-1)}
        >
          ◀
        </button>
        <button
          type="button"
          className={`${styles.button} ${styles.groupEnd}`}
          aria-label="Shift the grid later"
          title={gridOn ? NUDGE_TITLE("later") : why}
          disabled={!gridOn}
          {...grid.later}
          onKeyDown={nudgeKey(1)}
        >
          ▶
        </button>
        <label className={styles.label}>BPM <input className={styles.bpm} data-testid="intake-grid-bpm"
          aria-label="Grid BPM" inputMode="decimal" disabled={!gridOn}
          title={gridOn ? "Edit BPM and press Enter; keeps the first beat" : why}
          data-tapping={grid.tapping || undefined} value={bpmDraft ?? bpmText}
          onChange={event => setBpmDraft(event.currentTarget.value)}
          onBlur={() => { if (bpmDraft !== null && bpmDraft !== bpmText) grid.setBpm(bpmDraft.replace(",", ".")); setBpmDraft(null); }}
          onKeyDown={event => {
            event.stopPropagation();
            if (event.key === "Enter") event.currentTarget.blur();
            if (event.key === "Escape") { event.preventDefault(); setBpmDraft(null); }
          }} /></label>
        <button type="button" className={styles.button} aria-label="Double grid BPM" disabled={!gridOn}
          title={gridOn ? "Double BPM, keeping the first beat · Undo available" : why}
          onKeyDown={noRepeat} onClick={grid.double}>×2</button>
        <button type="button" className={styles.button} aria-label="Halve grid BPM" disabled={!gridOn}
          title={gridOn ? "Halve BPM, keeping the first beat · Undo available" : why}
          onKeyDown={noRepeat} onClick={grid.halve}>÷2</button>
        <button
          type="button"
          className={styles.button}
          aria-label="Tap the tempo"
          title={gridOn ? "Tap the tempo; it is applied from the second tap, and the run is one Undo" : why}
          disabled={!gridOn}
          onKeyDown={noRepeat}
          // A tap counts when the button goes down (see the GRID panel's
          // TAP); a click with no pointer behind it (the keyboard) taps too.
          onPointerDown={(event) => { if (event.button === 0) grid.tap(); }}
          onClick={(event) => { if (event.detail === 0) grid.tap(); }}
        >
          Tap
        </button>
        <button
          type="button"
          className={styles.button}
          data-testid="grid-first-beat"
          aria-label="Jump to the first beat"
          title={grid.firstBeat.ready ? "Jump to the first downbeat of the grid" : why || "This track has no beat grid"}
          disabled={!grid.firstBeat.ready}
          onKeyDown={noRepeat}
          onClick={grid.firstBeat.run}
        >
          ⏮ First beat{grid.firstBeat.key !== null ? <kbd className={styles.key}>{grid.firstBeat.key}</kbd> : null}
        </button>
        <button
          type="button"
          className={`${styles.button} ${styles.checked}`}
          data-testid="grid-checked"
          // Sizes the button for either label, so pressing it moves nothing.
          data-other-label={grid.locked ? MARK_CHECKED : CHECKED_UNLOCK}
          aria-pressed={grid.locked}
          disabled={!grid.canLock}
          title={!grid.canLock ? why || "This track has no beat grid"
            : grid.locked ? "The grid is checked and locked (rekordbox's Analysis Lock). Click to unlock it for editing."
              : "Mark the grid as checked: locks it (rekordbox's Analysis Lock) so nothing changes it, and Intake stops asking for a grid check"}
          onKeyDown={noRepeat}
          onClick={grid.toggleLock}
        >
          {grid.locked ? CHECKED_UNLOCK : MARK_CHECKED}
        </button>
        {grid.off !== null && !grid.off.quiet ? (
          <span className={styles.off} data-testid="grid-off-reason" role="note">
            {grid.off.text}
            {grid.off.action !== null && grid.off.actionLabel !== null ? (
              <>
                {" · "}
                <button type="button" className={styles.offAction} data-testid="grid-off-action" onKeyDown={noRepeat} onClick={grid.onOffAction}>
                  {grid.off.actionLabel}
                </button>
              </>
            ) : null}
          </span>
        ) : null}
      </div>
      {failures.length > 0 ? (
        <p className={styles.failed} data-testid="intake-pads-failed" role="status">
          {failures.map((f) => (
            <span key={f.kind}>
              Not saved: {f.kind === "cues" ? "cues" : "grid"}: {f.message}{" "}
              <button type="button" className={styles.dismiss} onClick={() => deckWrites.dismiss(f.track, f.kind)}>Dismiss</button>
            </span>
          ))}
        </p>
      ) : null}
    </div>
  );
});
