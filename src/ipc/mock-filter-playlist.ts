/**
 * The mock's `saveFilterPlaylist` (wbx-58): the request turned back into
 * the list filter the mock applies, so a saved intelligent playlist lists
 * what the filter showed on All Tracks, or refused in the backend's words
 * (`src-tauri/src/filter_playlist.rs`, the reference). The mock does not
 * expand a key into its spellings: one picked key is one choice here.
 */
import type { SaveFilterRequest, TrackFilter } from "./types";

const COLOURS = ["Pink", "Red", "Orange", "Yellow", "Green", "Aqua", "Blue", "Purple"];

function energyLevels(texts: readonly string[]): number[] {
  const levels = new Set<number>();
  for (const text of texts) {
    const [low, high] = text.includes("..")
      ? text.split("..").map((part, i) => (part.trim() === "" ? (i === 0 ? 1 : 5) : Number(part)))
      : [Number(text), Number(text)];
    for (let level = Math.min(low!, high!); level <= Math.max(low!, high!); level++) levels.add(level);
  }
  return [...levels].sort((a, b) => a - b);
}

/** Each run of adjacent levels as the backend says it (`energy` in `filter_playlist.rs`). */
function runs(levels: readonly number[]): string[] {
  const found: [number, number][] = [];
  for (const level of levels) {
    const last = found[found.length - 1];
    if (last && last[1] === level - 1) last[1] = level;
    else found.push([level, level]);
  }
  return found.map(([low, high]) =>
    low === 0 && high === 0 ? "unrated" : low === high ? `Energy ${low}` : low === 0 ? `unrated or Energy 1 to ${high}` : `Energy ${low} to ${high}`);
}

export function mockSaveRule(
  request: SaveFilterRequest,
  categories: readonly string[],
): { filter: TrackFilter } | { refusal: string } {
  const text = request.search?.trim() ?? "";
  if (text !== "") {
    return { refusal: `An intelligent playlist cannot search for text, so it cannot keep "${text}". Clear the text to save this filter.` };
  }
  if (request.within !== undefined) {
    return { refusal: `An intelligent playlist chooses from the whole Library, so it cannot keep this filter to "${request.within}". Open All Tracks to save it.` };
  }
  const follows = (request.follows ?? []).map((f) => (f === "key" ? "Key match" : "BPM ±6%"));
  if (follows.length > 0) {
    return {
      refusal: `${follows.join(" and ")} ${follows.length === 1 ? "follows" : "follow"} the loaded track, which an intelligent playlist cannot. Turn it off, or pick keys and a BPM range, to save this filter.`,
    };
  }

  const filter: TrackFilter = {};
  if (request.match_none) return { filter: { keyIdentities: [] } };
  // Each field's choices as the backend would say them: any one admits a track.
  const fields: string[][] = [];
  const keys = request.keys ?? [];
  if (keys.length > 0) {
    filter.keyIdentities = [...keys];
    fields.push(keys.map((key) => `Key is ${key}`));
  }
  const colours = request.prep_colours ?? [];
  if (colours.length > 0) {
    filter.colors = [...colours];
    fields.push(colours.map((c) => (c === "none" ? "no Prep colour" : `Prep colour is ${COLOURS.find((k) => k.toLowerCase() === c.toLowerCase()) ?? c}`)));
  }
  const levels = energyLevels(request.energies ?? []);
  if (levels.length > 0) {
    filter.ratings = levels;
    fields.push(runs(levels));
  }
  for (const text of request.bpm_ranges ?? []) {
    const [low, high] = text.split("..").map((part) => Math.round(Number(part) * 100));
    filter.bpm = { values: [], tolerancePct: 0, masterBpmX100: null, rangesX100: [[low!, high!]] };
    fields.push([`BPM ${(low! / 100).toFixed(2)} to ${(high! / 100).toFixed(2)}`]);
  }
  for (const pick of request.my_tag_picks ?? []) {
    const at = categories.indexOf(pick.category);
    if (at < 0) return { refusal: `The MyTag category ${pick.category} is no longer in the Library, so this filter cannot be saved.` };
    (filter.tags ??= []).push({ category: at, any: pick.any, tags: [...pick.tags] });
    if (pick.any && pick.tags.length > 1) fields.push(pick.tags.map((tag) => `${pick.category}: ${tag}`));
    else for (const tag of pick.tags) fields.push([`${pick.category}: ${tag}`]);
  }

  if (fields.length === 0) return { refusal: "Nothing is picked in the Track Filter, so there is nothing to save." };
  // OR choices together with another field need a rule with groups, which
  // rekordbox would read as another rule: refused, as the backend does.
  if (fields.length > 1 && fields.some((said) => said.length > 1)) {
    const needs = fields.map((said) => (said.length > 1 ? `(${said.join(" or ")})` : said[0])).join(" and ");
    return {
      refusal: `rekordbox's intelligent playlists hold one list of conditions that must all match, or any one of them. This filter needs ${needs}, which rekordbox would read differently, so it is not saved as an intelligent playlist. Save the tracks it shows now as an ordinary playlist instead, or keep one choice in each field to save it as an intelligent playlist.`,
    };
  }
  return { filter };
}
