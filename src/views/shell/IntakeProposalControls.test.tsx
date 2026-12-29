/** @vitest-environment jsdom */
/* eslint-disable @typescript-eslint/require-await -- Async act flushes effects and their promise continuations. */
import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { hideProposedGrid, useProposedGrid } from "@/lib/proposedGrid";
import type { WaitingFact } from "@/lib/reviewQueue";
import {
  FirstBeatProposalSection,
  IntakeQueueSwitcher,
  ProposalMeta,
  proposalKeyVerb,
} from "./IntakeProposalControls";

const sampleFact = (over: Partial<WaitingFact> = {}): WaitingFact => ({
  fact: 42,
  track: "1",
  title: "Track One",
  field: "title",
  before: "Old Title",
  after: "Proposed Title",
  source: { kind: "agent", name: "tagger" },
  confidence: 0.88,
  reason: "waits_for_dj",
  threshold: undefined,
  factReason: "Matches the release title on the label page",
  ...over,
});

describe("IntakeProposalControls", () => {
  let container: HTMLDivElement;
  let root: Root;

  beforeEach(() => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    container = document.createElement("div");
    document.body.appendChild(container);
    root = createRoot(container);
  });

  afterEach(async () => {
    await act(async () => { root.unmount(); });
    container.remove();
    hideProposedGrid(99);
  });

  const mount = async (node: ReactNode) => {
    await act(async () => { root.render(node); });
  };

  it("recognizes plain Y as accept and plain N as reject, ignoring modified keys", () => {
    const plain = { ctrlKey: false, metaKey: false, altKey: false };
    expect(proposalKeyVerb({ key: "y", ...plain })).toBe("accept");
    expect(proposalKeyVerb({ key: "Y", ...plain })).toBe("accept");
    expect(proposalKeyVerb({ key: "n", ...plain })).toBe("reject");
    expect(proposalKeyVerb({ key: "N", ...plain })).toBe("reject");
    expect(proposalKeyVerb({ key: "y", ...plain, ctrlKey: true })).toBeNull();
    expect(proposalKeyVerb({ key: "n", ...plain, metaKey: true })).toBeNull();
    expect(proposalKeyVerb({ key: "y", ...plain, altKey: true })).toBeNull();
    expect(proposalKeyVerb({ key: "a", ...plain })).toBeNull();
  });

  it("IntakeQueueSwitcher shows both queues with counts and switches on click", async () => {
    const onMode = vi.fn();
    await mount(
      <IntakeQueueSwitcher mode="queue" onMode={onMode} queueLabel="Intake" queueCount={12} suggestionsCount={4} />,
    );
    const queueBtn = container.querySelector<HTMLButtonElement>('[data-testid="intake-switch-queue"]')!;
    const suggBtn = container.querySelector<HTMLButtonElement>('[data-testid="intake-switch-suggestions"]')!;
    expect(queueBtn.getAttribute("aria-pressed")).toBe("true");
    expect(container.querySelector('[data-testid="intake-switch-queue-count"]')?.textContent).toBe("12");
    expect(suggBtn.getAttribute("aria-pressed")).toBe("false");
    expect(container.querySelector('[data-testid="intake-switch-suggestions-count"]')?.textContent).toBe("4");

    await act(async () => { suggBtn.click(); });
    expect(onMode).toHaveBeenCalledWith("suggestions");
  });

  it("ProposalMeta shows provenance, confidence, saved value, reason, and per-field actions", async () => {
    const onAction = vi.fn();
    await mount(
      <ProposalMeta
        proposalKey="title"
        fieldLabel="Title"
        bound={{ fact: sampleFact(), token: "r42.0" }}
        draft={undefined}
        savedText="“Old Title”"
        busy={false}
        protectLibrary={false}
        onAction={onAction}
      />,
    );
    const meta = container.querySelector('[data-testid="intake-proposal-meta-title"]')!;
    expect(meta.textContent).toContain("proposed");
    expect(meta.textContent).toContain("agent tagger · 0.88");
    expect(meta.textContent).toContain("now: “Old Title”");
    expect(meta.textContent).toContain("Matches the release title on the label page");

    const acceptBtn = container.querySelector<HTMLButtonElement>('button[aria-label="Accept proposed Title"]')!;
    const rejectBtn = container.querySelector<HTMLButtonElement>('button[aria-label="Reject proposed Title"]')!;
    await act(async () => { acceptBtn.click(); });
    expect(onAction).toHaveBeenCalledWith("title", "accept");
    await act(async () => { rejectBtn.click(); });
    expect(onAction).toHaveBeenCalledWith("title", "reject");
  });

  it("ProposalMeta disables Accept while allowing Reject under Library Protection", async () => {
    await mount(
      <ProposalMeta
        proposalKey="title"
        fieldLabel="Title"
        bound={{ fact: sampleFact(), token: "r42.0" }}
        draft={undefined}
        savedText="“Old Title”"
        busy={false}
        protectLibrary={true}
        onAction={vi.fn()}
      />,
    );
    const acceptBtn = container.querySelector<HTMLButtonElement>('button[aria-label="Accept proposed Title"]')!;
    const rejectBtn = container.querySelector<HTMLButtonElement>('button[aria-label="Reject proposed Title"]')!;
    expect(acceptBtn.disabled).toBe(true);
    expect(rejectBtn.disabled).toBe(false);
  });

  it("ProposalMeta renders newer-arrival banner with Use newer / Keep mine actions", async () => {
    const onResolveNewer = vi.fn();
    const newerFact = sampleFact({ fact: 43, after: "Even Better Title", confidence: 0.95 });
    await mount(
      <ProposalMeta
        proposalKey="title"
        fieldLabel="Title"
        bound={{ fact: sampleFact(), token: "r42.0" }}
        draft={{ factId: 42, token: "r42.0", status: "edited", value: "My Draft", newerArrival: { fact: newerFact, token: "r43.0" } }}
        savedText="“Old Title”"
        busy={false}
        protectLibrary={false}
        onAction={vi.fn()}
        onResolveNewer={onResolveNewer}
      />,
    );
    const banner = container.querySelector('[data-testid="intake-proposal-newer-title"]')!;
    expect(banner.textContent).toContain("Even Better Title");
    const buttons = [...banner.querySelectorAll("button")];
    await act(async () => { buttons.find((b) => b.textContent === "Use newer")?.click(); });
    expect(onResolveNewer).toHaveBeenCalledWith("title", true);
    await act(async () => { buttons.find((b) => b.textContent === "Keep mine")?.click(); });
    expect(onResolveNewer).toHaveBeenCalledWith("title", false);
  });

  it("FirstBeatProposalSection reuses reviewFirstBeat wording and toggles the proposed grid on the Wave", async () => {
    const onShow = vi.fn();
    const fb = sampleFact({
      fact: 99,
      field: "first_beat",
      before: { time_ms: 1840, grid_bar: 1, grid_beat: 4 },
      after: {
        time_ms: 1840,
        shift_beats: 3,
        candidate: "both",
        agreeing_landmarks: 3,
        adds_memory_cue: true,
        flags: ["possible_count_in"],
      },
      factReason: "Kick and 3 phrase landmarks align at 0:01.84",
    });

    function Probe() {
      const grid = useProposedGrid();
      return <span data-testid="probe">{grid ? `${grid.fact}:${grid.timeMs}` : "none"}</span>;
    }

    await mount(
      <>
        <Probe />
        <FirstBeatProposalSection
          bound={{ fact: fb, token: "r99.0" }}
          draft={undefined}
          canShow={true}
          onShow={onShow}
          busy={false}
          protectLibrary={false}
          onAction={vi.fn()}
        />
      </>,
    );

    const box = container.querySelector('[data-testid="intake-first-beat-proposal"]')!;
    expect(box.textContent).toContain("beat 4 of bar 1 at 0:01.84");
    expect(box.textContent).toContain("first phrase starts here: 3 landmarks agree");
    expect(box.textContent).toContain("adds a memory cue here");
    expect(box.textContent).toContain("possible count-in");

    const showBtn = container.querySelector<HTMLButtonElement>('[data-testid="review-first-beat-show"]')!;
    expect(showBtn.textContent).toBe("Show proposed");
    await act(async () => { showBtn.click(); });
    expect(onShow).toHaveBeenCalledWith("1", 1840);
    expect(container.querySelector('[data-testid="probe"]')?.textContent).toBe("99:1840");
    expect(showBtn.textContent).toBe("Show current");

    await act(async () => { showBtn.click(); });
    expect(container.querySelector('[data-testid="probe"]')?.textContent).toBe("none");
  });
});
