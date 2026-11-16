/**
 * @vitest-environment jsdom
 *
 * Intake's queue reads its own rows; whether a row's audio is gone must be
 * the answer the Library list draws, and must not wait on the disk (wbx-oeb).
 */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import type { Backend, RowDto } from "@/ipc/types";

declare global {
  var IS_REACT_ACT_ENVIRONMENT: boolean;
}

let host: HTMLDivElement;
let root: Root;
let useSettledMissing: typeof import("./useSettledMissing").useSettledMissing;
let setBackend: typeof import("@/ipc/client").__setBackend;
let asked: string[][];
let held: Array<() => void>;
let gone: Set<string>;
let ready: Set<() => void>;
let rows: RowDto[];
let shown: Record<string, boolean>;

const row = (id: string, more: Partial<RowDto> = {}): RowDto => ({
  id, trackNo: 1, title: id, artist: "", album: "", genre: "", label: "", comment: "", bpmX100: 0, key: "",
  durationSec: 0, rating: 0, analysed: 0, dateAdded: "", releaseDate: "", hotCues: [], hasArtwork: false, artworkHue: 0, ...more,
});

function Probe() {
  const missing = useSettledMissing(rows);
  shown = Object.fromEntries(rows.map((r) => [r.id, missing(r)]));
  return null;
}

const settle = async () => {
  await act(async () => {
    for (let i = 0; i < 30; i++) await Promise.resolve();
  });
};
const draw = async () => {
  act(() => root.render(<Probe />));
  await settle();
};
const answer = async () => {
  act(() => held.splice(0).forEach((go) => go()));
  await settle();
};

beforeEach(async () => {
  globalThis.IS_REACT_ACT_ENVIRONMENT = true;
  vi.resetModules();
  asked = [];
  held = [];
  gone = new Set();
  ready = new Set();
  ({ __setBackend: setBackend } = await import("@/ipc/client"));
  setBackend({
    tracksMissing: (tracks: string[]) => {
      asked.push(tracks);
      const found = tracks.filter((id) => gone.has(id));
      return new Promise((resolve) => { held.push(() => resolve(found)); });
    },
    onLibraryReady: (listener: () => void) => { ready.add(listener); return () => ready.delete(listener); },
  } as unknown as Backend);
  ({ useSettledMissing } = await import("./useSettledMissing"));
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  setBackend(null);
});

it("takes the row's own word when the disk answered in time, and asks nothing", async () => {
  rows = [row("1"), row("2", { missing: true })];
  await draw();
  expect(shown).toEqual({ "1": false, "2": true });
  expect(asked).toEqual([]);
});

it("draws unchecked rows unmarked, asks once, and marks the missing one when the disk answers", async () => {
  rows = [row("1", { missingUnchecked: true }), row("2", { missingUnchecked: true }), row("3")];
  gone = new Set(["2"]);
  await draw();
  expect(shown).toEqual({ "1": false, "2": false, "3": false });
  // The queue is read again every few seconds: still the one question out.
  rows = rows.map((r) => ({ ...r }));
  await draw();
  expect(asked).toEqual([["1", "2"]]);

  await answer();
  expect(shown).toEqual({ "1": false, "2": true, "3": false });
  // Read again, unchecked again: what was answered is kept, not asked again.
  rows = rows.map((r) => ({ ...r }));
  await draw();
  expect(shown["2"]).toBe(true);
  expect(asked).toHaveLength(1);
});

it("drops an answer asked of the Library before a reload", async () => {
  rows = [row("2", { missingUnchecked: true })];
  gone = new Set(["2"]);
  await draw();
  expect(asked).toEqual([["2"]]);

  // The DJ relocates track 2; the Library reloads while the check is out.
  gone = new Set();
  act(() => ready.forEach((listener) => listener()));
  await answer();
  expect(shown["2"]).toBe(false);
  // Asked again of the Library as it is now, and that answer is the one drawn.
  expect(asked).toEqual([["2"], ["2"]]);
  await answer();
  expect(shown["2"]).toBe(false);
});
