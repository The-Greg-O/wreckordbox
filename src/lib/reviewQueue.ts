/**
 * The Review view's queue (wbx-74), in the view's terms.
 *
 * The Facts waiting for the DJ are the Library service's (`review.waiting`,
 * wbx-27): the view adds no logic beyond selection and the confidence
 * threshold. Every accept carries the token of the listing the view SHOWS,
 * so this module keeps what is shown apart from what was last read (the
 * "board"): while the DJ's pointer or focus is on the list, a new listing
 * is held and announced, never swapped in under them; and a listing shown
 * after the service refused a decision marks what changed so the DJ can
 * decide again.
 */
import type { RowDto } from "@/ipc/types";
import { firstBeatValueText } from "@/views/shell/reviewFirstBeat";

/** The fields Review decides on (`projection::Field`): Projection's two, and proposed titles, artists, native genres, tags and first beats. */
export type ReviewField = "energy" | "prep_colour" | "title" | "artist" | "genre_field" | "label" | "tag" | "first_beat" | (string & {});

export interface ReviewSource {
  kind: string;
  name: string;
}

/** One Fact waiting for the DJ (the service's `Held`). */
export interface WaitingFact {
  fact: number;
  track: string;
  title: string;
  field: ReviewField;
  /** What the Library holds now. */
  before: unknown;
  /** What accepting would make it. */
  after: unknown;
  source: ReviewSource;
  confidence: number;
  /** Why Projection held it back: `waits_for_dj`, `below_confidence`, or another the service names. */
  reason: string;
  threshold: number | undefined;
  /** Optional plain-text reason from whoever proposed the Fact. */
  factReason?: string | undefined;
  held?: boolean;
}

/** A Run some waiting Facts were recorded in. */
export interface ReviewRun {
  id: number;
  source: ReviewSource;
  description: string;
  startedAt: number;
  /** `null` while the Run is still working. */
  finishedAt: number | null;
  facts: number[];
}

/** The whole queue as one read gave it. */
export interface ReviewListing {
  facts: WaitingFact[];
  /** Names exactly this listing (the CLI's binding). */
  token: string;
  /** Each listed Fact's own token: what an accept of chosen rows sends (wbx-74 review). */
  rowTokens: Record<number, string>;
  runs: ReviewRun[];
  libraryProtected: boolean;
  /** The deck's row of each listed track, by track id. */
  decks: Record<string, RowDto>;
}

type Json = Record<string, unknown>;
const obj = (v: unknown): Json => (v && typeof v === "object" ? (v as Json) : {});
const arr = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);
const num = (v: unknown, or = 0): number => (typeof v === "number" && Number.isFinite(v) ? v : or);
const str = (v: unknown): string => (typeof v === "string" ? v : "");
const source = (v: unknown): ReviewSource => ({ kind: str(obj(v).kind), name: str(obj(v).name) });

/** The window's `review_waiting` answer: `{ listing: <review.waiting>, rows: RowDto[] }`. */
export function fromServiceListing(answer: unknown): ReviewListing {
  const outer = obj(answer);
  const listing = obj(outer.listing);
  const decks: Record<string, RowDto> = {};
  for (const row of arr(outer.rows)) {
    const r = row as RowDto;
    if (r && typeof r.id === "string") decks[r.id] = r;
  }
  return {
    facts: arr(listing.waiting).map((h) => {
      const w = obj(h);
      return {
        fact: num(w.fact),
        track: str(w.track),
        title: str(w.title),
        field: str(w.field),
        before: w.before ?? null,
        after: w.after ?? null,
        source: source(w.source),
        confidence: num(w.confidence),
        ...(w.held === true ? { held: true } : {}),
        reason: str(w.reason),
        threshold: typeof w.threshold === "number" ? w.threshold : undefined,
        ...(typeof w.fact_reason === "string" && w.fact_reason.trim() !== "" ? { factReason: w.fact_reason } : {}),
      };
    }),
    token: str(listing.token),
    rowTokens: Object.fromEntries(Object.entries(obj(listing.row_tokens))
      .filter(([, t]) => typeof t === "string")
      .map(([fact, t]) => [Number(fact), t as string])),
    runs: arr(listing.runs).map((r) => {
      const run = obj(r);
      return {
        id: num(run.id),
        source: source(run.source),
        description: str(run.description),
        startedAt: num(run.started_at),
        finishedAt: typeof run.finished_at === "number" ? run.finished_at : null,
        facts: arr(run.facts).map((f) => num(f)),
      };
    }),
    libraryProtected: listing.library_protected === true,
    decks,
  };
}

/** Compare alternatives for one track and field, including alternatives from different Runs. */
export function surestFirst(a: WaitingFact, b: WaitingFact): number {
  return b.confidence - a.confidence || b.fact - a.fact;
}

/** Keep other rows in place while ranking alternative spellings within a Run. */
function rankSpellings(facts: WaitingFact[]): WaitingFact[] {
  const alternatives = new Map<string, WaitingFact[]>();
  const key = (f: WaitingFact) => `${f.track}:${f.field}`;
  for (const fact of facts) {
    if (!["title", "artist", "genre_field", "label"].includes(fact.field)) continue;
    const group = alternatives.get(key(fact));
    if (group) group.push(fact);
    else alternatives.set(key(fact), [fact]);
  }
  for (const group of alternatives.values()) group.sort((a, b) => surestFirst(b, a));
  return facts.map(fact => alternatives.get(key(fact))?.pop() ?? fact);
}

/** A Run's waiting Facts; `run` is `null` for Facts whose Run was not named. */
export interface RunGroup {
  run: ReviewRun | null;
  facts: WaitingFact[];
}

/**
 * Grouped by Run, lowest Run first, each Run's Facts by identifier: a Fact
 * recorded later lands at the end of its Run, and a new Run after the
 * others, so arrivals add below what is shown rather than above it.
 */
export function groupByRun(listing: ReviewListing): RunGroup[] {
  const byFact = new Map(listing.facts.map((f) => [f.fact, f]));
  const placed = new Set<number>();
  const groups: RunGroup[] = [];
  for (const run of [...listing.runs].sort((a, b) => a.id - b.id)) {
    const facts = run.facts
      .map((id) => byFact.get(id))
      .filter((f): f is WaitingFact => f !== undefined && !placed.has(f.fact))
      .sort((a, b) => a.fact - b.fact);
    for (const f of facts) placed.add(f.fact);
    if (facts.length > 0) groups.push({ run, facts: rankSpellings(facts) });
  }
  const rest = listing.facts.filter((f) => !placed.has(f.fact)).sort((a, b) => a.fact - b.fact);
  if (rest.length > 0) groups.push({ run: null, facts: rankSpellings(rest) });
  return groups;
}

/** The Facts at or above `threshold`, in the order given. */
export function atOrAbove(facts: readonly WaitingFact[], threshold: number): number[] {
  return facts.filter((f) => f.confidence >= threshold - 1e-9).map((f) => f.fact);
}

/** The listed rows at or below the rejection ceiling. */
export function atOrBelow(facts: readonly WaitingFact[], threshold: number): number[] {
  return facts.filter(f => f.confidence <= threshold + 1e-9).map(f => f.fact);
}

/** A compact text diff: common ends stay quiet, the changed span is marked. */
export function changedText(value: string, other: string): [string, string, string] {
  const a = Array.from(value), b = Array.from(other);
  let start = 0, end = 0;
  while (start < Math.min(a.length, b.length) && a[start] === b[start]) start++;
  while (end < Math.min(a.length, b.length) - start && a[a.length - end - 1] === b[b.length - end - 1]) end++;
  return [a.slice(0, start).join(""), a.slice(start, a.length - end).join(""), end ? a.slice(-end).join("") : ""];
}

/** Names the fields actually included, not fields excluded by bulk acceptance. */
export function bulkLabel(verb: "accept" | "reject", facts: readonly WaitingFact[], ids: readonly number[], threshold: number): string {
  const fields = [...new Set(facts.filter(f => ids.includes(f.fact)).map(f => fieldText(f.field)))];
  return `${verb === "accept" ? "Accept" : "Reject"} ${ids.length} ${fields.length ? fields.join(" / ") + " " : ""}suggestion${ids.length === 1 ? "" : "s"} at ${threshold.toFixed(2)} or ${verb === "accept" ? "above" : "below"}`;
}

/**
 * The fields decided only by their own row: a proposed title, artist, native
 * Genre or Label field, or first beat is never taken by a bulk accept (the service
 * refuses one by a filter, a confidence or `all` too).
 */
export const ROW_ONLY_FIELDS: readonly string[] = ["title", "artist", "genre_field", "label", "first_beat"];

export function isRowOnly(field: string): boolean {
  return ROW_ONLY_FIELDS.includes(field);
}

/**
 * What a confidence-based bulk accept takes: the Facts at or above the
 * threshold, but never a field in {@link ROW_ONLY_FIELDS}, which the DJ
 * accepts only by choosing its row.
 */
export function bulkAcceptable(facts: readonly WaitingFact[], threshold: number): number[] {
  return atOrAbove(facts.filter((f) => !isRowOnly(f.field)), threshold);
}

/** Below this an agent was unsure: drawn to stand out (docs/design/screens/review). */
export const LOW_CONFIDENCE = 0.6;

export function isLow(confidence: number): boolean {
  return confidence < LOW_CONFIDENCE;
}

/** A value as the row shows it. */
export function valueText(field: ReviewField, value: unknown): string {
  if (value === null || value === undefined) return "—";
  if (field === "prep_colour" && typeof value === "object") {
    const v = value as { label?: unknown; colour?: unknown };
    return str(v.label) || str(v.colour) || "—";
  }
  // A proposed tag carries its dimension and the label the chip would show,
  // plus `accept` / `adds_label` / `removes_label` when removing or replacing.
  if (field === "tag" && typeof value === "object" && value !== null) {
    const v = value as {
      dimension_label?: unknown;
      label?: unknown;
      accept?: unknown;
      adds_label?: unknown;
      removes_label?: unknown;
    };
    const dimension = str(v.dimension_label);
    const label = str(v.label);
    const accept = str(v.accept);
    const addsLabel = str(v.adds_label);
    const removesLabel = str(v.removes_label);
    if (accept === "remove" && removesLabel) {
      return dimension ? `${dimension}: removes ${removesLabel}` : `removes ${removesLabel}`;
    }
    if (accept === "replace" && addsLabel && removesLabel) {
      const summary = `${addsLabel} (removes ${removesLabel})`;
      return dimension ? `${dimension}: ${summary}` : summary;
    }
    if (dimension && label) return `${dimension}: ${label}`;
    return label || dimension || "—";
  }
  if (field === "first_beat") return firstBeatValueText(value);
  return typeof value === "string" ? value : JSON.stringify(value);
}

/**
 * What accepting a proposed tag does to the tags set (wbx-hpd and tag deltas),
 * as the service's row says it (`after.accept`): "adds to “Peak”",
 * "removes “Progressive”", or "replaces “Progressive”"; "" when nothing is set
 * or the row is not a tag.
 */
export function acceptNote(field: ReviewField, before: unknown, after: unknown): string {
  if (field !== "tag" || typeof after !== "object" || after === null) return "";
  const a = after as { accept?: unknown; removes_label?: unknown };
  const held = typeof before === "object" && before !== null ? str((before as { label?: unknown }).label) : "";
  const removesLabel = str(a.removes_label);
  if (a.accept === "remove") {
    const target = removesLabel || held;
    return target ? `removes “${target}”` : "";
  }
  if (a.accept === "replace") {
    const target = removesLabel || held;
    return target ? `replaces “${target}”` : "";
  }
  if (held === "") return "";
  if (a.accept === "add") return `adds to “${held}”`;
  return "";
}

/** What a field is called on the row. */
export function fieldText(field: ReviewField): string {
  if (field === "energy") return "Energy";
  if (field === "prep_colour") return "Prep colour";
  // Proposed titles, artists and native genres wait here too.
  if (field === "title") return "Title";
  if (field === "artist") return "Artist";
  if (field === "genre_field") return "Genre";
  if (field === "label") return "Label";
  // A proposed tag (wbx-45.26). The dimension is in the value, not the field name.
  if (field === "tag") return "Tag";
  if (field === "first_beat") return "First beat";
  return field;
}

/** Why the Fact waits, for the DJ. */
export function reasonText(fact: Pick<WaitingFact, "reason" | "threshold">): string {
  if (fact.reason === "waits_for_dj") return "waits for you";
  if (fact.reason === "below_confidence") {
    return fact.threshold === undefined ? "held: below the confidence set" : `held: below ${fact.threshold.toFixed(2)}`;
  }
  return `held: ${fact.reason.replace(/_/g, " ")}`;
}

/**
 * The Why column in plain words: the proposer's own reason (when given), then
 * who proposed the value, how sure they were, and what it would replace, add to,
 * or remove. A Fact held for another reason says that too.
 */
export function whyText(
  fact: Pick<WaitingFact, "reason" | "threshold" | "source" | "confidence" | "field" | "before"> & {
    after?: unknown;
    factReason?: string | undefined;
  },
): string {
  const who = fact.source.name ? `${fact.source.kind}:${fact.source.name}` : fact.source.kind;
  const now = valueText(fact.field, fact.before);
  const afterObj = fact.field === "tag" && typeof fact.after === "object" && fact.after !== null
    ? (fact.after as { accept?: unknown; removes_label?: unknown })
    : null;
  const accept = afterObj?.accept;
  const removesLabel = str(afterObj?.removes_label);
  const holds = accept === "remove"
    ? `removes “${removesLabel || now}”`
    : accept === "replace" && removesLabel
      ? `replaces “${removesLabel}”`
      : now === "—" || now.trim() === ""
        ? "your value is empty"
        : `${accept === "add" ? "adds to" : "replaces"} “${now}”`;
  const said = `${who} suggested this at ${fact.confidence.toFixed(2)} · ${holds}`;
  const generated = fact.reason === "waits_for_dj" ? said : `${said} · ${reasonText(fact)}`;
  const why = typeof fact.factReason === "string" ? fact.factReason.trim() : "";
  return why ? `${why} · ${generated}` : generated;
}

/** The fields the Review filter offers, always in this order; one this view does not know goes after them, by name. */
const FIELD_ORDER: readonly string[] = ["energy", "prep_colour", "title", "artist", "genre_field", "label", "tag", "first_beat"];

/**
 * The Field menu's entries: the fields waiting now (and the one chosen,
 * while it has none left), in a fixed order, so an entry never changes
 * place between two openings of the menu.
 */
export function fieldChoices(waiting: readonly string[], chosen: string): string[] {
  const present = new Set(waiting);
  if (chosen !== "all") present.add(chosen);
  const rank = (field: string) => {
    const at = FIELD_ORDER.indexOf(field);
    return at < 0 ? FIELD_ORDER.length : at;
  };
  return [...present].sort((a, b) => rank(a) - rank(b) || a.localeCompare(b));
}

export function sourceText(s: ReviewSource): string {
  return s.name ? `${s.kind} ${s.name}` : s.kind;
}

/** Everything about a row that decides what accepting it would do. */
function rowKey(f: WaitingFact): string {
  return JSON.stringify([f.track, f.field, f.before, f.after, f.source, f.confidence, f.reason, f.threshold ?? null, f.factReason ?? null]);
}

export interface ListingChanges {
  added: number[];
  gone: number[];
  changed: number[];
}

export function listingChanges(shown: ReviewListing, latest: ReviewListing): ListingChanges {
  const before = new Map(shown.facts.map((f) => [f.fact, rowKey(f)]));
  const after = new Map(latest.facts.map((f) => [f.fact, rowKey(f)]));
  const ids = (m: Map<number, string>) => [...m.keys()].sort((a, b) => a - b);
  return {
    added: ids(after).filter((id) => !before.has(id)),
    gone: ids(before).filter((id) => !after.has(id)),
    changed: ids(after).filter((id) => before.has(id) && before.get(id) !== after.get(id)),
  };
}

function nothing(c: ListingChanges): boolean {
  return c.added.length === 0 && c.gone.length === 0 && c.changed.length === 0;
}

/** What is shown, what was last read, and what the DJ has chosen. */
export interface Board {
  shown: ReviewListing | null;
  latest: ReviewListing | null;
  /** The DJ is on the list (pointer or focus): nothing shown moves. */
  pinned: boolean;
  /** Chosen Facts, by identifier: always rows of `shown`. */
  selected: ReadonlySet<number>;
  /** After a refusal: what changed from the listing the DJ decided on. */
  marked: ListingChanges | null;
  /**
   * Rows the DJ just decided, kept in their place (inert, marked with what
   * was done) while the DJ is still on the list, so the row below never
   * slides under the pointer. Let go when the DJ leaves the list.
   */
  ghosts: ReadonlyMap<number, Ghost>;
  /**
   * After a refusal: what is shown stays until the DJ asks for the list as
   * it is now (`showLatest`); no decision is offered meanwhile, and no
   * read, pin or unpin replaces it.
   */
  held: boolean;
  /** Rows the DJ's decision applied, drawn inert until a read shows the result. */
  deciding: ReadonlyMap<number, string>;
}

/** The rows of `listing` named by `facts`, each with its own token: what an accept sends. */
export function rowsToAccept(listing: ReviewListing, facts: readonly number[]): { fact: number; token: string }[] {
  return facts.map((fact) => ({ fact, token: listing.rowTokens[fact] ?? "" }));
}

/** A decided row held in place. */
export interface Ghost {
  fact: WaitingFact;
  run: ReviewRun | null;
  verb: string;
}

export function emptyBoard(): Board {
  return { shown: null, latest: null, pinned: false, selected: new Set(), marked: null, ghosts: new Map(), held: false, deciding: new Map() };
}

function show(board: Board, listing: ReviewListing, marked: ListingChanges | null): Board {
  const keep = new Set<number>();
  if (board.shown) {
    const was = new Map(board.shown.facts.map((f) => [f.fact, rowKey(f)]));
    for (const f of listing.facts) {
      if (board.selected.has(f.fact) && was.get(f.fact) === rowKey(f)) keep.add(f.fact);
    }
  }
  return { ...board, shown: listing, latest: listing, selected: keep, marked, ghosts: board.pinned ? board.ghosts : new Map(), deciding: new Map() };
}

/**
 * A listing was read. Shown at once unless the DJ is on the list; with
 * `force` (the DJ's decision was refused because something changed) it is
 * shown anyway, with what changed marked.
 */
export function received(board: Board, listing: ReviewListing, options: { force?: boolean } = {}): Board {
  if (options.force) {
    return show({ ...board, ghosts: new Map() }, listing, board.shown ? listingChanges(board.shown, listing) : null);
  }
  if (board.held && board.shown !== null) return { ...board, latest: listing };
  if (board.shown === null || !board.pinned) return show(board, listing, board.pinned ? board.marked : null);
  return { ...board, latest: listing };
}

/** The DJ came onto the list, or left it; leaving shows what was held. */
export function pinBoard(board: Board, pinned: boolean): Board {
  if (board.pinned === pinned) return board;
  const next: Board = pinned ? { ...board, pinned } : { ...board, pinned, ghosts: new Map() };
  if (!pinned && !next.held && next.latest && next.latest !== next.shown) return show(next, next.latest, null);
  return next;
}

/**
 * The listing read after the DJ's own decision on `facts` (`verb`:
 * "accepted", "rejected"). Not on the list: shown. On it: shown with the
 * decided rows held in place when that decision is all that changed;
 * otherwise held, like any other change, until the DJ leaves the list.
 */
export function afterDecision(board: Board, listing: ReviewListing, facts: readonly number[], verb: string): Board {
  if (board.held) return { ...board, latest: listing };
  if (!board.shown || !board.pinned) return show(board, listing, null);
  const c = listingChanges(board.shown, listing);
  const ours = new Map([...board.deciding, ...facts.map(id => [id, verb] as const)]);
  if (c.added.length > 0 || c.changed.length > 0 || !c.gone.every((id) => ours.has(id))) {
    return { ...decidedNow(board, facts, verb), latest: listing };
  }
  const ghosts = new Map(board.ghosts);
  for (const id of c.gone) {
    const fact = board.shown.facts.find((f) => f.fact === id);
    if (fact) ghosts.set(id, { fact, run: board.shown.runs.find((r) => r.facts.includes(id)) ?? null, verb: ours.get(id) ?? verb });
  }
  const next = show({ ...board, ghosts }, listing, null);
  // A slower read can predate another confirmed decision. Keep that receipt
  // until a read actually observes its removal.
  return { ...next, deciding: new Map([...ours].filter(([id]) => listing.facts.some(f => f.fact === id))) };
}

/** The DJ's decision on `facts` came back applied: drawn inert at once, before any read. */
export function decidedNow(board: Board, facts: readonly number[], verb: string): Board {
  if (facts.length === 0) return board;
  const deciding = new Map(board.deciding);
  const selected = new Set(board.selected);
  for (const fact of facts) {
    deciding.set(fact, verb);
    selected.delete(fact);
  }
  return { ...board, deciding, selected };
}

/** The DJ's decision was refused (or not answered): what is shown stays until the DJ asks for the list as it is now. */
export function refusedBoard(board: Board): Board {
  return { ...board, held: true };
}

/** A row as the view draws it: a waiting Fact, or a decided one held in place (`ghost` says what was done). */
export interface ShownRow {
  fact: WaitingFact;
  ghost: string | null;
}

export interface ShownGroup {
  run: ReviewRun | null;
  rows: ShownRow[];
}

/** The shown listing grouped by Run, with decided rows held in their places. */
export function shownGroups(board: Board): ShownGroup[] {
  if (!board.shown) return [];
  if (board.ghosts.size === 0) {
    return groupByRun(board.shown).map((g) => ({
      run: g.run, rows: g.facts.map((fact) => ({ fact, ghost: board.deciding.get(fact.fact) ?? null })),
    }));
  }
  const runs = new Map(board.shown.runs.map((r) => [r.id, { ...r, facts: [...r.facts] }]));
  const facts = [...board.shown.facts];
  for (const ghost of board.ghosts.values()) {
    facts.push(ghost.fact);
    if (ghost.run) {
      const run = runs.get(ghost.run.id) ?? { ...ghost.run, facts: [] };
      run.facts.push(ghost.fact.fact);
      runs.set(run.id, run);
    }
  }
  const verbs = new Map([...board.ghosts].map(([id, g]) => [id, g.verb]));
  for (const [id, verb] of board.deciding) verbs.set(id, verb);
  return groupByRun({ ...board.shown, facts, runs: [...runs.values()] }).map((g) => ({
    run: g.run,
    rows: g.facts.map((fact) => ({ fact, ghost: verbs.get(fact.fact) ?? null })),
  }));
}

/** What a held listing would change, or `null` when nothing is held. */
export function pendingChanges(board: Board): ListingChanges | null {
  if (!board.shown || !board.latest || board.latest === board.shown) return null;
  const changes = listingChanges(board.shown, board.latest);
  changes.gone = changes.gone.filter(id => !board.deciding.has(id));
  return nothing(changes) ? null : changes;
}

/** The DJ asked to see what was held: shown now, decided rows let go. */
export function showLatest(board: Board): Board {
  if (!board.latest) return board;
  const marked = board.shown ? listingChanges(board.shown, board.latest) : null;
  const shown = show({ ...board, ghosts: new Map(), pinned: false, held: false }, board.latest, marked && !nothing(marked) ? marked : null);
  return { ...shown, pinned: board.pinned };
}

export function toggleSelected(board: Board, fact: number): Board {
  if (!board.shown?.facts.some((f) => f.fact === fact)) return board;
  const selected = new Set(board.selected);
  if (selected.has(fact)) selected.delete(fact);
  else selected.add(fact);
  return { ...board, selected };
}

export function clearSelected(board: Board): Board {
  return board.selected.size === 0 ? board : { ...board, selected: new Set() };
}

/** What a decision came to. */
export type DecisionOutcome =
  | { kind: "done"; undoEntry?: number; skipped?: number[]; notices?: string[]; count: number; facts: number[]; rejection: number | null }
  | { kind: "refused"; code: string; message: string }
  | { kind: "partial"; message: string; applied: number[] | null; notApplied: number[] | null };

const ids = (v: unknown): number[] | null => (Array.isArray(v) ? v.map((n) => num(n)) : null);

export function outcomeOf(answer: unknown): DecisionOutcome {
  const a = obj(answer);
  if (a.ok === true) {
    const decided = arr(a.decided ?? a.reopened).map((d) => {
      const row = obj(d);
      return num(row.fact ?? obj(row.offered).fact);
    });
    const rejection = obj(a.rejection).entry;
    const notices = arr(a.notices).filter((n): n is string => typeof n === "string" && n.trim() !== "");
    return {
      kind: "done",
      ...(typeof a.undo_entry === "number" ? { undoEntry: a.undo_entry } : {}),
      ...(Array.isArray(a.skipped) ? { skipped: ids(a.skipped) ?? [] } : {}),
      ...(notices.length > 0 ? { notices } : {}),
      count: num(a.count, decided.length),
      facts: decided,
      rejection: typeof rejection === "number" ? rejection : null,
    };
  }
  const error = obj(a.error);
  const code = str(error.code) || "failed";
  const message = str(error.message);
  if (code === "review_partial") {
    return { kind: "partial", message, applied: ids(error.applied), notApplied: ids(error.notApplied) };
  }
  return { kind: "refused", code, message };
}

/** A suggestion standing rejected (`review.rejected`). */
export interface RejectedFact {
  fact: number;
  track: string;
  field: ReviewField;
  value: unknown;
  source: ReviewSource;
  confidence: number;
  /** The Ledger entry of the rejection it is in. */
  entry: number;
}

export function fromServiceRejected(answer: unknown): RejectedFact[] {
  return arr(obj(answer).rejected).map((r) => {
    const row = obj(r);
    const offered = obj(row.offered ?? row);
    const value = offered.value ?? null;
    // A rejected tag is filed under its dimension's id, with the tag row's
    // value (dimension, terms, labels): the same Tag row Waiting showed.
    const tag = typeof value === "object" && value !== null
      && typeof (value as { dimension?: unknown }).dimension === "string"
      && Array.isArray((value as { terms?: unknown }).terms);
    return {
      fact: num(offered.fact),
      track: str(offered.track),
      field: tag ? "tag" : str(offered.field),
      value,
      source: source(offered.source),
      confidence: num(offered.confidence),
      entry: num(obj(row.rejection).entry),
    };
  });
}

/** Restore only the row the DJ undid; unrelated arrivals remain held. */
export function restoredRow(board: Board, listing: ReviewListing, fact: number): Board {
  if (!board.shown || !board.pinned) return show(board, listing, null);
  const ghosts = new Map(board.ghosts), deciding = new Map(board.deciding);
  ghosts.delete(fact); deciding.delete(fact);
  const restored = listing.facts.filter(f => f.fact === fact);
  const runs = board.shown.runs.map(run => ({ ...run, facts: [...run.facts] }));
  const origin = listing.runs.find(run => run.facts.includes(fact));
  if (origin) {
    const existing = runs.find(run => run.id === origin.id);
    if (existing && !existing.facts.includes(fact)) existing.facts.push(fact);
    else if (!existing) runs.push({ ...origin, facts: [fact] });
  }
  const shown = { ...board.shown, facts: [...board.shown.facts.filter(f => f.fact !== fact), ...restored],
    rowTokens: { ...board.shown.rowTokens, [fact]: listing.rowTokens[fact] ?? "" },
    runs, decks: { ...board.shown.decks, ...listing.decks } };
  return { ...board, shown, latest: listing, ghosts, deciding };
}
