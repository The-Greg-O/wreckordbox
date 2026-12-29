/**
 * @vitest-environment jsdom
 *
 * The command line analyses with the window's own preferences, so they are
 * left for it at start and whenever one changes.
 */
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";

import { __setBackend } from "@/ipc/client";
import type { Backend } from "@/ipc/types";
import { DEFAULT_PREFERENCES, type AnalysisPreferences } from "@/lib/preferences";
import { useAnalysisDefaults } from "./useAnalysisDefaults";

declare global {
  var IS_REACT_ACT_ENVIRONMENT: boolean;
}

function Probe({ analysis }: { analysis: AnalysisPreferences }) {
  useAnalysisDefaults(analysis);
  return null;
}

it("leaves the analysis preferences for the command line at start and on change", async () => {
  globalThis.IS_REACT_ACT_ENVIRONMENT = true;
  const setAnalysisDefaults = vi.fn<Backend["setAnalysisDefaults"]>(() => Promise.resolve());
  __setBackend({ setAnalysisDefaults } as unknown as Backend);
  const root = createRoot(document.createElement("div"));
  const show = (analysis: AnalysisPreferences) => act(async () => {
    root.render(<Probe analysis={analysis} />);
    await new Promise((done) => setTimeout(done, 0));
  });

  await show(DEFAULT_PREFERENCES.analysis);
  expect(setAnalysisDefaults).toHaveBeenLastCalledWith({
    mode: "rbxport", minBpm: 70, maxBpm: 180, detectKey: true, keyNotation: "classic", firstBeatCue: false,
  });
  // One that analysis does not use is not told.
  await show({ ...DEFAULT_PREFERENCES.analysis, auto: true });
  expect(setAnalysisDefaults).toHaveBeenCalledTimes(1);
  await show({ ...DEFAULT_PREFERENCES.analysis, bpmRange: "88-175", keyNotation: "alphanumeric" });
  expect(setAnalysisDefaults).toHaveBeenLastCalledWith(
    expect.objectContaining({ minBpm: 88, maxBpm: 175, keyNotation: "alphanumeric" }));
  act(() => root.unmount());
});
