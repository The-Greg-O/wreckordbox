import { describe, expect, it } from "vitest";
import type { IntakeSuggestion } from "./intakeQueue";
import { acceptEffect, proposalFor } from "./tagSuggestions";

function suggestion(over: Partial<IntakeSuggestion> & Pick<IntakeSuggestion, "field" | "fact">): IntakeSuggestion {
  return {
    value: "Peak",
    source: "tagger",
    confidence: 0.84,
    token: `t:${over.fact}`,
    before: "",
    ...over,
  };
}

describe("proposalFor (wbx-45.26)", () => {
  const peak = suggestion({ field: "setting", fact: 7, terms: ["peak"], value: "Peak" });
  const both = suggestion({ field: "setting", fact: 8, terms: ["peak", "warm-up"], value: "Peak" });
  const older = suggestion({ field: "setting", fact: 3, terms: ["peak"], value: "Peak", token: "old" });
  const other = suggestion({ field: "feel", fact: 9, terms: ["dark"], value: "Dark" });
  const title = suggestion({ field: "title", fact: 1, value: "A Better Title" });

  it("names the suggestion whose field is the dimension and whose terms include the chip", () => {
    expect(proposalFor([title, peak], "setting", "peak")).toEqual(peak);
    expect(proposalFor([title, peak], "setting", "warm-up")).toBeNull();
    expect(proposalFor([other], "setting", "peak")).toBeNull();
  });

  it("marks every term of one suggestion with that same suggestion", () => {
    expect(proposalFor([both], "setting", "peak")).toBe(both);
    expect(proposalFor([both], "setting", "warm-up")).toBe(both);
  });

  it("keeps the first match: the service lists the newest proposal first", () => {
    expect(proposalFor([peak, older], "setting", "peak")?.fact).toBe(7);
    expect(proposalFor([older, peak], "setting", "peak")?.fact).toBe(3);
  });
});

describe("acceptEffect (wbx-hpd)", () => {
  const tags = [
    { id: "peak", name: "Peak", parent: null, depth: 0, myTag: null, unused: false },
    { id: "warm-up", name: "Warm-up", parent: null, depth: 0, myTag: null, unused: false },
    { id: "closing", name: "Closing", parent: null, depth: 0, myTag: null, unused: false },
  ];
  const several = { single: false, tags };
  const one = { single: true, tags };

  it("in a dimension of several tags an accept adds, and says to what", () => {
    const warm = { terms: ["warm-up"], before: "Peak", value: "Warm-up" };
    expect(acceptEffect(several, ["peak"], warm, "Warm-up")).toEqual({ kind: "adds", text: "adds to “Peak”" });
    const two = { terms: ["warm-up", "closing"], before: "Peak", value: "Warm-up, Closing" };
    expect(acceptEffect(several, ["peak"], two, "Warm-up")).toEqual({ kind: "adds", text: "adds “Warm-up, Closing” to “Peak”" });
    // A set tag the proposal also names is not said to be added.
    const both = { terms: ["peak", "warm-up"], before: "Peak", value: "Peak, Warm-up" };
    expect(acceptEffect(several, ["peak"], both, "Warm-up").text).toBe("adds to “Peak”");
  });

  it("with nothing set there is nothing to add to", () => {
    expect(acceptEffect(several, [], { terms: ["peak"], before: "", value: "Peak" }, "Peak")).toEqual({ kind: "sets", text: "" });
  });

  it("in the tree an implied parent of a set tag is not said to be added", () => {
    const genre = {
      single: false, tree: true, tags: [
        { id: "house", name: "House", parent: null, depth: 0, myTag: null, unused: false },
        { id: "deep", name: "Deep House", parent: "house", depth: 1, myTag: null, unused: false },
        { id: "techno", name: "Techno", parent: null, depth: 0, myTag: null, unused: false },
      ],
    };
    const houseTechno = { terms: ["house", "techno"], before: "Deep House", value: "House, Techno" };
    expect(acceptEffect(genre, ["deep"], houseTechno, "Techno")).toEqual({ kind: "adds", text: "adds to “Deep House”" });
  });

  it("a single-tag dimension's accept replaces its tag, and says so", () => {
    const warm = { terms: ["warm-up"], before: "Peak", value: "Warm-up" };
    expect(acceptEffect(one, ["peak"], warm, "Warm-up")).toEqual({ kind: "replaces", text: "replaces “Peak” with “Warm-up”" });
    expect(acceptEffect(one, [], { ...warm, before: "" }, "Warm-up").kind).toBe("sets");
  });
});
