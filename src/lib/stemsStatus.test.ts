import { describe, expect, it } from "vitest";

import { fromServiceStatus } from "./stemsStatus";

describe("fromServiceStatus", () => {
  it("reads the service's answer", () => {
    expect(fromServiceStatus({ state: "stale", made_at: 5, separating: "7", unavailable: null, track: {} }))
      .toEqual({ state: "stale", madeAt: 5, separating: "7", unavailable: null, audio: "checked", engineMissing: null });
  });
  it("treats anything else as no Stems and keeps a reason", () => {
    expect(fromServiceStatus({ state: "odd", unavailable: { code: "stick_protected", message: "locked" } }))
      .toEqual({ state: "none", madeAt: null, separating: null, unavailable: { code: "stick_protected", message: "locked" }, audio: "checked", engineMissing: null });
  });
  it("keeps that the Stems were not compared with the audio yet", () => {
    expect(fromServiceStatus({ state: "current", made_at: 5, audio: "unchecked" }))
      .toEqual({ state: "current", madeAt: 5, separating: null, unavailable: null, audio: "unchecked", engineMissing: null });
    expect(fromServiceStatus({ state: "none", audio: "missing" }).audio).toBe("missing");
    expect(fromServiceStatus({ state: "current", audio: "checked" }).audio).toBe("checked");
  });
});
