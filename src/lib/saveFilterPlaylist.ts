/** Save the displayed filter, freezing relative picks against the loaded track. */
import type { SaveFilterRequest } from "@/ipc/types";
import { NO_TRACK, pickSummaries, toServiceSelection, type ShellFilter, type LoadedTrack } from "@/lib/shellTrackFilter";

export function toSaveRequest(f: ShellFilter, within: string | null, loaded: LoadedTrack = NO_TRACK): SaveFilterRequest {
  const out = toServiceSelection(f, loaded) as SaveFilterRequest;
  if (out.keys?.length === 0 || out.bpm_ranges?.some(range => {
    const [low, high] = range.split("..").map(Number);
    return low! > high!;
  })) out.match_none = true;
  if (within !== null) out.within = within;
  return out;
}

/** A name that says what is picked, as the bar's controls say it. */
export function suggestedPlaylistName(f: ShellFilter, keyName: (identity: string) => string): string {
  const said = pickSummaries(f, NO_TRACK, keyName);
  const parts = [
    ...Object.values(said.myTags),
    said.energy === null ? null : `Energy ${said.energy}`,
    said.prepColours === null ? null : `Prep ${said.prepColours}`,
    said.bpm === null ? null : `BPM ${said.bpm}`,
    said.keys,
  ].filter((part): part is string => part !== null && part !== "");
  const name = parts.join(" · ");
  return name === "" ? "Saved filter" : name.length > 80 ? `${name.slice(0, 79)}…` : name;
}
