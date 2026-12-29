import { describe, expect, it } from "vitest";

import { enabled, entriesOf, trackMenuFor } from "./contextMenus";
import { splitMenuEntry, splitOffer, withSplit, type StemsRead } from "./splitOffer";
import type { Split } from "./stemSplits";
import type { StemsStatus } from "./stemsStatus";

const read = (more: Partial<StemsStatus> = {}): StemsRead => ({
  status: "read",
  value: { state: "none", madeAt: null, separating: null, unavailable: null, audio: "checked", engineMissing: null, ...more },
});
const running: Split = { trackId: "7", title: "A", phase: "running", behind: null, stage: null, fraction: null, reason: null };
const label = (from: StemsRead, split: Split | null = null, selected = 1) => splitMenuEntry(splitOffer("7", split, from), selected).label;
const live = (from: StemsRead, split: Split | null = null, selected = 1) =>
  enabled(splitMenuEntry(splitOffer("7", split, from), selected), { inPlaylist: false, hasFile: true, readOnly: true });

describe("the track menu's Split entry", () => {
  it("splits a track with no Stems or stale ones, Library Protection or not: it is no Library edit", () => {
    expect(label(read())).toBe("Split into Stems");
    expect(live(read())).toBe(true);
    expect(live(read({ state: "stale" }))).toBe(true);
  });

  it("asks before replacing current Stems", () => {
    expect(label(read({ state: "current" }))).toBe("Split into Stems again…");
    expect(live(read({ state: "current" }))).toBe(true);
  });

  it("is greyed with the reason in its label", () => {
    const cases: [StemsRead, Split | null, number, string][] = [
      [read({ engineMissing: "no engine" }), null, 1, "Split into Stems (separation engine not installed)"],
      [read({ unavailable: { code: "track_file_missing", message: "gone" } }), null, 1, "Split into Stems (audio file missing)"],
      [read({ separating: "7" }), null, 1, "Split into Stems (splitting now)"],
      [read(), running, 1, "Split into Stems (splitting now)"],
      [{ status: "failed", message: "x" }, null, 1, "Split into Stems (could not read Stems)"],
      [{ status: "reading" }, null, 1, "Split into Stems"],
      [read(), null, 3, "Split into Stems (one track at a time)"],
    ];
    for (const [from, split, selected, text] of cases) {
      expect(label(from, split, selected)).toBe(text);
      expect(live(from, split, selected), text).toBe(false);
    }
  });

  it("does not stop for another track's separation: the split waits in the queue", () => {
    expect(live(read({ separating: "8" }))).toBe(true);
  });

  it("sits after Analysis Lock", () => {
    const labels = entriesOf(withSplit(trackMenuFor(1), splitMenuEntry({ kind: "split" }, 1))).map((e) => e.label);
    expect(labels.indexOf("Split into Stems")).toBe(labels.indexOf("Analysis Lock") + 1);
  });
});
