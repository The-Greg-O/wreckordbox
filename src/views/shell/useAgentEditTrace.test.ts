import { describe, expect, it } from "vitest";
import { formatAgentEditTrace } from "./useAgentEditTrace";

describe("formatAgentEditTrace", () => {
  it("formats a memory cue removal with the track title", () => {
    expect(formatAgentEditTrace({
      runDescription: "Remove memory cue",
      undoLabel: "Remove cues",
      trackTitle: "Cold Start",
      cueEdit: true,
    })).toBe("Assistant removed a memory cue from Cold Start");
  });

  it("formats a generic cue removal with the track title when cue kind is unspecified", () => {
    expect(formatAgentEditTrace({
      runDescription: "cues.remove",
      undoLabel: "Remove cues",
      trackTitle: "Fernlight",
      cueEdit: true,
    })).toBe("Assistant removed a cue from Fernlight");
  });

  it("falls back to the Run description for other Library edits", () => {
    expect(formatAgentEditTrace({
      runDescription: "Save Saturday Sunset as playlist",
      undoLabel: "Create playlist",
    })).toBe("Assistant: Save Saturday Sunset as playlist");
    expect(formatAgentEditTrace({
      runDescription: "Assistant reordered playlist",
    })).toBe("Assistant reordered playlist");
  });
});
