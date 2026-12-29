/** Starts what `splitOffer` offered, asking the DJ first where current Stems would be replaced. */
import { getBackend } from "@/ipc/client";
import type { SplitOffer, StemsRead } from "@/lib/splitOffer";
import { stemSplits } from "./stemSplits";

const AGAIN_QUESTION = "This track already has Stems made from its current audio. Splitting again takes a long time and replaces them.";
const AGAIN_UNCHECKED_QUESTION = "This track already has Stems. They have not been checked against its audio file yet, so they may still be good. Splitting again takes a long time and replaces them.";

export async function startSplit(track: { id: string; title: string }, offer: SplitOffer, read: StemsRead): Promise<void> {
  if (offer.kind === "none") return;
  if (offer.kind === "split") {
    stemSplits().request(track.id, track.title);
    return;
  }
  const unchecked = read.status === "read" && read.value.audio === "unchecked";
  const yes = await (await getBackend()).confirm(unchecked ? AGAIN_UNCHECKED_QUESTION : AGAIN_QUESTION, { yes: "Split again", no: "Keep these Stems", title: "Split Stems again?" });
  if (yes) stemSplits().request(track.id, track.title, { again: true });
}
