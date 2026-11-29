/**
 * Proposals pre-filled in the Intake view's form.
 *
 * Pure state and rules for:
 * 1. The Suggestions queue in Intake: every track with waiting Facts from
 *    Review's live listing (`ReviewListing`), whether or not it already has
 *    a Prep colour.
 * 2. Indexing a chosen track's waiting proposals by control: title, artist,
 *    genre field, Energy, Prep colour, tags by dimension (additions and
 *    removals), and first beat with its entry cue.
 * 3. Editing any pre-filled proposal before saving, and planning the exact
 *    existing commands to run on Save or per-field decision:
 *      - untouched proposal -> `review.accept` with its row token;
 *      - changed proposal -> `review.reject` + DJ's own edit command;
 *      - cleared/dismissed proposal (or changed back to saved) -> `review.reject` only;
 *      - multi-term tag proposal partially kept -> `review.reject` + `intake.set_tags`
 *        with the DJ's chosen terms (one Undo step, truthful Ledger).
 * 4. Reconciling live proposal arrivals without overwriting values the DJ is
 *    editing: a changed/newer proposal is flagged beside the control instead.
 */
import type { RowDto } from "@/ipc/types";
import { fieldText, isLow, type ReviewListing, type WaitingFact } from "./reviewQueue";
import { toggledTerms, type PanelDimension } from "./tagPanel";

/** A track waiting in Intake's Suggestions queue. */
export interface SuggestionsQueueEntry {
  trackId: string;
  row: RowDto;
  facts: WaitingFact[];
  fieldsSummary: string;
  hasLowConfidence: boolean;
}

/** Stable key identifying a proposal slot on a track's form. */
export type ProposalKey =
  | "title"
  | "artist"
  | "genre_field"
  | "energy"
  | "prep_colour"
  | "first_beat"
  | `tag:${string}`;

/** One waiting scalar proposal bound to its row token. */
export interface BoundProposal {
  fact: WaitingFact;
  token: string;
}

/** One waiting tag proposal for a dimension, with its exact additions, removals, and resulting term set. */
export interface TagProposalInfo extends BoundProposal {
  dimension: string;
  dimensionLabel: string;
  accept: "add" | "remove" | "replace";
  beforeTerms: string[];
  beforeLabel: string;
  proposedAdds: string[];
  proposedRemoves: string[];
  proposedResult: string[];
}

/** All waiting proposals for the currently selected track, indexed by control. */
export interface IndexedTrackProposals {
  title: BoundProposal | null;
  artist: BoundProposal | null;
  genre_field: BoundProposal | null;
  energy: BoundProposal | null;
  prep_colour: BoundProposal | null;
  first_beat: BoundProposal | null;
  tags: ReadonlyMap<string, TagProposalInfo>;
  /** All primary bound proposals in stable form order. */
  all: readonly BoundProposal[];
}

/** What the Library / Sidecar currently holds for the selected track. */
export interface SavedTrackValues {
  trackId: string;
  title: string;
  artist: string;
  genre: string;
  energy: number;
  prepColourId: number | null;
  tagsByDimension: Readonly<Record<string, readonly string[]>>;
}

/** A DJ's local edit or dismissal of a pre-filled proposal before saving. */
export interface ProposalDraft {
  factId: number;
  token: string;
  status: "edited" | "dismissed";
  value: unknown;
  /** Set when a newer or changed proposal arrived while the DJ was editing this field. */
  newerArrival?: BoundProposal;
}

export type ProposalDraftMap = ReadonlyMap<ProposalKey, ProposalDraft>;

/** One DJ hand-edit command to run after rejecting a changed proposal. */
export type DjWriteCommand =
  | { kind: "field"; field: "title" | "artist" | "genre"; value: string }
  | { kind: "energy"; level: number }
  | { kind: "prep_colour"; colourId: number | null }
  | { kind: "tags"; dimension: string; terms: string[] };

/** Concrete commands to run when saving a track or a single proposal field. */
export interface ProposalSavePlan {
  accepts: { fact: number; token: string }[];
  rejects: number[];
  writes: DjWriteCommand[];
}

type Json = Record<string, unknown>;
const asObj = (v: unknown): Json => (v && typeof v === "object" ? (v as Json) : {});
const str = (v: unknown): string => (typeof v === "string" ? v : "");
const strList = (v: unknown): string[] => (Array.isArray(v) ? v.filter((item): item is string => typeof item === "string") : []);

/** How many distinct tracks have at least one waiting proposal. */
export function suggestionsTrackCount(listing: ReviewListing | null): number {
  if (!listing) return 0;
  return new Set(listing.facts.map((f) => f.track)).size;
}

/** Plain label for a WaitingFact's field in queue summaries (uses dimension label for tags). */
export function proposalFieldLabel(fact: WaitingFact): string {
  if (fact.field === "tag") {
    const label = str(asObj(fact.after).dimension_label);
    if (label !== "") return label;
  }
  return fieldText(fact.field);
}

function fallbackRow(trackId: string, title: string): RowDto {
  return {
    id: trackId,
    trackNo: 0,
    title: title || `Track ${trackId}`,
    artist: "",
    album: "",
    genre: "",
    label: "",
    comment: "",
    bpmX100: 0,
    key: "",
    durationSec: 0,
    rating: 0,
    analysed: 0,
    dateAdded: "",
    releaseDate: "",
    hotCues: [],
    artworkHue: 0,
    hasArtwork: false,
  };
}

/** Builds the Suggestions queue entries in first-appearance order from Review's live listing. */
export function suggestionsQueue(listing: ReviewListing | null): SuggestionsQueueEntry[] {
  if (!listing || listing.facts.length === 0) return [];
  const grouped: { trackId: string; facts: WaitingFact[] }[] = [];
  const byTrack = new Map<string, { trackId: string; facts: WaitingFact[] }>();
  for (const f of listing.facts) {
    let entry = byTrack.get(f.track);
    if (!entry) {
      entry = { trackId: f.track, facts: [] };
      byTrack.set(f.track, entry);
      grouped.push(entry);
    }
    entry.facts.push(f);
  }
  return grouped.map(({ trackId, facts }) => {
    const row = listing.decks[trackId] ?? fallbackRow(trackId, facts[0]?.title ?? "");
    const labels = [...new Set(facts.map(proposalFieldLabel))];
    const count = facts.length;
    const fieldsSummary = `${count} ${count === 1 ? "proposal" : "proposals"}: ${labels.join(", ")}`;
    const hasLowConfidence = facts.some((f) => isLow(f.confidence));
    return { trackId, row, facts, fieldsSummary, hasLowConfidence };
  });
}

function ancestorsOf(dimension: PanelDimension, id: string): string[] {
  const parentOf = new Map(dimension.tags.map((tag) => [tag.id, tag.parent]));
  const found: string[] = [];
  let at = parentOf.get(id) ?? null;
  while (at !== null && !found.includes(at)) {
    found.push(at);
    at = parentOf.get(at) ?? null;
  }
  return found;
}

/** Normalizes a tag term set: most-specific in trees, ordered by dimension when available, else sorted. */
export function normalizeTermSet(terms: readonly string[], dimension?: PanelDimension): string[] {
  const unique = [...new Set(terms)];
  if (!dimension) return unique.sort();
  let kept = unique;
  if (dimension.tree) {
    const implied = new Set(kept.flatMap((id) => ancestorsOf(dimension, id)));
    kept = kept.filter((id) => !implied.has(id));
  }
  const order = dimension.tags.map((tag) => tag.id);
  return kept.sort((a, b) => {
    const ai = order.indexOf(a);
    const bi = order.indexOf(b);
    if (ai >= 0 && bi >= 0) return ai - bi;
    if (ai >= 0) return -1;
    if (bi >= 0) return 1;
    return a.localeCompare(b);
  });
}

/** Whether two tag sets represent the same normalized selection. */
export function sameTermSet(a: readonly string[], b: readonly string[], dimension?: PanelDimension): boolean {
  const na = normalizeTermSet(a, dimension);
  const nb = normalizeTermSet(b, dimension);
  return na.length === nb.length && na.every((v, i) => v === nb[i]);
}

/** Extracts additions, removals, and resulting terms for a `tag` WaitingFact. */
export function tagProposalFromFact(
  fact: WaitingFact,
  token: string,
  savedTerms?: readonly string[],
  dimension?: PanelDimension,
): TagProposalInfo | null {
  if (fact.field !== "tag") return null;
  const after = asObj(fact.after);
  const before = asObj(fact.before);
  const dimId = str(after.dimension);
  if (dimId === "") return null;
  const dimensionLabel = str(after.dimension_label) || dimension?.label || dimId;
  const beforeTermsRaw = savedTerms !== undefined ? [...savedTerms] : strList(before.terms);
  const beforeTerms = normalizeTermSet(beforeTermsRaw, dimension);
  const beforeLabel = str(before.label);
  const afterTerms = strList(after.terms);
  const acceptRaw = str(after.accept);
  const accept: "add" | "remove" | "replace" =
    acceptRaw === "remove" || acceptRaw === "replace" ? acceptRaw : "add";
  const hasExplicitRemoves = Array.isArray(after.removes) || Array.isArray(after.proposed_remove);

  let proposedResult: string[];
  if (accept === "remove" || accept === "replace" || hasExplicitRemoves) {
    proposedResult = normalizeTermSet(afterTerms, dimension);
  } else {
    // Add-only: result is current saved terms plus proposed terms.
    proposedResult = normalizeTermSet([...beforeTerms, ...afterTerms], dimension);
  }

  const explicitAdds = Array.isArray(after.adds) ? strList(after.adds) : null;
  const explicitRemoves = Array.isArray(after.removes) ? strList(after.removes) : null;
  const impliedInResult = dimension?.tree
    ? new Set(proposedResult.flatMap((id) => ancestorsOf(dimension, id)))
    : new Set<string>();

  const proposedAdds = explicitAdds !== null
    ? explicitAdds.filter((id) => !beforeTerms.includes(id))
    : proposedResult.filter((id) => !beforeTerms.includes(id));

  const proposedRemoves = explicitRemoves !== null
    ? explicitRemoves.filter((id) => beforeTerms.includes(id))
    : accept === "remove" || accept === "replace"
      ? beforeTerms.filter((id) => !proposedResult.includes(id) && !impliedInResult.has(id))
      : [];

  return {
    fact,
    token,
    dimension: dimId,
    dimensionLabel,
    accept,
    beforeTerms,
    beforeLabel,
    proposedAdds,
    proposedRemoves,
    proposedResult,
  };
}

/** Picks the newest WaitingFact for a given scalar field. */
function newestOf(facts: readonly WaitingFact[], field: string, rowTokens: Readonly<Record<number, string>>): BoundProposal | null {
  let best: WaitingFact | null = null;
  for (const f of facts) {
    if (f.field !== field) continue;
    if (!best || f.fact > best.fact) best = f;
  }
  return best ? { fact: best, token: rowTokens[best.fact] ?? "" } : null;
}

/** Indexes all waiting proposals for a track by control. */
export function indexTrackProposals(
  trackFacts: readonly WaitingFact[],
  rowTokens: Readonly<Record<number, string>>,
  saved: SavedTrackValues,
  dimensions: readonly PanelDimension[] = [],
): IndexedTrackProposals {
  const title = newestOf(trackFacts, "title", rowTokens);
  const artist = newestOf(trackFacts, "artist", rowTokens);
  const genre_field = newestOf(trackFacts, "genre_field", rowTokens);
  const energy = newestOf(trackFacts, "energy", rowTokens);
  const prep_colour = newestOf(trackFacts, "prep_colour", rowTokens);
  const first_beat = newestOf(trackFacts, "first_beat", rowTokens);

  const dimById = new Map(dimensions.map((d) => [d.id, d]));
  const newestTagFact = new Map<string, WaitingFact>();
  for (const f of trackFacts) {
    if (f.field !== "tag") continue;
    const dimId = str(asObj(f.after).dimension);
    if (dimId === "") continue;
    const prev = newestTagFact.get(dimId);
    if (!prev || f.fact > prev.fact) newestTagFact.set(dimId, f);
  }

  const tags = new Map<string, TagProposalInfo>();
  for (const [dimId, f] of newestTagFact) {
    const dim = dimById.get(dimId);
    const savedTerms = saved.tagsByDimension[dimId];
    const info = tagProposalFromFact(f, rowTokens[f.fact] ?? "", savedTerms, dim);
    if (info) tags.set(dimId, info);
  }

  const all: BoundProposal[] = [];
  if (title) all.push(title);
  if (artist) all.push(artist);
  if (genre_field) all.push(genre_field);
  if (energy) all.push(energy);
  if (prep_colour) all.push(prep_colour);
  for (const info of tags.values()) all.push(info);
  if (first_beat) all.push(first_beat);

  return { title, artist, genre_field, energy, prep_colour, first_beat, tags, all };
}

/** Extracts the proposed scalar value from a WaitingFact. */
export function proposedTextValue(bound: BoundProposal): string {
  return typeof bound.fact.after === "string" ? bound.fact.after : String(bound.fact.after ?? "");
}

export function proposedEnergyValue(bound: BoundProposal): number {
  const n = Number(bound.fact.after);
  return Number.isFinite(n) ? Math.max(0, Math.min(5, Math.round(n))) : 0;
}

export function proposedPrepColourId(bound: BoundProposal): number | null {
  const id = asObj(bound.fact.after).id;
  return typeof id === "number" && Number.isFinite(id) && id >= 1 && id <= 8 ? id : null;
}

/** Classifies an edited scalar value relative to its proposed and saved values. */
export function classifyDraftValue<T>(next: T, proposed: T, saved: T): "proposed" | "dismissed" | "edited" {
  if (next === proposed) return "proposed";
  if (next === saved) return "dismissed";
  return "edited";
}

/**
 * Toggles a tag inside a dimension that has a waiting proposal.
 * Returns `null` when the toggle brings the dimension back to the exact proposed set
 * (meaning the draft should be cleared and the proposal stands untouched).
 */
export function toggleProposedTag(
  dimension: PanelDimension,
  savedSet: readonly string[],
  proposal: TagProposalInfo,
  currentDraft: ProposalDraft | undefined,
  tagId: string,
): ProposalDraft | null {
  const staged = currentDraft === undefined
    ? proposal.proposedResult
    : currentDraft.status === "dismissed"
      ? normalizeTermSet(savedSet, dimension)
      : normalizeTermSet(Array.isArray(currentDraft.value) ? (currentDraft.value as string[]) : [], dimension);

  const next = normalizeTermSet(toggledTerms(dimension, staged, tagId), dimension);
  if (sameTermSet(next, proposal.proposedResult, dimension)) return null;
  const status = sameTermSet(next, savedSet, dimension) ? "dismissed" : "edited";
  return {
    factId: proposal.fact.fact,
    token: proposal.token,
    status,
    value: next,
    ...(currentDraft?.newerArrival ? { newerArrival: currentDraft.newerArrival } : {}),
  };
}

/** Looks up the bound proposal for a key in `indexed`. */
export function boundForKey(indexed: IndexedTrackProposals, key: ProposalKey): BoundProposal | null {
  if (key.startsWith("tag:")) return indexed.tags.get(key.slice(4)) ?? null;
  switch (key) {
    case "title": return indexed.title;
    case "artist": return indexed.artist;
    case "genre_field": return indexed.genre_field;
    case "energy": return indexed.energy;
    case "prep_colour": return indexed.prep_colour;
    case "first_beat": return indexed.first_beat;
    default: return null;
  }
}

/** Plans the exact accept/reject/write commands for ONE proposal key. */
export function buildFieldPlan(
  indexed: IndexedTrackProposals,
  saved: SavedTrackValues,
  key: ProposalKey,
  drafts: ProposalDraftMap,
  dimensions?: readonly PanelDimension[],
): ProposalSavePlan {
  const plan: ProposalSavePlan = { accepts: [], rejects: [], writes: [] };
  const bound = boundForKey(indexed, key);
  if (!bound) return plan;
  const draft = drafts.get(key);

  if (draft?.status === "dismissed") {
    plan.rejects.push(bound.fact.fact);
    return plan;
  }

  if (key === "title" || key === "artist" || key === "genre_field") {
    const proposedVal = proposedTextValue(bound);
    const savedVal = key === "title" ? saved.title : key === "artist" ? saved.artist : saved.genre;
    const effective = draft ? String(draft.value ?? "") : proposedVal;
    if (effective === proposedVal) {
      plan.accepts.push({ fact: bound.fact.fact, token: bound.token });
    } else if (effective === savedVal) {
      plan.rejects.push(bound.fact.fact);
    } else {
      plan.rejects.push(bound.fact.fact);
      const writeField = key === "genre_field" ? "genre" : key;
      plan.writes.push({ kind: "field", field: writeField, value: effective });
    }
    return plan;
  }

  if (key === "energy") {
    const proposedLevel = proposedEnergyValue(bound);
    const effective = draft ? Number(draft.value) : proposedLevel;
    if (effective === proposedLevel) {
      plan.accepts.push({ fact: bound.fact.fact, token: bound.token });
    } else if (effective === saved.energy) {
      plan.rejects.push(bound.fact.fact);
    } else {
      plan.rejects.push(bound.fact.fact);
      plan.writes.push({ kind: "energy", level: effective });
    }
    return plan;
  }

  if (key === "prep_colour") {
    const proposedId = proposedPrepColourId(bound);
    const effective = draft ? (draft.value === null ? null : Number(draft.value)) : proposedId;
    if (effective === proposedId) {
      plan.accepts.push({ fact: bound.fact.fact, token: bound.token });
    } else if (effective === saved.prepColourId) {
      plan.rejects.push(bound.fact.fact);
    } else {
      plan.rejects.push(bound.fact.fact);
      plan.writes.push({ kind: "prep_colour", colourId: effective });
    }
    return plan;
  }

  if (key === "first_beat") {
    plan.accepts.push({ fact: bound.fact.fact, token: bound.token });
    return plan;
  }

  if (key.startsWith("tag:")) {
    const dimId = key.slice(4);
    const tagInfo = indexed.tags.get(dimId);
    if (!tagInfo) return plan;
    const dim = dimensions?.find((d) => d.id === dimId);
    const savedSet = saved.tagsByDimension[dimId] ?? tagInfo.beforeTerms;
    const desired = draft && Array.isArray(draft.value)
      ? (dim ? normalizeTermSet(draft.value as string[], dim) : [...(draft.value as string[])])
      : tagInfo.proposedResult;
    if (sameTermSet(desired, tagInfo.proposedResult, dim)) {
      plan.accepts.push({ fact: tagInfo.fact.fact, token: tagInfo.token });
    } else if (sameTermSet(desired, savedSet, dim)) {
      plan.rejects.push(tagInfo.fact.fact);
    } else {
      plan.rejects.push(tagInfo.fact.fact);
      plan.writes.push({ kind: "tags", dimension: dimId, terms: desired });
    }
  }
  return plan;
}

/** Plans the exact accept/reject/write commands for ALL waiting proposals on the track. */
export function buildTrackSavePlan(
  indexed: IndexedTrackProposals,
  saved: SavedTrackValues,
  drafts: ProposalDraftMap,
  dimensions?: readonly PanelDimension[],
): ProposalSavePlan {
  const keys: ProposalKey[] = [];
  if (indexed.title) keys.push("title");
  if (indexed.artist) keys.push("artist");
  if (indexed.genre_field) keys.push("genre_field");
  if (indexed.energy) keys.push("energy");
  if (indexed.prep_colour) keys.push("prep_colour");
  for (const dimId of indexed.tags.keys()) keys.push(`tag:${dimId}`);
  if (indexed.first_beat) keys.push("first_beat");

  const combined: ProposalSavePlan = { accepts: [], rejects: [], writes: [] };
  for (const key of keys) {
    const part = buildFieldPlan(indexed, saved, key, drafts, dimensions);
    combined.accepts.push(...part.accepts);
    combined.rejects.push(...part.rejects);
    combined.writes.push(...part.writes);
  }
  return combined;
}

/**
 * Reconciles the DJ's drafts against a newly arrived live Review listing.
 * Never overwrites a field the DJ has edited or dismissed: if the live proposal
 * changed (new Fact id or new row token), attaches `newerArrival` so the view
 * announces it without touching the DJ's value.
 */
export function reconcileDrafts(
  drafts: ProposalDraftMap,
  _prev: IndexedTrackProposals,
  next: IndexedTrackProposals,
): Map<ProposalKey, ProposalDraft> {
  const out = new Map<ProposalKey, ProposalDraft>();
  for (const [key, draft] of drafts) {
    const live = boundForKey(next, key);
    if (!live) continue; // Proposal was decided/gone elsewhere.
    const changed = live.fact.fact !== draft.factId || live.token !== draft.token;
    if (changed) {
      out.set(key, { ...draft, newerArrival: live });
    } else {
      const { newerArrival: _drop, ...clean } = draft;
      out.set(key, clean);
    }
  }
  return out;
}
