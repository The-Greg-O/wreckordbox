import { Fragment, useEffect, useMemo, useRef, useState } from "react";
import { useCommands } from "@/store/useCommands";
import { errorMessage } from "@/lib/errorMessage";
import { getBackend } from "@/ipc/client";
import type { RowDto } from "@/ipc/types";
import { journey, movedCount, moveTrack, signed, time, trackProblems, transition, uncheckedTracks, type PlanTrack, type SetPlanData } from "@/lib/setPlan";
import { SetPlanJourney } from "./SetPlanJourney";
import { measured, readSetPlan, recheck, withSettled } from "./useSetPlans";
import styles from "./SetPlanView.module.css";

const NO_TRACKS: PlanTrack[] = [];

export interface PlanDraft { data: SetPlanData; tracks: PlanTrack[]; selected: string | null }
export function SetPlanView({ id, active, listingError, onRetry, onLoad, drafts }: {
  id: number; active: boolean; listingError: string | null; onRetry: () => Promise<void>; onLoad: (row: RowDto) => Promise<void>; drafts: Map<number, PlanDraft>;
}) {
  const [draft, setDraft] = useState<PlanDraft | null>(() => drafts.get(id) ?? null);
  const [error, setError] = useState<string | null>(null);
  const [attempt, retry] = useState(0);
  const [swap, setSwap] = useState(false);
  const [busy, setBusy] = useState(false);
  const [filter, setFilter] = useState("");
  const list = useRef<HTMLDivElement>(null);
  const dragged = useRef<number | null>(null);
  useEffect(() => {
    if (!id || drafts.has(id)) return;
    let live = true;
    setError(null);
    void readSetPlan(id).then(data => {
      if (!live) return;
      const next = { data, tracks: data.tracks, selected: data.tracks[0]?.id ?? null };
      drafts.set(id, next); setDraft(next);
    }).catch(e => { if (live) setError(errorMessage(e)); });
    return () => { live = false; };
  }, [id, drafts, attempt]);
  const tracks = draft?.tracks ?? NO_TRACKS;
  // Tracks whose Intensity the service has not compared with the audio file yet
  // (it reads in the background, one file at a time) are asked about again,
  // less and less often, while this view is the one shown.
  const unchecked = uncheckedTracks(tracks).map(t => t.id).join(" ");
  useEffect(() => {
    if (!unchecked || !active) return;
    let live = true, wait = 2000, timer: ReturnType<typeof setTimeout> | undefined;
    const ask = async () => {
      if (!live) return;
      const settled = new Map<string, PlanTrack>();
      try {
        const backend = await getBackend();
        for (const track of uncheckedTracks(drafts.get(id)?.tracks ?? [])) {
          const now = await recheck(backend, track);
          if (!live) return;
          if (!now.unchecked) settled.set(track.id, now);
        }
      } catch { /* asked again below */ }
      const held = drafts.get(id);
      if (!live || !held) return;
      if (settled.size) {
        const next = { ...held, data: { ...held.data, tracks: withSettled(held.data.tracks, settled) }, tracks: withSettled(held.tracks, settled) };
        drafts.set(id, next); setDraft(next);
        if (!next.tracks.some(t => t.unchecked)) return;
      }
      wait = Math.min(wait * 1.5, 15000);
      timer = setTimeout(() => { void ask(); }, wait);
    };
    timer = setTimeout(() => { void ask(); }, wait);
    return () => { live = false; clearTimeout(timer); };
  }, [unchecked, active, id, drafts]);
  const route = useMemo(() => journey(tracks), [tracks]);
  const checks = useMemo(() => tracks.slice(1).map((t, i) => transition(tracks[i]!, t, draft?.data.recipe ?? {}, i + 1, tracks.length)), [tracks, draft]);
  const broken = checks.filter(c => c.broken.length > 0).length;
  const moved = draft ? movedCount(draft.data.tracks, tracks) : 0;
  const opening = tracks[0] && draft ? trackProblems(tracks[0], draft.data.recipe, 0, tracks.length) : [];
  const selected = tracks.find(t => t.id === draft?.selected);
  const selectedAt = tracks.findIndex(t => t.id === draft?.selected);
  const update = (next: PlanDraft) => { drafts.set(id, next); setDraft(next); };
  const choose = (track: PlanTrack, focus = false) => {
    if (!draft) return;
    update({ ...draft, selected: track.id });
    const row = list.current?.querySelector<HTMLElement>(`[data-plan-row="${CSS.escape(track.id)}"]`);
    row?.scrollIntoView({ block: "nearest" });
    if (focus) row?.focus({ preventScroll: true });
  };
  const move = (from: number, to: number) => { if (draft) update({ ...draft, tracks: moveTrack(tracks, from, to) }); };
  const load = async (track: PlanTrack) => {
    if (!track.row) return;
    try { await onLoad(track.row); } catch (e) { setError(`Could not play ${track.title}: ${errorMessage(e)}`); }
  };
  const replace = async (row: RowDto) => {
    if (!draft || selectedAt < 0) return;
    const inPlan = tracks.findIndex(t => t.id === row.id);
    if (inPlan >= 0) {
      const next = [...tracks]; [next[selectedAt], next[inPlan]] = [next[inPlan]!, next[selectedAt]!];
      update({ ...draft, tracks: next }); setSwap(false); return;
    }
    setBusy(true);
    try {
      const backend = await getBackend();
      const standing = await backend.setPlanRead("facts.standing", { id: row.id, kind: "situation" }) as { standing: { value: string[] | string } | null };
      const value = standing.standing?.value;
      let candidate: PlanTrack = { id: row.id, title: row.title, key: row.key, bpm: row.bpmX100 ? row.bpmX100 / 100 : null, intensity: null, target_intensity: null, position: selectedAt + 1, at: selectedAt / Math.max(1, tracks.length - 1), situations: typeof value === "string" ? [value] : value ?? [], genres: [row.genre] };
      candidate = await measured(backend, candidate, row);
      // A replacement uses its current measured mean (or the Recipe's explicit Energy fallback).
      const held = await backend.setPlanRead("intensity.show", { id: row.id }) as { intensity: { value: { summary: { intensity: number } }; stale: boolean; superseded: boolean } | null };
      candidate.intensity = held.intensity && !held.intensity.stale && !held.intensity.superseded ? held.intensity.value.summary.intensity : draft.data.recipe.intensity?.missing === "energy" && row.rating > 0 ? (row.rating - 1) / 4 : null;
      if (drafts.get(id) !== draft) throw new Error("The order changed while the replacement was being read. Choose the swap again.");
      const next = [...tracks]; next[selectedAt] = candidate;
      update({ ...draft, tracks: next, selected: candidate.id }); setSwap(false);
    } catch (e) { setError(`Could not swap track: ${errorMessage(e)}`); }
    finally { setBusy(false); }
  };
  useCommands({
    setPlanMoveUp: () => { if (selectedAt <= 0) return false; move(selectedAt, selectedAt - 1); return true; },
    setPlanMoveDown: () => { if (selectedAt < 0 || selectedAt >= tracks.length - 1) return false; move(selectedAt, selectedAt + 1); return true; },
    setPlanSwap: () => { if (!selected) return false; setSwap(true); setFilter(""); return true; },
    setPlanReset: () => { if (!draft || !moved) return false; update({ ...draft, tracks: draft.data.tracks, selected: draft.data.tracks[0]?.id ?? null }); return true; },
  }, undefined, active && draft !== null && !busy);
  if (!id) return <section className={styles.empty}><h2>Set plans</h2><p>{listingError ?? "No Set plans yet."}</p>{listingError ? <button onClick={() => { void onRetry(); }}>Retry</button> : null}<p>Build a Set plan from a Recipe to see its journey here.</p><code>wreckordbox set-plan build RECIPE --all</code><p>Recipes are edited as files.</p></section>;
  if (!draft) return <section className={styles.empty}>{error ? <><p role="alert">{error}</p><button onClick={() => retry(n => n + 1)}>Retry</button></> : <p role="status">Reading Set plan and Intensity curves…</p>}</section>;
  const candidates = draft.data.pool.filter(r => r.id !== selected?.id && `${r.title} ${r.artist}`.toLowerCase().includes(filter.toLowerCase()));
  return <section className={styles.view} data-testid="set-plan-view" onKeyDown={e => { if (["ArrowUp", "ArrowDown", "Enter", " "].includes(e.key)) e.stopPropagation(); }}>
    <header className={styles.header}>
      <div><span className={styles.eyebrow}>SET PLAN</span><h2>{draft.data.stored.name}</h2><span className={styles.dim}>{tracks.length} tracks · {time(route.total)}{route.estimated ? " estimated" : ""} · {draft.data.stored.recipe_file?.split(/[\\/]/).at(-1) ?? "Stored Recipe"}{unchecked ? ` · ${unchecked.split(" ").length} not checked against the audio yet` : ""}</span></div>
      <div className={styles.summary} role="status"><strong>{broken ? `⚠ ${broken} transitions break the Recipe` : "No known broken-rule transitions"}{checks.some(c => c.unknown.length) ? " · some data unknown" : ""}</strong><span>{moved} tracks moved{moved > 0 ? " · What-if · not saved" : " · As built"}</span></div>
    </header>
    {opening.length ? <p className={styles.notice}>⚠ Opening track: {opening.join("; ")}</p> : null}
    {error ? <p className={styles.notice} role="alert">{error} <button onClick={() => setError(null)}>Dismiss</button></p> : null}
    <SetPlanJourney tracks={tracks} recipe={draft.data.recipe} selected={draft.selected} broken={checks.map(c => c.broken)} onChoose={track => choose(track, true)} />
    <div className={styles.toolbar}><span>ORDER <span className={styles.dim}>· Drag rows · Alt ↑/↓ to move · Enter to play</span></span><div><button disabled={selectedAt <= 0} onClick={() => move(selectedAt, selectedAt - 1)} aria-label="Move selected track up">↑</button><button disabled={selectedAt < 0 || selectedAt >= tracks.length - 1} onClick={() => move(selectedAt, selectedAt + 1)} aria-label="Move selected track down">↓</button><button disabled={!selected} onClick={() => { setSwap(!swap); setFilter(""); }}>Swap track…</button><button disabled={!moved} onClick={() => update({ ...draft, tracks: draft.data.tracks, selected: draft.data.tracks[0]?.id ?? null })}>Reset order</button></div></div>
    {swap ? <div className={styles.swap} role="region" aria-label="Swap track"><label>Replace {selected?.title}<input autoFocus value={filter} onChange={e => setFilter(e.target.value)} placeholder="Find in this Recipe’s pool" /></label><button onClick={() => setSwap(false)}>Cancel</button><div>{candidates.map(row => <button key={row.id} disabled={busy} onClick={() => { void replace(row); }}>{row.title} · {row.artist} · {row.bpmX100 / 100} · {row.key}{tracks.some(t => t.id === row.id) ? " · exchange positions" : " · replace"}</button>)}{!candidates.length ? <p>No other tracks in the Recipe’s pool match.</p> : null}</div></div> : null}
    <div className={styles.columns} aria-hidden="true"><span>#</span><span>TRACK / ARTIST</span><span>BPM</span><span>KEY</span><span>INTENSITY</span><span>TIME</span><span /></div>
    <div className={styles.list} ref={list} role="list" aria-label="Set plan order">
      {tracks.map((track, i) => {
        const check = checks[i];
        const next = tracks[i + 1];
        const original = next ? draft.data.stored.plan.transitions.find(t => t.from_track === track.id && t.to_track === next.id) : undefined;
        const reason = check?.broken.length ? check.broken.join("; ") : moved ? "Within Recipe transition limits" : original?.criteria.map(c => c.reason).join(" · ") || "Within the Recipe’s transition limits";
        return <Fragment key={track.id}><div role="listitem" tabIndex={draft.selected === track.id ? 0 : -1} aria-current={draft.selected === track.id ? "true" : undefined} data-plan-row={track.id} className={styles.row} draggable onDragStart={e => { dragged.current = i; e.dataTransfer.setData("application/x-wreckordbox-plan", String(i)); e.dataTransfer.effectAllowed = "move"; }} onDragOver={e => { if (dragged.current !== null) { e.preventDefault(); e.dataTransfer.dropEffect = "move"; } }} onDrop={e => { if (dragged.current !== null) { e.preventDefault(); move(dragged.current, i); dragged.current = null; } }} onDragEnd={() => { dragged.current = null; }} onClick={() => choose(track)} onDoubleClick={() => { void load(track); }} onKeyDown={e => {
          if (e.target !== e.currentTarget) return;
          if (e.key === "ArrowUp" || e.key === "ArrowDown") { e.preventDefault(); const to = i + (e.key === "ArrowUp" ? -1 : 1); if (e.altKey) move(i, to); else if (tracks[to]) choose(tracks[to], true); }
          if (e.key === "Enter") { e.preventDefault(); void load(track); }
          if (e.key === " ") { e.preventDefault(); choose(track); }
        }}>
          <span className={styles.number}>{String(i + 1).padStart(2, "0")}</span><div className={styles.track}><strong>{track.title}</strong><span>{track.row?.artist ?? "Track unavailable"}{track.situations.length ? ` · ${track.situations.join(" / ")}` : ""}</span></div><span>{track.bpm?.toFixed(1) ?? "—"}</span><span>{track.key || "—"}</span><span title={track.unchecked ? "Intensity as last measured; not checked against the audio file yet" : track.curve ? "Measured mean used by the plan" : "No measured curve; run wreckordbox intensity measure"}>{track.intensity?.toFixed(2) ?? "—"}{track.unchecked ? " …" : !track.curve ? " ?" : ""}</span><span>{track.duration ? time(track.duration) : "—"}</span><button disabled={!track.row} aria-label={`Play ${track.title}`} onClick={e => { e.stopPropagation(); choose(track); void load(track); }}>▷</button>
        </div>{track.problem ? <div className={styles.notice}>{track.problem}</div> : null}
        {next && check ? <div className={styles.transition} data-broken={check.broken.length > 0 || undefined}>
          <span className={styles.transitionMain}>{check.broken.length ? "⚠" : "↳"} <b>{track.key || "?"} → {check.heard || "?"} · {check.key}</b><span>Tempo {check.change === null ? "unknown" : `${signed((next.bpm ?? 0) * check.factor - (track.bpm ?? 0))} BPM (${signed(check.change)}%)`}</span><span>Intensity {check.step === null ? "unknown" : signed(check.step, 2)}</span>{original?.mix_out_seconds != null || original?.mix_in_seconds != null ? <span className={styles.mix}>{[
            original.mix_out_seconds != null ? `Mix out ${time(original.mix_out_seconds)}` : null,
            original.mix_in_seconds != null ? `Mix in ${time(original.mix_in_seconds)}` : null,
          ].filter(Boolean).join(" → ")}</span> : null}</span>
          <span className={styles.reason}>{reason}{check.unknown.length ? ` · ${check.unknown.join("; ")}` : ""}</span>
        </div> : null}</Fragment>;
      })}
      {!tracks.length ? <p className={styles.empty}>This Set plan contains no tracks.</p> : null}
    </div>
    <footer className={styles.footer}>What-if edits stay in this window · not saved. <span>Mix points show only when supplied by the plan. Recipes are edited as files.</span></footer>
  </section>;
}
