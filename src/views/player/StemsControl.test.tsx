/**
 * @vitest-environment jsdom
 *
 * Stems the service has not compared with the audio file yet (wbx-2ce) are
 * not called ready, and the control asks again by itself: the service's
 * background read tells the window nothing, and its result may be that the
 * Stems are stale (the DJ replaced the track's audio).
 */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import type { Backend } from "@/ipc/types";
import type { StemsStatus } from "@/lib/stemsStatus";

declare global {
  var IS_REACT_ACT_ENVIRONMENT: boolean;
}

let host: HTMLDivElement;
let root: Root;
let StemsControl: typeof import("./StemsControl").StemsControl;
let setBackend: typeof import("@/ipc/client").__setBackend;
let answers: StemsStatus[];
let asked: string[];
let questions: string[];

const MADE = Date.UTC(2026, 0, 2, 3, 4);
const status = (more: Partial<StemsStatus>): StemsStatus => ({ state: "none", madeAt: null, separating: null, unavailable: null, audio: "checked", engineMissing: null, ...more });
const control = () => host.querySelector('[data-testid="stems-control"]')!;
const line = () => host.querySelector('[data-testid="stems-state"]')!.textContent;
const splitButton = () => [...host.querySelectorAll("button")].find((b) => /^Split/.test(b.textContent ?? ""))!;

const settle = async () => {
  await act(async () => {
    for (let i = 0; i < 30; i++) await Promise.resolve();
  });
};
const pass = async (ms: number) => {
  await act(async () => { await vi.advanceTimersByTimeAsync(ms); });
  await settle();
};

beforeEach(async () => {
  globalThis.IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers();
  vi.resetModules();
  answers = [];
  asked = [];
  questions = [];
  ({ __setBackend: setBackend } = await import("@/ipc/client"));
  setBackend({
    // Each ask takes the next answer; the last one stays.
    stemsStatus: (id: string) => {
      asked.push(id);
      return Promise.resolve(answers.length > 1 ? answers.shift()! : answers[0]!);
    },
    onSidecarChanged: () => () => undefined,
    onLibraryReady: () => () => undefined,
    onStemsProgress: () => () => undefined,
    confirm: (question: string) => { questions.push(question); return Promise.resolve(false); },
  } as unknown as Backend);
  ({ StemsControl } = await import("./StemsControl"));
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  setBackend(null);
  vi.useRealTimers();
});

const show = async (id = "7") => {
  act(() => root.render(<StemsControl track={{ id, title: "A track" }} />));
  await settle();
};

it("does not call Stems ready before they were compared with the audio, and shows them stale once the service has read it", async () => {
  // The track has Stems; its audio was replaced and has yet to be read.
  answers = [
    status({ state: "current", madeAt: MADE, audio: "unchecked" }),
    status({ state: "current", madeAt: MADE, audio: "unchecked" }),
    status({ state: "stale", madeAt: MADE, audio: "checked" }),
  ];
  await show();
  expect(control().getAttribute("data-state")).toBe("unchecked");
  expect(line()).toMatch(/^Stems made .+ · not checked against the audio yet$/);
  expect(line()).not.toContain("Stems ready");
  expect(asked).toHaveLength(1);

  // Splitting again is still the DJ's to ask for, and the question does
  // not claim the Stems are of the current audio.
  expect(splitButton().textContent).toBe("Split again…");
  act(() => splitButton().click());
  await settle();
  expect(questions).toHaveLength(1);
  expect(questions[0]).toContain("not been checked against its audio file");
  expect(questions[0]).not.toContain("made from its current audio");

  // Nothing announces the service's background read: the control asks.
  await pass(1900);
  expect(asked).toHaveLength(1);
  await pass(200);
  expect(asked).toHaveLength(2);
  expect(control().getAttribute("data-state")).toBe("unchecked");
  // Less often the second time (3 s), and then the read is done.
  await pass(2500);
  expect(asked).toHaveLength(2);
  await pass(600);
  expect(asked).toHaveLength(3);
  expect(control().getAttribute("data-state")).toBe("stale");
  expect(line()).toMatch(/^Stale: the audio changed since these Stems were made/);

  // Settled: it stops asking.
  await pass(60_000);
  expect(asked).toHaveLength(3);
});

it("says Stems ready once the unchecked Stems turn out to be of the audio the track has", async () => {
  answers = [
    status({ state: "current", madeAt: MADE, audio: "unchecked" }),
    status({ state: "current", madeAt: MADE, audio: "checked" }),
  ];
  await show();
  expect(line()).not.toContain("Stems ready");
  await pass(2100);
  expect(control().getAttribute("data-state")).toBe("current");
  expect(line()).toMatch(/^Stems ready · made /);
  await pass(60_000);
  expect(asked).toHaveLength(2);
});

it("stops asking about a track that is no longer shown", async () => {
  answers = [status({ state: "current", madeAt: MADE, audio: "unchecked" })];
  await show("7");
  expect(asked).toEqual(["7"]);
  answers = [status({ state: "none" })];
  await show("8");
  expect(asked).toEqual(["7", "8"]);
  await pass(60_000);
  expect(asked).toEqual(["7", "8"]);
  expect(line()).toBe("No Stems yet");
});

it("keeps asking, no faster than every 15 seconds, while the disk does not answer", async () => {
  answers = [status({ state: "current", madeAt: MADE, audio: "unchecked" })];
  await show();
  await pass(120_000);
  // 2 s, 3 s, 4.5 s, 6.75 s, 10.1 s, then every 15 s.
  expect(asked.length).toBeGreaterThanOrEqual(10);
  expect(asked.length).toBeLessThanOrEqual(13);
  expect(control().getAttribute("data-state")).toBe("unchecked");
});
