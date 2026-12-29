/**
 * The mock backend's Review queue (wbx-74), answered the way the window's
 * `review_*` commands answer from the Library service (wbx-27):
 * `review_waiting` gives the waiting Facts with a token naming exactly that
 * listing and the Runs they were recorded in; an accept must carry the
 * token of the listing the view shows, and is refused `review_changed`
 * when anything listed changed since; every decision declares the DJ.
 *
 * Fixture: three Runs over the mock's first tracks. Run 41 "tagging pass"
 * (agent tagger) is still working; Run 38 "Beatport lookup" (agent web) is
 * finished and its Facts were held back below its confidence; Run 40 (tool
 * meter) proposes Prep colours. Some confidences are below 0.6.
 *
 * URL flag: `?review=empty` (nothing waiting). Library Protection is the
 * mock's own (`__turnLibraryProtection(on)` turns it as another client
 * would): the listing says so and every accept is refused
 * `library_protected`.
 *
 * Every listed row has its own token (`row_tokens`), changed when that row
 * changes; an accept names rows with their tokens and is refused
 * `review_changed`, naming the rows, when any of them changed or is gone.
 *
 * Hooks on `window`: `__reviewArrive(n)` records n more Facts in the
 * working Run (a "row arriving live"); `__reviewChange(fact, after)`
 * changes a listed Fact's proposal; `__reviewFinishRun()` ends the working
 * Run; `__reviewCalls()` lists every decision asked (command, facts,
 * token, source); `__reviewNext(code)` answers the next accept with that
 * refusal (`"review_partial"` applies the first chosen Fact only);
 * `__reviewReads()` counts reads asked (`waiting`) and answered (`done`);
 * `__stallNextReviewRead()` makes the next read never settle until
 * `__releaseStalledRead()` (then it answers the queue as it was);
 * `__stallReviewDecisions(on)` leaves every accept and reject unanswered; `__holdReviewReads()` /
 * `__releaseReviewReads()`; `__failReviewReads(on)`; `__reviewOtherReject(fact)`
 * rejects as another client would (told, no Library change).
 *
 * Proposed titles and artists (wbx-66), with `?proposals`: the first
 * Intake track has a proposed title and artist, the second a proposed
 * title (Run 41). They are Review rows like any other, and the Intake
 * queue lists exactly them (`suggestionsOf`), with their row tokens.
 * `__reviewPropose(track, field, value)` records one more live in Run 41.
 *
 * Proposed tags (wbx-45.26), with `?tagProposals` (not `?proposals`): the
 * first Intake track has a proposed Situation "Warm-up" (dimension "setting"
 * in the five-dimension schema, Run 41, confidence 0.84). The fixture's
 * first Intake track already carries Peak, so the proposal is the other
 * term. It is a Review
 * row whose field is "tag"; Intake lists it with field "setting" and the
 * term ids. `__reviewProposeTag(track, dimension, terms, label, dimensionLabel)`
 * records one more. Accepting it sets the tags through the tag panel.
 * Proposed first beat, with `?firstBeat`: the first track has a `first_beat`
 * proposal (beat 4 of bar 1 at 1.84 s -> bar 1 beat 1, shift 3, Run 41).
 * `__reviewProposeFirstBeat(track, timeMs, gridBar, gridBeat, shiftBeats, flags)`
 * records one more live. Accepting it runs the mock's downbeat grid edit.
 */
import type { EditHistoryState, RowDto } from "./types";
import type { IntakeSuggestion } from "@/lib/intakeQueue";
import {
  fromServiceListing, fromServiceRejected, outcomeOf,
  type DecisionOutcome, type RejectedFact, type ReviewListing,
} from "@/lib/reviewQueue";

export interface MockReviewSource {
  all: readonly RowDto[];
  captureUndo: () => () => Promise<EditHistoryState>;
  wait: <T>(value: T) => Promise<T>;
  ready: () => boolean;
  /** The mock's own Energy write (the edit path; Undo, `library:changed`). */
  rate: (id: string, stars: number) => Promise<unknown>;
  /** The mock's own Prep colour write. */
  colour: (id: string, colour: number) => Promise<unknown>;
  /** Whether Library Protection is on now. */
  protectedNow: () => boolean;
  /** The mock's own native text field write. */
  setText?: (id: string, field: "title" | "artist" | "genre" | "label", value: string) => Promise<unknown>;
  /** The tracks proposals go on with `?proposals`: Intake's first ones. */
  proposalTracks?: () => string[];
  /** Sets a proposed tag (wbx-45.26 and tag deltas). Late-bound: the tag panel is built after Review. */
  applyTag?: (track: string, dimension: string, terms: readonly string[], remove?: readonly string[]) => Promise<unknown>;
  /** What a track holds in a dimension now: a tag row's `before`. Late-bound too. */
  tagsNow?: (track: string, dimension: string) => { terms: string[]; label: string };
  /** What accepting a tag row does now (wbx-hpd and tag deltas): added, removed, or replacing, and whether it would change nothing. */
  tagAccept?: (
    track: string,
    dimension: string,
    terms: readonly string[],
    remove?: readonly string[],
  ) => {
    accept: "add" | "remove" | "replace";
    result: string[];
    result_label: string;
    adds: string[];
    adds_label: string;
    removes: string[];
    removes_label: string;
    unchanged: boolean;
  } | null;
  /** Applies a proposed first-beat downbeat edit through the mock's grid editor. */
  applyFirstBeat?: (track: string, timeMs: number) => Promise<{ ok: true; earlierMemoryCueMs?: number } | { ok: false; message: string }>;
}

interface Held {
  fact: number;
  track: string;
  field: "energy" | "prep_colour" | "title" | "artist" | "genre_field" | "label" | "tag" | "first_beat";
  before: unknown;
  after: unknown;
  source: { kind: string; name: string };
  confidence: number;
  reason: string;
  threshold?: number;
  fact_reason?: string;
  run: number;
}

interface Run {
  id: number;
  source: { kind: string; name: string };
  description: string;
  started_at: number;
  finished_at: number | null;
}

interface Call {
  command: string;
  facts: number[];
  rows?: { fact: number; token: string }[];
  rejection?: number | null;
  source: { kind: string };
}

const COLOURS: Record<number, { colour: string; label: string }> = {
  2: { colour: "Red", label: "Problem" },
  5: { colour: "Green", label: "Clean" },
  6: { colour: "Aqua", label: "" },
};

function readUrl(): URLSearchParams {
  return typeof location === "undefined" ? new URLSearchParams() : new URLSearchParams(location.search);
}

export function createMockReview(source: MockReviewSource) {
  const url = readUrl();
  const now = Date.now();
  const runs: Run[] = [
    { id: 38, source: { kind: "agent", name: "web" }, description: "Beatport lookup", started_at: now - 5 * 86_400_000, finished_at: now - 5 * 86_400_000 + 600_000 },
    { id: 40, source: { kind: "tool", name: "meter" }, description: "Prep colour from analysis", started_at: now - 86_400_000, finished_at: now - 86_400_000 + 60_000 },
    { id: 41, source: { kind: "agent", name: "tagger" }, description: "tagging pass", started_at: now - 3_600_000, finished_at: null },
  ];
  let waiting: Held[] = [];
  const rejected: { held: Held; entry: number }[] = [];
  let nextFact = 100;
  let nextEntry = 500;
  let version = 1;
  const calls: Call[] = [];
  const undos = new Map<number, { held: Held; undo: () => Promise<EditHistoryState> }>();
  let refuseNext: string | null = null;
  const reads = { waiting: 0, done: 0 };
  let stallNext = false;
  let stalled: (() => void) | null = null;
  let stallDecisions = false;
  /** A decision the service never answers; still logged as asked. */
  const never = <T,>(what: unknown): Promise<T> => {
    calls.push({ command: "stalled", facts: Array.isArray(what) ? what.map((w) => (typeof w === "number" ? w : (w as { fact: number }).fact)) : [], source: { kind: "dj" } });
    return new Promise<T>(() => {});
  };
  let holding = false;
  let failing = false;
  let held: (() => void)[] = [];
  const listeners = new Set<() => void>();

  const track = (i: number) => source.all[i % Math.max(1, source.all.length)]!;
  const energy = (row: RowDto) => (row.rating ? row.rating : null);
  const add = (h: Omit<Held, "fact" | "before">, beforeOverride?: unknown) => {
    const row = source.all.find((r) => r.id === h.track);
    const proposed = h.after as { dimension?: string; dimension_label?: string };
    const before = beforeOverride !== undefined ? beforeOverride
      : h.field === "energy" ? (row ? energy(row) : null)
        : h.field === "title" ? (row?.title ?? "")
          : h.field === "artist" || h.field === "label" ? (row?.[h.field] ?? "")
            : h.field === "genre_field" ? (row?.genre ?? "")
            : h.field === "tag"
              ? { dimension: proposed.dimension ?? "", terms: [] as string[], label: "", dimension_label: proposed.dimension_label ?? "" }
              : null;
    waiting.push({ ...h, fact: nextFact++, before });
  };
  /** A row's `before` as the service lists it: a tag's is what the track holds at the read. */
  const beforeOf = (h: Held): unknown => {
    if (h.field !== "tag") return h.before;
    const after = h.after as { dimension?: string };
    return { ...(h.before as object), ...(source.tagsNow?.(h.track, String(after.dimension ?? "")) ?? {}) };
  };
  /** A tag row's `after` as the service lists it: with what an accept does (wbx-hpd and tag deltas). */
  const effectOf = (h: Held) => {
    if (h.field !== "tag") return null;
    const after = h.after as { dimension?: string; terms?: string[]; proposed_add?: string[]; proposed_remove?: string[] };
    const addTerms = Array.isArray(after.proposed_remove) ? (after.proposed_add ?? []) : (after.terms ?? []);
    const removeTerms = after.proposed_remove ?? [];
    return source.tagAccept?.(h.track, String(after.dimension ?? ""), addTerms, removeTerms) ?? null;
  };
  const afterOf = (h: Held): unknown => {
    const effect = effectOf(h);
    if (effect === null) return h.after;
    const after = h.after as { proposed_remove?: string[] };
    if (Array.isArray(after.proposed_remove) && after.proposed_remove.length > 0) {
      return {
        ...(h.after as object),
        terms: effect.result,
        label: effect.result_label,
        accept: effect.accept,
        adds: effect.adds,
        adds_label: effect.adds_label,
        removes: effect.removes,
        removes_label: effect.removes_label,
      };
    }
    return { ...(h.after as object), accept: effect.accept, ...(effect.accept === "add" ? { adds: effect.adds, adds_label: effect.adds_label } : {}) };
  };
  /** A tag whose accept would change nothing (every tag set already) does not wait, as in the service. */
  const listed = () => waiting.filter((h) => effectOf(h)?.unchanged !== true);
  if (url.get("review") !== "empty") {
    // Showcase track for `pnpm dev:mock`: first analysed track at index >= 4 that
    // carries `t-peak` (seed % 4 === 0), so it sits #1 in Suggestions & Review with
    // every kind of proposal while leaving Intake's first rows clean for hand-edit tests.
    const showcase = source.all.find((r, i) => i >= 4 && i % 4 === 0 && r.analysed === 1) ?? track(4);
    const showcaseIdx = Math.max(0, source.all.indexOf(showcase));
    if (!url.has("proposals") && !url.has("reviewLong")) {
      add({
        track: showcase.id,
        field: "title",
        after: `${showcase.title} (Extended Mix)`,
        source: runs[2]!.source,
        confidence: 0.85,
        reason: "waits_for_dj",
        fact_reason: "Release metadata includes the Extended Mix subtitle",
        run: 41,
      });
    }
    if (!url.has("proposals")) {
      add({
        track: showcase.id,
        field: "artist",
        after: `${showcase.artist} & Solis`,
        source: runs[2]!.source,
        confidence: 0.73,
        reason: "waits_for_dj",
        fact_reason: "Featured vocalist credited on the label release",
        run: 41,
      });
    }
    add({
      track: showcase.id,
      field: "genre_field",
      after: showcase.genre === "Indie Dance" ? "Deep House" : "Indie Dance",
      source: runs[2]!.source,
      confidence: 0.86,
      reason: "waits_for_dj",
      fact_reason: "Original release carries a broad genre, but this remix plays as a club cut",
      run: 41,
    });
    add({
      track: showcase.id,
      field: "energy",
      after: showcase.rating === 4 ? 3 : 4,
      source: runs[2]!.source,
      confidence: 0.91,
      reason: "waits_for_dj",
      fact_reason: "Intensity 0.71 sits on the median of your Energy 4 tracks",
      run: 41,
    });
    add({
      track: showcase.id,
      field: "prep_colour",
      after: { id: 5, ...COLOURS[5] },
      source: runs[1]!.source,
      confidence: 0.82,
      reason: "waits_for_dj",
      fact_reason: "Beat grid, cues and tags are ready to mark Clean",
      run: 40,
    });
    add({
      track: showcase.id,
      field: "tag",
      after: {
        dimension: "3",
        terms: ["t-warm"],
        label: "Warm-up",
        dimension_label: "Situation",
        proposed_add: ["t-warm"],
        proposed_remove: ["t-peak"],
      },
      source: runs[2]!.source,
      confidence: 0.84,
      reason: "waits_for_dj",
      fact_reason: "Slower groove and softer kick fit Warm-up rather than Peak",
      run: 41,
    });
    add({
      track: showcase.id,
      field: "tag",
      after: {
        dimension: "2",
        terms: ["t-synth", "t-vocal"],
        label: "Synth, Vocal",
        dimension_label: "Components",
      },
      source: runs[2]!.source,
      confidence: 0.78,
      reason: "waits_for_dj",
      fact_reason: "Lead synth hook and vocal refrain carry the main break",
      run: 41,
    });
    if (!url.has("firstBeat")) {
      add(
        {
          track: showcase.id,
          field: "first_beat",
          after: {
            time_ms: 1840,
            shift_beats: 3,
            flags: [] as string[],
            grid_hash: "bg1:mock",
            candidate: "both",
            agreement: "agree",
            agreeing_landmarks: 3,
            phrase_beats: 32,
            adds_memory_cue: true,
          },
          source: runs[2]!.source,
          confidence: 0.93,
          reason: "waits_for_dj",
          fact_reason: "First phrase and 3 landmarks align on beat 4 of bar 1",
          run: 41,
        },
        { time_ms: 1840, grid_bar: 1, grid_beat: 4, grid_hash: "bg1:mock", has_memory_cue_at: false },
      );
    }
    const confidences = [0.62, 0.74, 0.83, 0.58, 0.88, 0.81, 0.44, 0.97];
    confidences.forEach((confidence, i) => {
      const target = track(showcaseIdx + 1 + i);
      add({
        track: target.id,
        field: "energy",
        after: 1 + ((i + 1) % 5),
        source: runs[2]!.source,
        confidence,
        reason: "waits_for_dj",
        run: 41,
      });
    });
    [0.65, 0.52, 0.61].forEach((confidence, i) => {
      add({ track: track(showcaseIdx + 10 + i).id, field: "energy", after: 2 + i, source: runs[0]!.source, confidence, reason: "below_confidence", threshold: 0.7, run: 38 });
    });
    [5, 2].forEach((colour, i) => {
      add({
        track: track(showcaseIdx + 14 + i).id,
        field: "prep_colour",
        after: { id: colour, ...COLOURS[colour] },
        source: runs[1]!.source,
        confidence: 0.8 + i * 0.1,
        reason: "waits_for_dj",
        ...(i === 0 ? { fact_reason: "Beat grid confirmed, cues set, and tags complete" } : {}),
        run: 40,
      });
    });
    const removeTarget = source.all.find((_, i) => i > showcaseIdx && i % 4 === 0) ?? track(8);
    add({
      track: removeTarget.id,
      field: "tag",
      after: {
        dimension: "3",
        terms: [],
        label: "",
        dimension_label: "Situation",
        proposed_add: [],
        proposed_remove: ["t-peak"],
      },
      source: runs[2]!.source,
      confidence: 0.79,
      reason: "waits_for_dj",
      fact_reason: "Long ambient breakdown sits better without a Peak tag",
      run: 41,
    });
  }

  if (url.has("labelProposal")) {
    add({
      track: track(0).id, field: "label", after: "Cloud Loom",
      source: { kind: "web", name: "https://catalogue.example/release/1" },
      confidence: 0.4, reason: "waits_for_dj",
      fact_reason: "held by lookup check: the candidate gives no duration",
      run: 38,
    });
  }

  if (url.has("reviewLong")) {
    const long = track(0);
    long.title = "A Long Journey Through The Stars (Northern Observatory Radio Instrumental Remix)";
    add({ track: long.id, field: "title", after: "A Long Journey Through The Stars (Northern Observatory Extended Instrumental Remix)", source: runs[2]!.source, confidence: 0.9, reason: "waits_for_dj", run: 41 });
  }

  if (url.has("proposals")) {
    const [first, second] = source.proposalTracks?.() ?? [];
    if (first) {
      add({ track: first, field: "title", after: "A Better Title", source: runs[2]!.source, confidence: 0.82, reason: "waits_for_dj", run: 41 });
      add({ track: first, field: "artist", after: "The Proposed Artist", source: runs[2]!.source, confidence: 0.66, reason: "waits_for_dj", run: 41 });
    }
    if (second) add({ track: second, field: "title", after: "Second Proposal", source: runs[2]!.source, confidence: 0.71, reason: "waits_for_dj", run: 41 });
  }

  if (url.has("tagProposals")) {
    const [first] = source.proposalTracks?.() ?? [];
    if (first) {
      add({
        track: first, field: "tag",
        after: { dimension: "setting", terms: ["warm-up"], label: "Warm-up", dimension_label: "Situation" },
        source: runs[2]!.source, confidence: 0.84, reason: "waits_for_dj", run: 41,
      });
    }
  }

  if (url.has("firstBeat")) {
    const first = track(0);
    add(
      {
        track: first.id, field: "first_beat",
        after: {
          time_ms: 1840,
          shift_beats: 3,
          flags: [] as string[],
          grid_hash: "bg1:mock",
          candidate: "both",
          agreement: "agree",
          agreeing_landmarks: 3,
          phrase_beats: 32,
          adds_memory_cue: true,
        },
        source: runs[2]!.source, confidence: 0.93, reason: "waits_for_dj", run: 41,
      },
      { time_ms: 1840, grid_bar: 1, grid_beat: 4, grid_hash: "bg1:mock", has_memory_cue_at: false },
    );
  }

  const rowVersion = new Map<number, number>();
  const rowToken = (fact: number) => `r${fact}.${rowVersion.get(fact) ?? 0}`;
  const changed = () => {
    version += 1;
    for (const listener of listeners) listener();
  };
  const token = () => `mock.${version}`;

  const answer = () => {
    const shown = listed();
    const titled = shown.map((h) => ({
      track: h.track, title: source.all.find((r) => r.id === h.track)?.title ?? h.track, field: h.field,
      before: beforeOf(h), after: afterOf(h), fact: h.fact, source: h.source, confidence: h.confidence, reason: h.reason,
      ...(h.threshold === undefined ? {} : { threshold: h.threshold }),
      ...(h.fact_reason?.startsWith("held by lookup check") ? { held: true } : {}),
      ...(h.fact_reason === undefined ? {} : { fact_reason: h.fact_reason }),
    }));
    const used = runs.filter((r) => shown.some((h) => h.run === r.id));
    const tracks = [...new Set(shown.map((h) => h.track))];
    return {
      listing: {
        waiting: titled, count: titled.length, library_protected: source.protectedNow(), token: token(),
        row_tokens: Object.fromEntries(shown.map((h) => [String(h.fact), rowToken(h.fact)])),
        runs: used.map((r) => ({ ...r, outcome: null, facts: shown.filter((h) => h.run === r.id).map((h) => h.fact) })),
      },
      rows: tracks.map((id) => source.all.find((r) => r.id === id)).filter((r): r is RowDto => r !== undefined),
    };
  };

  const refuse = (code: string, message: string) => ({ ok: false, error: { code, message } });

  const accept = async (rows: { fact: number; token: string }[], skipChanged = false): Promise<DecisionOutcome> => {
    const facts = rows.map((r) => r.fact);
    calls.push({ command: "review.accept", facts: [...facts], rows: rows.map((r) => ({ ...r })), source: { kind: "dj" } });
    await source.wait(null);
    const stale = rows.filter((r) => !waiting.some((h) => h.fact === r.fact) || rowToken(r.fact) !== r.token);
    if (stale.length > 0 && !skipChanged) {
      return outcomeOf(refuse("review_changed", `rows the DJ was shown have changed since: ${stale.map((r) => `Fact ${r.fact}`).join("; ")}; nothing was written`));
    }
    const chosen = facts.filter(f => !stale.some(r => r.fact === f)).map((f) => waiting.find((h) => h.fact === f));
    if (source.protectedNow()) return outcomeOf(refuse("library_protected", "Library Protection is on: nothing was written."));
    const refusal = refuseNext;
    refuseNext = null;
    if (refusal && refusal !== "review_partial") return outcomeOf(refuse(refusal, `refused: ${refusal}`));
    const apply = refusal === "review_partial" ? chosen.slice(0, 1) : chosen;
    const notices: string[] = [];
    const fmtMs = (ms: number) => {
      const h = Math.round(Math.max(0, ms) / 10);
      const mins = Math.floor(h / 6000);
      const secs = Math.floor((h % 6000) / 100);
      const rem = h % 100;
      return `${mins}:${String(secs).padStart(2, "0")}.${String(rem).padStart(2, "0")}`;
    };
    for (const h of apply as Held[]) {
      if (h.field === "energy") await source.rate(h.track, Number(h.after));
      else if (h.field === "title" || h.field === "artist" || h.field === "label") await source.setText?.(h.track, h.field, String(h.after));
      else if (h.field === "genre_field") await source.setText?.(h.track, "genre", String(h.after));
      else if (h.field === "tag") {
        const after = h.after as { dimension?: string; terms?: string[]; proposed_add?: string[]; proposed_remove?: string[] };
        const addTerms = Array.isArray(after.proposed_remove) ? (after.proposed_add ?? []) : (after.terms ?? []);
        await source.applyTag?.(h.track, String(after.dimension ?? ""), addTerms, after.proposed_remove ?? []);
      } else if (h.field === "first_beat") {
        const after = h.after as { time_ms?: number };
        const result = await source.applyFirstBeat?.(h.track, Number(after.time_ms ?? 0));
        if (result && !result.ok) return outcomeOf(refuse("library_write_failed", result.message));
        if (result?.ok && typeof result.earlierMemoryCueMs === "number") {
          notices.push(`removed the earlier memory cue at ${fmtMs(result.earlierMemoryCueMs)}`);
        }
      } else await source.colour(h.track, Number((h.after as { id: number }).id));
    }
    const applied = new Set((apply as Held[]).map((h) => h.fact));
    waiting = waiting.filter((h) => !applied.has(h.fact));
    changed();
    if (refusal === "review_partial") {
      const not = facts.filter((f) => !applied.has(f));
      return outcomeOf({
        ok: false,
        error: {
          code: "review_partial",
          message: `the accept stopped part-way (the Library refused a write); applied: [${[...applied].join(", ")}], recorded as the DJ's and undoable in one step; not applied: [${not.join(", ")}], still waiting`,
          applied: [...applied], notApplied: not,
        },
      });
    }
    const undoEntry = apply.length === 1 ? nextEntry++ : undefined;
    if (undoEntry !== undefined) undos.set(undoEntry, { held: apply[0]!, undo: source.captureUndo() });
    return outcomeOf({
      ok: true,
      undo_entry: undoEntry,
      ...(skipChanged ? { skipped: stale.map(r => r.fact) } : {}),
      ...(notices.length > 0 ? { notices } : {}),
      count: apply.length,
      decided: (apply as Held[]).map((h) => ({ fact: h.fact })),
    });
  };

  const reject = async (facts: number[], by = "dj"): Promise<DecisionOutcome> => {
    if (by === "dj") calls.push({ command: "review.reject", facts: [...facts], source: { kind: "dj" } });
    await source.wait(null);
    const chosen = facts.map((f) => waiting.find((h) => h.fact === f));
    if (chosen.some((h) => h === undefined)) return outcomeOf(refuse("review_not_waiting", "a Fact named is not waiting: nothing was done"));
    const entry = nextEntry++;
    for (const h of chosen as Held[]) rejected.push({ held: h, entry });
    const gone = new Set(facts);
    waiting = waiting.filter((h) => !gone.has(h.fact));
    changed();
    return outcomeOf({ ok: true, count: facts.length, decided: facts.map((fact) => ({ fact })), rejection: { entry, run: 900 + entry, at: Date.now() } });
  };

  const reopen = async (facts: number[], rejection: number | null): Promise<DecisionOutcome> => {
    calls.push({ command: "review.reopen", facts: [...facts], rejection, source: { kind: "dj" } });
    await source.wait(null);
    const chosen = rejection !== null
      ? rejected.filter((r) => r.entry === rejection)
      : rejected.filter((r) => facts.includes(r.held.fact));
    if (rejection === null && chosen.length < facts.length) {
      return outcomeOf(refuse("review_not_waiting", "a Fact named is not standing rejected: nothing was reopened"));
    }
    for (const r of chosen) {
      rejected.splice(rejected.indexOf(r), 1);
      waiting.push(r.held);
    }
    changed();
    return outcomeOf({ ok: true, count: chosen.length, reopened: chosen.map((r) => ({ fact: r.held.fact })) });
  };

  if (typeof window !== "undefined") {
    const hooks = window as unknown as Record<string, unknown>;
    hooks.__reviewArrive = (n: number) => {
      for (let i = 0; i < n; i += 1) {
        const k = nextFact;
        add({ track: track(20 + (k % 30)).id, field: "energy", after: 1 + (k % 5), source: runs[2]!.source, confidence: 0.5 + ((k * 7) % 50) / 100, reason: "waits_for_dj", run: 41 });
      }
      changed();
    };
    hooks.__reviewPropose = (track: string, field: "title" | "artist" | "genre_field" | "label" | "energy", value: string | number) => {
      add({ track, field, after: value, source: runs[2]!.source, confidence: 0.77, reason: "waits_for_dj", run: 41 });
      changed();
      return nextFact - 1;
    };
    hooks.__reviewProposeTag = (track: string, dimension: string, terms: string[], label: string, dimensionLabel: string) => {
      add({
        track, field: "tag",
        after: { dimension, terms, label, dimension_label: dimensionLabel },
        source: runs[2]!.source, confidence: 0.77, reason: "waits_for_dj", run: 41,
      });
      changed();
      return nextFact - 1;
    };
    hooks.__reviewProposeFirstBeat = (
      track: string,
      timeMs: number,
      gridBar = 1,
      gridBeat = 4,
      shiftBeats = 3,
      flags: string[] = [],
      confidence = 0.91,
      extra: {
        candidate?: string;
        agreement?: string;
        agreeing_landmarks?: number;
        phrase_beats?: number;
        adds_memory_cue?: boolean;
        earlier_memory_cue_ms?: number;
      } = {},
    ) => {
      add(
        {
          track, field: "first_beat",
          after: {
            time_ms: timeMs,
            shift_beats: shiftBeats,
            flags,
            grid_hash: "bg1:mock",
            adds_memory_cue: extra.adds_memory_cue ?? true,
            ...(extra.candidate ? { candidate: extra.candidate } : {}),
            ...(extra.agreement ? { agreement: extra.agreement } : {}),
            ...(extra.agreeing_landmarks !== undefined ? { agreeing_landmarks: extra.agreeing_landmarks } : {}),
            ...(extra.phrase_beats !== undefined ? { phrase_beats: extra.phrase_beats } : {}),
            ...(extra.earlier_memory_cue_ms !== undefined ? { earlier_memory_cue_ms: extra.earlier_memory_cue_ms } : {}),
          },
          source: runs[2]!.source, confidence, reason: "waits_for_dj", run: 41,
        },
        {
          time_ms: timeMs,
          grid_bar: gridBar,
          grid_beat: gridBeat,
          grid_hash: "bg1:mock",
          has_memory_cue_at: extra.adds_memory_cue === false,
          ...(extra.earlier_memory_cue_ms !== undefined ? { earlier_memory_cue_ms: extra.earlier_memory_cue_ms } : {}),
        },
      );
      changed();
      return nextFact - 1;
    };
    hooks.__reviewChange = (fact: number, after: unknown) => {
      const h = waiting.find((w) => w.fact === fact);
      if (h) h.after = after;
      rowVersion.set(fact, (rowVersion.get(fact) ?? 0) + 1);
      changed();
    };
    hooks.__reviewFinishRun = () => {
      runs[2]!.finished_at = Date.now();
      changed();
    };
    hooks.__reviewCalls = () => calls.map((c) => ({ ...c }));
    hooks.__reviewNext = (code: string | null) => { refuseNext = code; };
    hooks.__reviewReads = () => ({ ...reads });
    hooks.__holdReviewReads = () => { holding = true; };
    hooks.__releaseReviewReads = () => {
      holding = false;
      const release = held;
      held = [];
      for (const r of release) r();
    };
    hooks.__failReviewReads = (on: boolean) => { failing = on; };
    hooks.__reviewOtherReject = (fact: number) => reject([fact], "other");
    hooks.__reviewWaiting = () => waiting.map((h) => h.fact);
    hooks.__stallNextReviewRead = () => { stallNext = true; };
    hooks.__releaseStalledRead = () => { stalled?.(); stalled = null; };
    hooks.__stallReviewDecisions = (on: boolean) => { stallDecisions = on; };
  }

  return {
    /** The track's proposals, as the service's Intake queue lists them (wbx-66, wbx-45.26). */
    suggestionsOf: (trackId: string): IntakeSuggestion[] => waiting
      .filter((h) => h.track === trackId && (h.field === "title" || h.field === "artist" || h.field === "tag"))
      .filter((h) => effectOf(h)?.unchanged !== true)
      .sort((a, b) => b.fact - a.fact)
      .map((h) => {
        if (h.field === "tag") {
          const after = h.after as { dimension?: string; label?: string; terms?: string[] };
          return {
            field: String(after.dimension ?? ""), value: String(after.label ?? ""), source: h.source.name,
            confidence: h.confidence, fact: h.fact, token: rowToken(h.fact),
            before: String((beforeOf(h) as { label?: string }).label ?? ""), terms: [...(after.terms ?? [])],
          };
        }
        return {
          field: h.field, value: String(h.after), source: h.source.name, confidence: h.confidence,
          fact: h.fact, token: rowToken(h.fact), before: typeof h.before === "string" ? h.before : "",
        };
      }),
    reviewWaiting: async (): Promise<ReviewListing> => {
      reads.waiting += 1;
      if (stallNext) {
        // Never settles until `__releaseStalledRead()`, and then answers
        // the queue as it was when it was asked.
        stallNext = false;
        const then = answer();
        await new Promise<void>((resolve) => { stalled = resolve; });
        reads.done += 1;
        return fromServiceListing(then);
      }
      if (holding) await new Promise<void>((resolve) => held.push(resolve));
      if (!source.ready()) throw new Error("The Library has not finished loading.");
      if (failing) throw new Error("The Facts waiting for you could not be read: the Sidecar is being written by another program");
      const listing = fromServiceListing(await source.wait(answer()));
      reads.done += 1;
      return listing;
    },
    reviewAccept: (rows: { fact: number; token: string }[], skipChanged = false) => (stallDecisions ? never<DecisionOutcome>(rows) : accept(rows, skipChanged)),
    reviewReject: async (facts: number[], rows?: { fact: number; token: string }[]) => {
      if (stallDecisions) return never<DecisionOutcome>(facts);
      if (!rows) return reject(facts);
      const stale = rows.filter(r => !waiting.some(h => h.fact === r.fact) || rowToken(r.fact) !== r.token).map(r => r.fact);
      const result = await reject(rows.filter(r => !stale.includes(r.fact)).map(r => r.fact));
      return result.kind === "done" ? { ...result, skipped: stale } : result;
    },
    reviewRejected: async (): Promise<RejectedFact[]> =>
      fromServiceRejected(await source.wait({
        rejected: rejected.map((r) => ({
          // As the service files it: a tag under its dimension's id.
          fact: r.held.fact, track: r.held.track, value: r.held.after,
          field: r.held.field === "tag" ? String((r.held.after as { dimension?: string }).dimension ?? "") : r.held.field,
          source: r.held.source, confidence: r.held.confidence, rejection: { entry: r.entry, run: 900 + r.entry, at: 0 },
        })),
      })),
    reviewUndo: async (entry: number) => {
      if (source.protectedNow()) throw new Error("Library Protection is on.");
      const receipt = undos.get(entry);
      if (!receipt) throw new Error("This acceptance is no longer first in Undo.");
      const history = await receipt.undo();
      undos.delete(entry);
      waiting.push(receipt.held);
      changed();
      return history;
    },
    reviewReopen: reopen,
    onReviewChanged: (listener: () => void) => {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
  };
}
