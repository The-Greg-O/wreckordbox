/**
 * A first-beat proposal shown on the Wave before the DJ decides.
 *
 * Review can ask the player to draw one track's grid and memory cues as they
 * would be after accepting a `first_beat` proposal: the bar lines moved so the
 * proposed beat is beat 1, and a memory cue on it. Nothing is saved; the
 * player only draws it. One proposal at a time, for one track.
 */
import { useSyncExternalStore } from "react";

import type { Cue } from "@/ipc/types";
import type { BeatGrid } from "@/lib/player";

export interface ProposedGrid {
  /** The waiting Fact this is, so the same button can turn it off. */
  fact: number;
  track: string;
  /** The beat that would become beat 1 of a bar, and carry the memory cue. */
  timeMs: number;
  /** Whether accepting would add a memory cue there. */
  addsCue: boolean;
}

let shown: ProposedGrid | null = null;
const listeners = new Set<() => void>();
const subscribe = (listener: () => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; };

export function showProposedGrid(next: ProposedGrid | null): void {
  if (shown === next) return;
  shown = next;
  listeners.forEach((listener) => listener());
}

/** Turns the preview off if it is this Fact's. */
export function hideProposedGrid(fact: number): void {
  if (shown?.fact === fact) showProposedGrid(null);
}

/** The preview now shown, whichever track it is for. */
export function useProposedGrid(): ProposedGrid | null {
  return useSyncExternalStore(subscribe, () => shown, () => null);
}

/**
 * `grid` as accepting would leave it: slid so the beat nearest `timeMs` sits
 * on `timeMs` (no move when it is already there), and its bars renumbered so
 * that beat is beat 1. Beats slid before the start of the track are dropped.
 */
export function gridWithBarAt(grid: BeatGrid, timeMs: number): BeatGrid {
  const count = grid.times.length;
  if (count === 0) return grid;
  let nearest = 0;
  for (let i = 1; i < count; i++) {
    if (Math.abs((grid.times[i] ?? 0) - timeMs) < Math.abs((grid.times[nearest] ?? 0) - timeMs)) nearest = i;
  }
  const slide = timeMs - (grid.times[nearest] ?? 0);
  const numbers = new Uint8Array(count);
  for (let i = 0; i < count; i++) numbers[i] = ((((i - nearest) % 4) + 4) % 4) + 1;
  if (slide === 0) return { times: grid.times, numbers, tempos: grid.tempos };
  let first = 0;
  while (first < count && (grid.times[first] ?? 0) + slide < 0) first++;
  return {
    times: grid.times.slice(first).map((time) => time + slide),
    numbers: numbers.slice(first),
    tempos: grid.tempos.slice(first),
  };
}

export const PROPOSED_CUE_ID = "proposed-entry-cue";

/** A memory cue this close to the proposed beat is the same cue (as the accept rule has it). */
const SAME_CUE_MS = 20;

/** The memory cues that sit before the proposed entry point: an accept removes them. */
export function earlierMemoryCues(cues: readonly Cue[], timeMs: number): Cue[] {
  return cues.filter((cue) => cue.memory && cue.positionMs < timeMs - SAME_CUE_MS);
}

/**
 * The cues to draw while a proposal is shown: the proposed memory cue added
 * when accepting would add one, and the memory cues before it left out, so the
 * entry point reads alone, as accepting would leave it (accepting removes the
 * memory cues before the entry point).
 */
export function cuesWithProposed(cues: readonly Cue[], timeMs: number, addsCue: boolean): Cue[] {
  const kept = cues.filter((cue) => !(cue.memory && cue.positionMs < timeMs - SAME_CUE_MS));
  return addsCue
    ? [...kept, { id: PROPOSED_CUE_ID, positionMs: timeMs, outMs: 0, letter: "", memory: true, colour: null }]
    : kept;
}
