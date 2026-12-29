import { useEffect, useRef } from "react";
import { getBackend } from "@/ipc/client";
import type { EditHistoryState } from "@/ipc/types";

export interface RunListEntry {
  id: number;
  source?: { kind?: string; name?: string } | null;
  description?: string | null;
  counts?: { store?: string; kind?: string; count?: number }[];
}

export interface AgentEditFormatInput {
  runDescription?: string | null | undefined;
  undoLabel?: string | null | undefined;
  trackTitle?: string | null | undefined;
  cueEdit?: boolean | undefined;
}

/**
 * Format a concise status-line trace for an agent's Library edit.
 * Names the cue removal and track title when known; otherwise falls back to
 * the Run's description or the edit's Undo label.
 */
export function formatAgentEditTrace({
  runDescription,
  undoLabel,
  trackTitle,
  cueEdit = false,
}: AgentEditFormatInput): string {
  const desc = runDescription?.trim() || "";
  const label = undoLabel?.trim() || "";
  const title = trackTitle?.trim() || "";
  const isCueRemoval = cueEdit || /remove\s+.*cue/i.test(desc) || /^remove cues?$/i.test(label);

  if (isCueRemoval && title) {
    if (/memory\s+cue/i.test(desc)) return `Assistant removed a memory cue from ${title}`;
    if (/hot\s+cue/i.test(desc)) return `Assistant removed a hot cue from ${title}`;
    return `Assistant removed a cue from ${title}`;
  }
  if (desc) {
    if (/^assistant\b/i.test(desc)) return desc;
    return `Assistant: ${desc}`;
  }
  if (label) {
    return title ? `Assistant: ${label} (${title})` : `Assistant: ${label}`;
  }
  return title ? `Assistant updated ${title}` : "Assistant edited the Library";
}

function isAgentRun(run: RunListEntry | undefined): run is RunListEntry {
  return Boolean(run && typeof run.id === "number" && run.source?.kind === "agent");
}

function hasLibraryChanges(run: RunListEntry): boolean {
  if (!Array.isArray(run.counts) || run.counts.length === 0) return true;
  return run.counts.some(c => c.store === "library");
}

/**
 * Watches Library and cue change events for edits made by an external agent
 * (via the hosted service) and reports a brief, undoable line to the Status area.
 */
export function useAgentEditTrace({
  enabled,
  onTrace,
}: {
  enabled: boolean;
  onTrace: (text: string, undoable: boolean) => void;
}) {
  const onTraceRef = useRef(onTrace);
  onTraceRef.current = onTrace;
  const lastRunIdRef = useRef<number>(0);
  const historyRef = useRef<EditHistoryState | null>(null);

  useEffect(() => {
    if (!enabled) return undefined;
    let live = true;
    const stops: (() => void)[] = [];

    const checkLatestAgentRun = async (trackId?: string) => {
      try {
        const backend = await getBackend();
        if (!live) return;
        let run: RunListEntry | undefined;
        try {
          const listed = await backend.setPlanRead("runs.list", { limit: 1 }) as { runs?: RunListEntry[] };
          run = listed?.runs?.[0];
        } catch {
          run = undefined;
        }
        if (!live) return;
        if (!isAgentRun(run)) return;
        if (run.id <= lastRunIdRef.current) return;
        if (!trackId && !hasLibraryChanges(run)) return;
        lastRunIdRef.current = run.id;

        let trackTitle: string | null = null;
        if (trackId) {
          try {
            const rows = await backend.setPlanRows([trackId]);
            trackTitle = rows[0]?.title ?? null;
          } catch {
            trackTitle = null;
          }
        }
        if (!live) return;
        const cueEdit = Boolean(trackId) || Boolean(run.counts?.some(c => c.kind === "cues"));
        const text = formatAgentEditTrace({
          runDescription: run.description,
          undoLabel: historyRef.current?.undoLabel,
          trackTitle,
          cueEdit,
        });
        const undoable = Boolean(historyRef.current?.canUndo);
        onTraceRef.current(text, undoable);
      } catch {
        // Never surface trace lookup failures as DJ-facing errors.
      }
    };

    void getBackend().then(async backend => {
      if (!live) return;
      // Seed the latest known run id so past runs from before the window opened do not trigger a trace.
      try {
        const listed = await backend.setPlanRead("runs.list", { limit: 1 }) as { runs?: RunListEntry[] };
        const newest = listed?.runs?.[0]?.id;
        if (typeof newest === "number" && newest > lastRunIdRef.current) {
          lastRunIdRef.current = newest;
        }
      } catch {
        // Older build without runs.list; stay quiet.
      }
      if (!live) return;
      stops.push(
        backend.onEditHistory((history) => {
          historyRef.current = history;
        }),
        backend.onCuesChanged((trackId) => {
          void checkLatestAgentRun(trackId);
        }),
        backend.onLibraryChanged(() => {
          void checkLatestAgentRun();
        }),
      );
    }).catch(() => undefined);

    return () => {
      live = false;
      for (const stop of stops) stop();
    };
  }, [enabled]);
}
