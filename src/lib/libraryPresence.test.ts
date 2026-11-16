import { describe, expect, it } from "vitest";
import { libraryAbsentNote, libraryActivity, libraryPresence } from "./libraryPresence";

describe("libraryPresence (wbx-m4v)", () => {
  it("a loaded Library is open, whatever else is up", () => {
    expect(libraryPresence({ open: true, failed: false, asking: true })).toBe("open");
  });

  it("no Library, or a copy that is missing, is no Library: not an error and not loading", () => {
    const presence = libraryPresence({ open: false, failed: false, asking: true });
    expect(presence).toBe("none");
    expect(libraryActivity(presence)).toBe("No Library open");
    expect(libraryAbsentNote("none")).not.toMatch(/could not|failed|error/i);
  });

  it("a Library that would not open is a failure, said once by the status line's error", () => {
    const presence = libraryPresence({ open: false, failed: true, asking: false });
    expect(presence).toBe("failed");
    expect(libraryActivity(presence)).toBe("");
  });

  it("before anything is known the Library is loading", () => {
    const presence = libraryPresence({ open: false, failed: false, asking: false });
    expect(presence).toBe("loading");
    expect(libraryActivity(presence)).toBe("Loading the library…");
    expect(libraryActivity("open")).toBe("");
  });
});
