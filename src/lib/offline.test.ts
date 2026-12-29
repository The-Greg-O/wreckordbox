import { beforeEach, describe, expect, it } from "vitest";

import {
  applyOfflineChange, clearOfflineChanges, offlineActions, offlineCell, offlineLabel, offlineProgressNote,
  offlineStatus, offlineTooltip, offlineVersion, subscribeOffline, withOfflineCopies,
} from "./offline";

describe("the Offline column's cell", () => {
  beforeEach(() => clearOfflineChanges());

  it("says each state in a word, with the progress of a copy", () => {
    expect(offlineLabel({ state: "offline" })).toBe("Offline");
    expect(offlineLabel({ state: "stale" })).toBe("STALE");
    expect(offlineLabel({ state: "streaming" })).toBe("Streaming");
    expect(offlineLabel({ state: "copying" })).toBe("Waiting");
    expect(offlineLabel({ state: "copying", progress: 0.426 })).toBe("43%");
    expect(offlineLabel({ state: "local" })).toBe("");
  });

  it("says a stale copy's original changed", () => {
    expect(offlineTooltip({ state: "stale" })).toMatch(/original changed/);
    expect(offlineTooltip({ state: "stale" })).toMatch(/Refresh offline copy/);
    expect(offlineTooltip({ state: "streaming" })).toMatch(/cloud mount/);
    expect(offlineTooltip({ state: "copying", progress: 0.5 })).toMatch(/50%/);
  });

  it("is the row's own state until the backend reports a change, then the change", () => {
    const row = { id: "7", offline: "streaming" as const };
    expect(offlineCell(row)).toEqual({ state: "streaming" });
    expect(offlineCell({ id: "8" })).toEqual({ state: "local" });
    let heard = 0;
    const stop = subscribeOffline(() => { heard += 1; });
    const before = offlineVersion();
    applyOfflineChange({ tracks: [{ id: "7", state: "copying", progress: 0.25 }] });
    expect(offlineCell(row)).toEqual({ state: "copying", progress: 0.25 });
    applyOfflineChange({
      tracks: [{ id: "7", state: "offline" }],
      status: { available: true, folder: "/f", defaultFolder: "/f", customFolder: false, keepAll: false, count: 1, bytes: 9, copying: 0 },
    });
    expect(offlineCell(row)).toEqual({ state: "offline" });
    expect(offlineStatus()?.count).toBe(1);
    expect(heard).toBe(2);
    expect(offlineVersion()).toBe(before + 2);
    stop();
    clearOfflineChanges();
    expect(offlineCell(row)).toEqual({ state: "streaming" });
  });
});

describe("the offline commands for a selection", () => {
  it("offers making a copy of streaming tracks, and removing and refreshing copies", () => {
    expect(offlineActions(["streaming", "local"])).toEqual({ make: true, remove: false, refresh: false });
    expect(offlineActions(["offline"])).toEqual({ make: false, remove: true, refresh: true });
    expect(offlineActions(["stale", "streaming"])).toEqual({ make: true, remove: true, refresh: true });
    expect(offlineActions(["copying"])).toEqual({ make: false, remove: true, refresh: false });
    expect(offlineActions(["local"])).toEqual({ make: false, remove: false, refresh: false });
  });
});

describe("the status line's note", () => {
  it("says how many copies are being made, and nothing when none are", () => {
    expect(offlineProgressNote(null)).toBeNull();
    expect(offlineProgressNote({ copying: 0 })).toBeNull();
    expect(offlineProgressNote({ copying: 1 })).toBe("Copying 1 track for offline use");
    expect(offlineProgressNote({ copying: 12 })).toBe("Copying 12 tracks for offline use");
  });
});

describe("the track menu's offline rows", () => {
  it("follow the menu, each greyed where it does not apply", () => {
    const rows = withOfflineCopies([{ label: "Analyze Track", action: "analyse" }], offlineActions(["streaming"]));
    expect(rows.map((row) => (row === "-" ? row : [row.label, row.action]))).toEqual([
      ["Analyze Track", "analyse"],
      "-",
      ["Make available offline", "offlineMake"],
      ["Refresh offline copy", null],
      ["Remove offline copy", null],
    ]);
  });
});
