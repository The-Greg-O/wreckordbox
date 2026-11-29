/**
 * Live proposal state and save execution for the Intake view.
 *
 * Reuses Review's event-driven store (`reviewQueueStore.ts`, no polling):
 * - exposes the Suggestions queue (every track with waiting proposals) and its count;
 * - indexes the chosen track's waiting proposals across title, artist, genre,
 *   Energy, Prep colour, tags by dimension, and first beat;
 * - holds the DJ's pre-save edits/dismissals in `drafts` and reconciles live
 *   arrivals without overwriting any field the DJ is editing;
 * - executes whole-track Save or single-field decisions strictly through the
 *   existing commands (`reviewAccept`, `reviewReject`, `setTrackField`,
 *   `setTrackRating`, `intakeSetPrepColour`, `intakeSetTags`) and `onEdit`.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { getBackend } from "@/ipc/client";
import type { RowDto } from "@/ipc/types";
import {
  boundForKey,
  buildFieldPlan,
  buildTrackSavePlan,
  classifyDraftValue,
  indexTrackProposals,
  proposedEnergyValue,
  proposedPrepColourId,
  proposedTextValue,
  reconcileDrafts,
  suggestionsQueue,
  suggestionsTrackCount,
  toggleProposedTag,
  type BoundProposal,
  type IndexedTrackProposals,
  type ProposalDraft,
  type ProposalDraftMap,
  type ProposalKey,
  type ProposalSavePlan,
  type SavedTrackValues,
  type SuggestionsQueueEntry,
} from "@/lib/intakeProposals";
import type { PanelDimension, TagsSet } from "@/lib/tagPanel";
import { tagSaveMessage } from "@/lib/tagSaveMessage";
import type { TagStore } from "@/lib/tagStore";
import { requestReviewRead, useReviewRead } from "./reviewQueueStore";
import type { FieldDecisionAction } from "./IntakeProposalControls";

type Backend = Awaited<ReturnType<typeof getBackend>>;

export interface UseTrackProposalsArgs {
  selectedId: string | null;
  selectedRow: RowDto | undefined;
  /** Prep colour known from the Intake/Problems queue; `undefined` in Suggestions where we read `trackDetails`. */
  knownPrepColourId: number | null | undefined;
  tagStore: TagStore;
  myTagComments: boolean;
  onEdit: (what: string | (() => string), edit: (backend: Backend) => Promise<unknown>) => Promise<boolean>;
  onFailure: (message: string | null) => void;
  onNote: (message: string | null) => void;
  onAfterMutate?: () => void;
}

const EMPTY_DIMENSIONS: readonly PanelDimension[] = [];
const EMPTY_INDEXED: IndexedTrackProposals = {
  title: null,
  artist: null,
  genre_field: null,
  energy: null,
  prep_colour: null,
  first_beat: null,
  tags: new Map(),
  all: [],
};

export function useTrackProposals({
  selectedId,
  selectedRow,
  knownPrepColourId,
  tagStore,
  myTagComments,
  onEdit,
  onFailure,
  onNote,
  onAfterMutate,
}: UseTrackProposalsArgs) {
  const reviewRead = useReviewRead(true);
  const listing = reviewRead.listing;

  const suggestionsEntries: SuggestionsQueueEntry[] = useMemo(() => suggestionsQueue(listing), [listing]);
  const suggestionsCount = useMemo(
    () => (reviewRead.error === null && listing ? suggestionsTrackCount(listing) : null),
    [reviewRead.error, listing],
  );

  // Read the track's true Prep colour when in Suggestions (a track with proposals may already be coloured).
  const [fetchedPrepColourId, setFetchedPrepColourId] = useState<{ id: string; colourId: number | null } | null>(null);
  useEffect(() => {
    if (knownPrepColourId !== undefined || selectedId === null) return undefined;
    let live = true;
    const load = () => {
      void getBackend()
        .then((backend) => backend.trackDetails(selectedId))
        .then((details) => {
          if (!live) return;
          const n = Number(details.color);
          setFetchedPrepColourId({ id: selectedId, colourId: Number.isFinite(n) && n >= 1 && n <= 8 ? n : null });
        })
        .catch(() => {
          if (live) setFetchedPrepColourId({ id: selectedId, colourId: null });
        });
    };
    load();
    let stop: (() => void) | null = null;
    void getBackend().then((backend) => {
      if (!live) return;
      stop = backend.onLibraryChanged(load);
    });
    return () => {
      live = false;
      stop?.();
    };
  }, [knownPrepColourId, selectedId]);

  const savedPrepColourId: number | null =
    knownPrepColourId !== undefined
      ? knownPrepColourId
      : fetchedPrepColourId?.id === selectedId
        ? fetchedPrepColourId.colourId
        : null;

  // Read tag panel state for the chosen track so tag proposals know current saved terms & dimensions.
  const [tagRev, setTagRev] = useState(() => tagStore.getRevision());
  useEffect(() => tagStore.subscribe(() => setTagRev(tagStore.getRevision())), [tagStore]);

  const tagPanelState = selectedId !== null ? tagStore.panel(selectedId).panel : null;
  const dimensions = tagPanelState?.dimensions ?? EMPTY_DIMENSIONS;
  const savedTagsByDimension = useMemo(() => {
    if (!selectedId || !tagPanelState?.track) return {};
    const out: Record<string, string[]> = {};
    for (const dim of tagPanelState.dimensions) {
      out[dim.id] = tagStore.shown(selectedId, dim);
    }
    return out;
    // eslint-disable-next-line react-hooks/exhaustive-deps -- tagRev tracks TagStore mutations
  }, [selectedId, tagPanelState, tagStore, tagRev]);

  const saved: SavedTrackValues = useMemo(
    () => ({
      trackId: selectedId ?? "",
      title: selectedRow?.title ?? "",
      artist: selectedRow?.artist ?? "",
      genre: selectedRow?.genre ?? "",
      energy: selectedRow?.rating ?? 0,
      prepColourId: savedPrepColourId,
      tagsByDimension: savedTagsByDimension,
    }),
    [selectedId, selectedRow, savedPrepColourId, savedTagsByDimension],
  );

  const trackFacts = useMemo(
    () => (selectedId && listing ? listing.facts.filter((f) => f.track === selectedId) : []),
    [selectedId, listing],
  );
  const indexed = useMemo(
    () => (selectedId ? indexTrackProposals(trackFacts, listing?.rowTokens ?? {}, saved, dimensions) : EMPTY_INDEXED),
    [selectedId, trackFacts, listing?.rowTokens, saved, dimensions],
  );

  // Per-track draft edits/dismissals; reset when switching tracks, reconciled when proposals update live.
  const [drafts, setDrafts] = useState<Map<ProposalKey, ProposalDraft>>(() => new Map());
  const prevTrackRef = useRef<string | null>(selectedId);
  const prevIndexedRef = useRef<IndexedTrackProposals>(indexed);

  useEffect(() => {
    if (prevTrackRef.current !== selectedId) {
      prevTrackRef.current = selectedId;
      prevIndexedRef.current = indexed;
      setDrafts(new Map());
      return;
    }
    const prev = prevIndexedRef.current;
    prevIndexedRef.current = indexed;
    if (prev !== indexed) {
      setDrafts((current) => (current.size === 0 ? current : reconcileDrafts(current, prev, indexed)));
    }
  }, [selectedId, indexed]);

  const updateScalarDraft = useCallback(
    <T,>(key: ProposalKey, nextVal: T, proposedVal: T, savedVal: T) => {
      const bound = boundForKey(indexed, key);
      if (!bound) return;
      const status = classifyDraftValue(nextVal, proposedVal, savedVal);
      setDrafts((prev) => {
        const next = new Map(prev);
        if (status === "proposed") {
          next.delete(key);
        } else {
          const existing = prev.get(key);
          next.set(key, {
            factId: existing?.factId ?? bound.fact.fact,
            token: existing?.token ?? bound.token,
            status,
            value: nextVal,
            ...(existing?.newerArrival ? { newerArrival: existing.newerArrival } : {}),
          });
        }
        return next;
      });
    },
    [indexed],
  );

  const setTextDraft = useCallback(
    (field: "title" | "artist" | "genre_field", value: string) => {
      const bound = boundForKey(indexed, field);
      if (!bound) return;
      const savedVal = field === "title" ? saved.title : field === "artist" ? saved.artist : saved.genre;
      updateScalarDraft(field, value, proposedTextValue(bound), savedVal);
    },
    [indexed, saved.title, saved.artist, saved.genre, updateScalarDraft],
  );

  const setEnergyDraft = useCallback(
    (level: number) => {
      if (!indexed.energy) return;
      updateScalarDraft("energy", level, proposedEnergyValue(indexed.energy), saved.energy);
    },
    [indexed.energy, saved.energy, updateScalarDraft],
  );

  const setPrepColourDraft = useCallback(
    (colourId: number | null) => {
      if (!indexed.prep_colour) return;
      updateScalarDraft("prep_colour", colourId, proposedPrepColourId(indexed.prep_colour), saved.prepColourId);
    },
    [indexed.prep_colour, saved.prepColourId, updateScalarDraft],
  );

  const toggleTagDraft = useCallback(
    (dimension: PanelDimension, tagId: string) => {
      const tagProp = indexed.tags.get(dimension.id);
      if (!tagProp) return;
      const key: ProposalKey = `tag:${dimension.id}`;
      const savedSet = saved.tagsByDimension[dimension.id] ?? tagProp.beforeTerms;
      setDrafts((prev) => {
        const next = new Map(prev);
        const updated = toggleProposedTag(dimension, savedSet, tagProp, prev.get(key), tagId);
        if (updated === null) next.delete(key);
        else next.set(key, updated);
        return next;
      });
    },
    [indexed.tags, saved.tagsByDimension],
  );

  const resetDraft = useCallback((key: ProposalKey) => {
    setDrafts((prev) => {
      if (!prev.has(key)) return prev;
      const next = new Map(prev);
      next.delete(key);
      return next;
    });
  }, []);

  const resolveNewer = useCallback((key: ProposalKey, useNewer: boolean) => {
    setDrafts((prev) => {
      const existing = prev.get(key);
      if (!existing?.newerArrival) return prev;
      const next = new Map(prev);
      if (useNewer) {
        next.delete(key);
      } else {
        const { newerArrival, ...rest } = existing;
        next.set(key, { ...rest, factId: newerArrival.fact.fact, token: newerArrival.token });
      }
      return next;
    });
  }, []);

  /** Executes a computed `ProposalSavePlan` strictly through the existing commands. */
  const executePlan = useCallback(
    async (trackId: string, plan: ProposalSavePlan): Promise<boolean> => {
      onFailure(null);
      onNote(null);

      // 1. Accept untouched proposals in one `review.accept` call (same Run & Undo as Review).
      if (plan.accepts.length > 0) {
        const label = plan.accepts.length === 1 ? "Proposal accepted." : `Accepted ${plan.accepts.length} proposals.`;
        const failure = { message: "" };
        const ok = await onEdit(label, async (backend) => {
          const outcome = await backend.reviewAccept(plan.accepts);
          if (outcome.kind !== "done") {
            failure.message = outcome.message || outcome.kind;
            throw new Error(failure.message);
          }
          return outcome;
        });
        if (!ok) {
          if (failure.message !== "") onFailure(`Not saved: ${failure.message}`);
          requestReviewRead();
          onAfterMutate?.();
          return false;
        }
      }

      // 2. Reject changed or dismissed proposals (Sidecar only, does not mutate Library).
      if (plan.rejects.length > 0) {
        try {
          const backend = await getBackend();
          const outcome = await backend.reviewReject(plan.rejects);
          if (outcome.kind !== "done") {
            onFailure(`Not saved: ${outcome.message || outcome.kind}`);
            requestReviewRead();
            onAfterMutate?.();
            return false;
          }
        } catch (error) {
          onFailure(`Not saved: ${error instanceof Error ? error.message : String(error)}`);
          requestReviewRead();
          return false;
        }
      }

      // 3. Apply DJ's own hand edits for any changed proposals.
      for (const write of plan.writes) {
        let written = false;
        if (write.kind === "field") {
          const label = write.field === "title" ? "Title saved." : write.field === "artist" ? "Artist saved." : "Genre saved.";
          written = await onEdit(label, (backend) => backend.edits.setTrackField([trackId], write.field, write.value));
        } else if (write.kind === "energy") {
          const label = write.level === 0 ? "Energy cleared." : `Energy ${write.level}.`;
          written = await onEdit(label, (backend) => backend.edits.setTrackRating([trackId], write.level));
        } else if (write.kind === "prep_colour") {
          const label = write.colourId === null ? "Prep colour cleared." : "Prep colour saved.";
          written = await onEdit(label, (backend) => backend.intakeSetPrepColour(trackId, write.colourId));
        } else if (write.kind === "tags") {
          let answer: TagsSet | null = null;
          written = await onEdit(() => tagSaveMessage(answer), async (backend) => {
            const fresh = await backend.intakeTagPanel(trackId);
            const version = fresh.track?.versions[write.dimension] ?? "";
            answer = await backend.intakeSetTags(trackId, write.dimension, write.terms, version, [], myTagComments);
            return answer;
          });
          tagStore.refresh(trackId);
        }
        if (!written) {
          requestReviewRead();
          onAfterMutate?.();
          return false;
        }
      }

      requestReviewRead();
      onAfterMutate?.();
      return true;
    },
    [myTagComments, onAfterMutate, onEdit, onFailure, onNote, tagStore],
  );

  /** Decides one proposal field immediately (per-field Accept / Reject / Save edit / Reset). */
  const decideField = useCallback(
    async (key: ProposalKey, action: FieldDecisionAction): Promise<boolean> => {
      if (!selectedId) return false;
      if (action === "reset") {
        resetDraft(key);
        return true;
      }
      const bound = boundForKey(indexed, key);
      if (!bound) return false;
      let plan: ProposalSavePlan;
      if (action === "accept") {
        plan = { accepts: [{ fact: bound.fact.fact, token: bound.token }], rejects: [], writes: [] };
      } else if (action === "reject") {
        plan = { accepts: [], rejects: [bound.fact.fact], writes: [] };
      } else {
        plan = buildFieldPlan(indexed, saved, key, drafts, dimensions);
      }
      const ok = await executePlan(selectedId, plan);
      if (ok) resetDraft(key);
      return ok;
    },
    [selectedId, indexed, saved, drafts, dimensions, executePlan, resetDraft],
  );

  /** Decides one proposal directly from a Y/N key press. */
  const decideBoundByKey = useCallback(
    async (verb: "accept" | "reject", bound: BoundProposal): Promise<boolean> => {
      if (!selectedId) return false;
      const plan: ProposalSavePlan = verb === "accept"
        ? { accepts: [{ fact: bound.fact.fact, token: bound.token }], rejects: [], writes: [] }
        : { accepts: [], rejects: [bound.fact.fact], writes: [] };
      const ok = await executePlan(selectedId, plan);
      if (ok) {
        const key: ProposalKey | null =
          bound.fact.field === "tag"
            ? (`tag:${String((bound.fact.after as { dimension?: string } | null)?.dimension ?? "")}` as ProposalKey)
            : (bound.fact.field as ProposalKey);
        if (key) resetDraft(key);
      }
      return ok;
    },
    [selectedId, executePlan, resetDraft],
  );

  /** Saves all waiting proposals on the chosen track in one pass per Step 3 rules. */
  const saveAllProposals = useCallback(async (): Promise<boolean> => {
    if (!selectedId || indexed.all.length === 0) return true;
    const plan = buildTrackSavePlan(indexed, saved, drafts, dimensions);
    const ok = await executePlan(selectedId, plan);
    if (ok) setDrafts(new Map());
    return ok;
  }, [selectedId, indexed, saved, drafts, dimensions, executePlan]);

  /** Rejects all waiting proposals on the chosen track (Sidecar only). */
  const rejectAllProposals = useCallback(async (): Promise<boolean> => {
    if (!selectedId || indexed.all.length === 0) return true;
    const plan: ProposalSavePlan = {
      accepts: [],
      rejects: indexed.all.map((b) => b.fact.fact),
      writes: [],
    };
    const ok = await executePlan(selectedId, plan);
    if (ok) setDrafts(new Map());
    return ok;
  }, [selectedId, indexed, executePlan]);

  const draftMap: ProposalDraftMap = drafts;
  const editedCount = useMemo(() => {
    let n = 0;
    for (const d of drafts.values()) if (d.status === "edited") n += 1;
    return n;
  }, [drafts]);
  const dismissedCount = useMemo(() => {
    let n = 0;
    for (const d of drafts.values()) if (d.status === "dismissed") n += 1;
    return n;
  }, [drafts]);

  return {
    reviewRead,
    suggestionsEntries,
    suggestionsCount,
    indexed,
    drafts: draftMap,
    savedPrepColourId,
    editedCount,
    dismissedCount,
    setTextDraft,
    setEnergyDraft,
    setPrepColourDraft,
    toggleTagDraft,
    resetDraft,
    resolveNewer,
    decideField,
    decideBoundByKey,
    saveAllProposals,
    rejectAllProposals,
  };
}
