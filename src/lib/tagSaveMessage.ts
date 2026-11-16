/**
 * A native tag save and its optional Sidecar record are one outcome.
 *
 * A Library without a Tag schema is the ordinary case, not a fault: the tags
 * are saved as MyTags and that is all there is to say (round 3 of the user
 * tests: "no separate record was kept because no Tag schema is set up" read
 * as an error to a DJ who had done nothing wrong). Only a schema that exists
 * and cannot be used is worth a sentence, and never in file-system words.
 */
export function tagSaveMessage(answer: { factsNotRecorded: string[] } | null): string {
  const reasons = answer?.factsNotRecorded ?? [];
  if (!reasons.length) return "Tags saved.";
  const reason = reasons.join("; ");
  if (/no Tag schema|Tag schema unavailable.*(?:No such file|os error 2)/i.test(reason)) {
    return "Tags saved.";
  }
  if (/schema|dimension|kind/i.test(reason)) {
    return "Tags saved. Your tag list file could not be read, so they were not also noted as your own decision.";
  }
  return "Tags saved. They were not also noted as your own decision: " + [...new Set(reasons)].join("; ");
}
