/**
 * Which proposed tag belongs on a chip (wbx-45.26).
 *
 * Intake lists an agent's proposed tag as a Review row: `field` is the
 * dimension, `terms` are the term ids, and accepting any of those chips
 * accepts that whole row. The service lists the newest proposal first, so
 * the first suggestion that names a term is the one the chip shows.
 *
 * What an accept does (wbx-hpd, the DJ's decision of 2026-11-16): in a
 * dimension of several tags the proposed tags are ADDED to those set, and
 * nothing set is taken off; a single-tag dimension's tag is replaced. The
 * chip says which before the DJ clicks ([`acceptEffect`]).
 */
import type { IntakeSuggestion } from "./intakeQueue";
import type { PanelDimension } from "./tagPanel";

/** The proposal for `term` of `dimension`, or `null` when none is waiting. */
export function proposalFor(
  suggestions: readonly IntakeSuggestion[],
  dimension: string,
  term: string,
): IntakeSuggestion | null {
  for (const suggestion of suggestions) {
    if (suggestion.field !== dimension) continue;
    if (suggestion.terms?.includes(term)) return suggestion;
  }
  return null;
}

/** What accepting `proposal` on the chip of `tagName` does, in words; "" when it only sets tags where none were. */
export function acceptEffect(
  dimension: Pick<PanelDimension, "single" | "tags"> & Partial<Pick<PanelDimension, "tree">>,
  set: readonly string[],
  proposal: Pick<IntakeSuggestion, "terms" | "before" | "value">,
  tagName: string,
): { kind: "sets" | "adds" | "replaces"; text: string } {
  if (dimension.single) {
    return proposal.before === "" || proposal.before === proposal.value
      ? { kind: "sets", text: "" }
      : { kind: "replaces", text: `replaces “${proposal.before}” with “${proposal.value}”` };
  }
  const name = (id: string) => dimension.tags.find((tag) => tag.id === id)?.name ?? id;
  const held = set.map(name);
  if (held.length === 0) return { kind: "sets", text: "" };
  // A tree parent of a set tag is implied already: accepting adds nothing for it.
  const parentOf = new Map(dimension.tags.map((tag) => [tag.id, tag.parent]));
  const implied = new Set<string>();
  if (dimension.tree) {
    for (const id of set) {
      for (let at = parentOf.get(id) ?? null; at !== null && !implied.has(at); at = parentOf.get(at) ?? null) implied.add(at);
    }
  }
  const added = (proposal.terms ?? []).filter((id) => !set.includes(id) && !implied.has(id)).map(name);
  const to = held.join(", ");
  return added.length === 1 && added[0] === tagName
    ? { kind: "adds", text: `adds to “${to}”` }
    : { kind: "adds", text: `adds “${added.join(", ")}” to “${to}”` };
}
