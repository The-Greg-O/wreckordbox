/** @vitest-environment jsdom */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it } from "vitest";
import { LIBRARY_COLUMNS_STORAGE_KEY, libraryDefaultLayout } from "@/lib/libraryColumns";
import { useLibraryColumns } from "./useLibraryColumns";

let root: Root;
let host: HTMLDivElement;
let columns: ReturnType<typeof useLibraryColumns>;
function Probe() { columns = useLibraryColumns(); return null; }
const mount = () => act(() => root.render(<Probe />));
const keys = () => columns.columns.map(column => column.key).slice(1);
const stored = () => JSON.parse(localStorage.getItem(LIBRARY_COLUMNS_STORAGE_KEY)!) as { version: number; widths: Record<string, number> };
beforeEach(() => {
  globalThis.IS_REACT_ACT_ENVIRONMENT = true;
  localStorage.clear();
  host = document.createElement("div");
  root = createRoot(host);
});
afterEach(() => act(() => root.unmount()));

it("saves fresh defaults with the migration version", () => {
  mount();
  expect(keys()).toEqual(libraryDefaultLayout().order);
  expect(stored().version).toBe(2);
});

it("migrates an old customised set once, keeping its order and widths", () => {
  localStorage.setItem(LIBRARY_COLUMNS_STORAGE_KEY, JSON.stringify({
    order: ["bpm", "title", "artist", "album"], widths: { title: 310, album: 190 },
  }));
  mount();
  expect(keys()).toEqual(["bpm", "artwork", "title", "artist", "preview", "album", "offline"]);
  expect(stored().widths).toEqual({ title: 310, album: 190 });
  expect(stored().version).toBe(2);
  act(() => { columns.onColumnToggle("artwork"); columns.onColumnToggle("preview"); });
  act(() => root.unmount());
  root = createRoot(host);
  mount();
  expect(keys()).toEqual(["bpm", "title", "artist", "album", "offline"]);
});

it("keeps columns hidden in an already migrated stored set", () => {
  localStorage.setItem(LIBRARY_COLUMNS_STORAGE_KEY, JSON.stringify({ version: 2, order: ["title"], widths: {} }));
  mount();
  expect(keys()).toEqual(["title"]);
});

it("does not duplicate or reposition media already chosen before migration", () => {
  localStorage.setItem(LIBRARY_COLUMNS_STORAGE_KEY, JSON.stringify({ order: ["preview", "title", "artwork"], widths: { preview: 180 } }));
  mount();
  expect(keys()).toEqual(["preview", "title", "artwork", "offline"]);
  expect(stored().widths.preview).toBe(180);
});
