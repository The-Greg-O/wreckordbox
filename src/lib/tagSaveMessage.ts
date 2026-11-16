/** A native tag save and its optional Sidecar record are one outcome. */
export function tagSaveMessage(answer: { factsNotRecorded: string[] } | null): string {
  const reasons = answer?.factsNotRecorded ?? [];
  if (!reasons.length) return "Tags saved.";
  const reason = reasons.join("; ");
  if (/no Tag schema|Tag schema unavailable.*(?:No such file|os error 2)/i.test(reason)) {
    return "Tags saved in the Library; no separate record was kept because no Tag schema is set up.";
  }
  if (/schema|dimension|kind/i.test(reason)) {
    return "Tags saved in the Library; no separate record was kept because the Tag schema needs attention.";
  }
  return "Tags saved in the Library; the separate record could not be kept: " + [...new Set(reasons)].join("; ");
}
