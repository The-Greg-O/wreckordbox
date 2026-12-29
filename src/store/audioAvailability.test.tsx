/**
 * @vitest-environment jsdom
 *
 * Whether a track's audio file is gone, as the shell's rows draw it (their
 * `!`): one answer per track, and the newest look at the disk decides it.
 *
 * Four things look: loading the track onto a deck (`track_missing`), the
 * rows a list fetches (the backend looks as it sends them), the follow-up
 * check for rows the disk was slow on (`tracks_missing`), and the look again
 * at the one row selected (`track_missing`). A reload of the Library (an
 * edit, a relocate) makes every earlier answer old. The session's deck-load
 * answers used to win over all of these for good (review finding 3.1): a
 * track played once kept its "there" after its file went, and one that
 * failed to load kept its `!` after it was relocated.
 */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Backend, RowDto, ViewSpec } from "@/ipc/types";

declare global {
  var IS_REACT_ACT_ENVIRONMENT: boolean;
}

type Store = typeof import("./audioAvailability");

let host: HTMLDivElement;
let root: Root;
let store: Store;
let useTrackView: typeof import("./useTrackView").useTrackView;
let useSettledMissing: typeof import("./useSettledMissing").useSettledMissing;
let useIntakeQueue: typeof import("@/views/shell/useIntakeQueue").useIntakeQueue;
let setBackend: typeof import("@/ipc/client").__setBackend;

/** Tracks whose files are gone, as the disk says now. */
let gone: Set<string>;
/** Tracks the backend sends before the disk has answered for their files. */
let unchecked: Set<string>;
let changedListeners: Set<(generation: number) => void>;
let readyListeners: Set<() => void>;
let heldAnswers: Array<() => void>;
let opens: number;
let generation: number;
let spec: ViewSpec;
/** What each row drew, by track id. */
let drawn: Record<string, boolean>;
let latest: { recheckMissing: (trackId: string) => void };
/** Intake's rows, as its queue last read them. */
let intakeRows: RowDto[];

const SPEC: ViewSpec = { source: { kind: "collection" }, sort: "trackNo", descending: false, query: "" };

function row(i: number): RowDto {
  const id = String(i);
  const sent: RowDto = {
    id, trackNo: i + 1, title: `Track ${i}`, artist: "", album: "", genre: "", label: "", comment: "", bpmX100: 0,
    key: "", durationSec: 0, rating: 0, analysed: 0, dateAdded: "", releaseDate: "", hotCues: [], hasArtwork: false,
    artworkHue: 0,
  };
  // The backend looks at the disk as it sends a row, unless the disk is slow.
  if (unchecked.has(id)) return { ...sent, missingUnchecked: true };
  return gone.has(id) ? { ...sent, missing: true } : sent;
}

function makeBackend(): Backend {
  return {
    openView: () => {
      opens += 1;
      return Promise.resolve({ viewId: opens, len: 50, gen: opens });
    },
    fetchRows: (_viewId: number, offset: number, len: number) =>
      Promise.resolve(Array.from({ length: Math.min(len, 50 - offset) }, (_, i) => row(offset + i))),
    onLibraryReady: (listener: () => void) => { readyListeners.add(listener); return () => readyListeners.delete(listener); },
    onLibraryChanged: (listener: (generation: number) => void) => {
      changedListeners.add(listener);
      return () => changedListeners.delete(listener);
    },
    onCuesChanged: () => () => {},
    onGridChanged: () => () => {},
    onSidecarChanged: () => () => {},
    onReviewChanged: () => () => {},
    onTagListChanged: () => () => {},
    intakeQueue: (_queue: string, offset: number) => Promise.resolve({
      tracks: [], rows: [row(7)], total: 1, offset, nextOffset: null, unavailable: null, suggestionsUnavailable: null,
    }),
    trackMissing: (trackId: string) => Promise.resolve(gone.has(trackId)),
    tracksMissing: (tracks: string[]) => {
      const answer = { gone: tracks.filter((id) => gone.has(id)), unanswered: [] as string[] };
      return new Promise((resolve) => { heldAnswers.push(() => resolve(answer)); });
    },
  } as unknown as Backend;
}

const settle = async () => {
  await act(async () => {
    for (let i = 0; i < 30; i++) await Promise.resolve();
  });
};

/** A shell row's `!`, as `RowEdge` and Intake's `QueueRow` draw it. */
function Edge({ id, listed }: { id: string; listed: boolean }) {
  drawn[id] = store.useMissingAudio(id, listed);
  return null;
}

/** The Library list: the rows a view holds, each with its edge. */
function LibraryList() {
  const view = useTrackView(spec, generation);
  latest = view;
  view.ensureRange(0, 8);
  const rows = Array.from({ length: 8 }, (_, i) => view.rowAt(i)).filter((r): r is RowDto => r !== undefined);
  return <>{rows.map((r) => <Edge key={r.id} id={r.id} listed={r.missing === true} />)}</>;
}

/** Intake's queue: its own rows, settled through `useSettledMissing`. */
function IntakeList() {
  const listed = useSettledMissing(intakeRows);
  return <>{intakeRows.map((r) => <Edge key={r.id} id={r.id} listed={listed(r)} />)}</>;
}

/** Intake's queue as the view reads it, through `useIntakeQueue`. */
function IntakeQueue() {
  const { page } = useIntakeQueue("intake", 0, 10);
  return <>{(page?.rows ?? []).map((r) => <Edge key={r.id} id={r.id} listed={r.missing === true} />)}</>;
}

const drawLibrary = async () => {
  act(() => root.render(<LibraryList />));
  await settle();
};
/** Intake's queue read again, as `useIntakeQueue` reads it. */
const readIntake = (ids: number[]) => {
  const at = store.audioEvidenceStamp();
  intakeRows = ids.map(row);
  act(() => store.noteRowsRead(intakeRows, at));
};
const drawIntake = async () => {
  act(() => root.render(<IntakeList />));
  await settle();
};
const answer = async () => {
  act(() => heldAnswers.splice(0).forEach((go) => go()));
  await settle();
};
/** The backend says the Library was read again, as after an edit or a relocate. */
const reload = async () => {
  generation += 1;
  act(() => { for (const listener of changedListeners) listener(generation); });
  await settle();
};
/** What `App`'s deck load does: asks the disk, and tells the store. */
const deckLoad = async (id: string) => {
  const at = store.audioEvidenceStamp();
  const backend = await (await import("@/ipc/client")).getBackend();
  const missing = await backend.trackMissing(id);
  if (missing !== null) act(() => store.noteAudioAvailability(id, missing, at));
  await settle();
};

beforeEach(async () => {
  globalThis.IS_REACT_ACT_ENVIRONMENT = true;
  vi.resetModules();
  gone = new Set();
  unchecked = new Set();
  changedListeners = new Set();
  readyListeners = new Set();
  heldAnswers = [];
  opens = 0;
  generation = 0;
  spec = SPEC;
  drawn = {};
  intakeRows = [];
  ({ __setBackend: setBackend } = await import("@/ipc/client"));
  setBackend(makeBackend());
  store = await import("./audioAvailability");
  ({ useTrackView } = await import("./useTrackView"));
  ({ useSettledMissing } = await import("./useSettledMissing"));
  ({ useIntakeQueue } = await import("@/views/shell/useIntakeQueue"));
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  setBackend(null);
});

describe("the store, whatever order the answers come back in", () => {
  it("keeps the answer from the newest look, not the latest to arrive", () => {
    const older = store.audioEvidenceStamp();
    store.noteAudioAvailability("3", true);
    store.noteAudioAvailability("3", false, older);
    act(() => root.render(<Edge id="3" listed={false} />));
    expect(drawn["3"]).toBe(true);
  });

  it("drops an answer asked of the Library before it was read again", async () => {
    act(() => root.render(<Edge id="3" listed={false} />));
    await settle();
    const before = store.audioEvidenceStamp();
    await reload();
    act(() => store.noteAudioAvailability("3", true, before));
    expect(drawn["3"]).toBe(false);
  });
});

describe("the Library list's rows", () => {
  // Review 3.1, scenario 1.
  it("gain the ! when a track played this session loses its file and its row is looked at again", async () => {
    await drawLibrary();
    await deckLoad("3");
    expect(drawn["3"]).toBe(false);

    gone.add("3");
    act(() => latest.recheckMissing("3"));
    await settle();
    expect(drawn["3"]).toBe(true);
  });

  it("gain the ! when the slow disk's follow-up check finds the played track's file gone", async () => {
    await deckLoad("3");
    gone.add("3");
    unchecked.add("3");
    await drawLibrary();
    expect(drawn["3"]).toBe(false);

    await answer();
    expect(drawn["3"]).toBe(true);
  });

  it("gain the ! when a list fetched after the deck load says the file is gone", async () => {
    await drawLibrary();
    await deckLoad("3");
    gone.add("3");
    spec = { ...SPEC, query: "Track" };
    await drawLibrary();
    expect(opens).toBe(2);
    expect(drawn["3"]).toBe(true);
  });

  // Review 3.1, scenario 2.
  it("lose the ! when a track that failed to load is relocated", async () => {
    gone.add("3");
    await drawLibrary();
    await deckLoad("3");
    expect(drawn["3"]).toBe(true);

    gone.delete("3");
    await reload();
    // The app passes the new generation down, and the list is read again.
    await drawLibrary();
    expect(opens).toBe(2);
    expect(drawn["3"]).toBe(false);
  });

  it("lose the ! when a track that failed to load has its file back and its row is looked at again", async () => {
    gone.add("3");
    await drawLibrary();
    await deckLoad("3");
    expect(drawn["3"]).toBe(true);

    gone.delete("3");
    act(() => latest.recheckMissing("3"));
    await settle();
    expect(drawn["3"]).toBe(false);
  });
});

describe("Intake's rows", () => {
  it("gain the ! when the follow-up check finds a played track's file gone", async () => {
    await deckLoad("7");
    gone.add("7");
    unchecked.add("7");
    readIntake([7]);
    await drawIntake();
    expect(drawn["7"]).toBe(false);

    await answer();
    expect(drawn["7"]).toBe(true);
  });

  it("gain the ! when the queue read after a deck load says the file is gone", async () => {
    readIntake([7]);
    await drawIntake();
    await deckLoad("7");
    gone.add("7");
    readIntake([7]);
    await drawIntake();
    expect(drawn["7"]).toBe(true);
  });

  it("take what the queue read says over a deck load before the read", async () => {
    await deckLoad("7");
    gone.add("7");
    act(() => root.render(<IntakeQueue />));
    await settle();
    expect(drawn["7"]).toBe(true);
  });

  it("lose the ! when a track that failed to load is relocated and the queue is read again", async () => {
    gone.add("7");
    readIntake([7]);
    await drawIntake();
    await deckLoad("7");
    expect(drawn["7"]).toBe(true);

    gone.delete("7");
    await reload();
    readIntake([7]);
    await drawIntake();
    expect(drawn["7"]).toBe(false);
  });
});
