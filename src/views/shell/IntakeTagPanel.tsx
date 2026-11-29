/**
 * The Intake tag panel (wbx-65, `docs/design/screens/intake`): every
 * dimension of the DJ's tags as rows clicked to toggle, drawn from the
 * description the Library service reports. The dimensions that reach the
 * deck as MyTag categories carry a diamond and come first. Nothing here
 * knows how many dimensions there are or what they are called.
 *
 * State and writes are the Intake view's `TagStore` (`src/lib/tagStore.ts`):
 * a click shows at once and is written through `intake.set_tags`, one step
 * of the shared Undo. The panel reads again on every Library change, every
 * Sidecar change, when the Library is ready, and every few seconds while
 * visible (so a Tag schema edited on disk shows without a click).
 *
 * A row toggles by pointer, Space or Enter; a held key toggles once.
 * Every key on a row is the row's (`data-own-activation`, and stopped
 * here), so it never reaches the deck. In the genre tree a child implies
 * its parents, deck-facing or not; turning a parent off narrows to it. A
 * single-tag dimension replaces its tag. Values no tag stands for are
 * dashed rows marked "not in the schema"; clicking one takes it off.
 *
 * An agent's proposed tag (wbx-45.26) is a different row: dashed in the
 * theme proposal colour, marked "proposed", never a toggle. A click accepts the
 * whole proposal (wbx-hpd): in a dimension of several tags it is ADDED to
 * the tags set, which stay set (the mark reads "+ proposed", the title and
 * name say what it adds to); a single-tag dimension's tag is replaced, and
 * the chip shows what it replaces. A tag the track already holds
 * keeps its set row, and its toggle, even when the proposal names it. Y,
 * Enter and Space are the track panel's guarded path (the same one as a
 * proposed title), so this row does not stop them.
 */
import { useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type CSSProperties, type KeyboardEvent, type MouseEvent } from "react";

import { useTranslation } from "@/i18n";
import { getBackend } from "@/ipc/client";
import type { ProposalDraftMap, ProposalKey, TagProposalInfo } from "@/lib/intakeProposals";
import type { IntakeSuggestion } from "@/lib/intakeQueue";
import { tagState, type PanelDimension } from "@/lib/tagPanel";
import { tagHue } from "@/lib/tagHue";
import { acceptEffect, proposalFor } from "@/lib/tagSuggestions";
import type { TagStore } from "@/lib/tagStore";
import { INTAKE_RULE } from "@/lib/intakeQueue";
import { ProposalMeta, type FieldDecisionAction } from "./IntakeProposalControls";
import styles from "./IntakeTagPanel.module.css";

/** How often the panel reads again while visible: a schema edited on disk shows this soon. */
export const TAG_PANEL_POLL_MS = 3000;

function useStore(store: TagStore): number {
  return useSyncExternalStore(store.subscribe, store.getRevision);
}

/** Keeps `trackId`'s panel read: on mount, on Library and Sidecar changes, and while visible. */
function useTagReads(store: TagStore, trackId: string) {
  useEffect(() => {
    let live = true;
    const stops: (() => void)[] = [];
    store.refresh(trackId);
    void (async () => {
      const backend = await getBackend();
      if (!live) return;
      stops.push(backend.onLibraryChanged(() => store.refresh(trackId)));
      stops.push(backend.onLibraryReady(() => store.refresh(trackId)));
      stops.push(backend.onSidecarChanged((change) => { if (change.trackId === trackId || change.trackId === "") store.refresh(trackId); }));
    })();
    const timer = window.setInterval(() => {
      if (document.visibilityState === "visible") store.refresh(trackId);
    }, TAG_PANEL_POLL_MS);
    return () => {
      live = false;
      window.clearInterval(timer);
      for (const stop of stops) stop();
    };
  }, [store, trackId]);
}

export interface IntakeTagPanelProps {
  store: TagStore;
  trackId: string;
  /** The on-screen track's proposals, including tag rows (wbx-45.26). */
  suggestions?: readonly IntakeSuggestion[];
  /** Accepts one proposal with Review's own decision. */
  onAccept?: (suggestion: IntakeSuggestion) => void;
  onPick?: () => void;
  /** Pre-filled tag proposals per dimension, editable before saving. */
  tagProposals?: ReadonlyMap<string, TagProposalInfo>;
  proposalDrafts?: ProposalDraftMap;
  onToggleProposedTag?: (dimension: PanelDimension, tagId: string) => void;
  onDecideTagProposal?: (key: ProposalKey, action: FieldDecisionAction) => void;
  onResolveNewerTag?: (key: ProposalKey, useNewer: boolean) => void;
  busy?: boolean;
  protectLibrary?: boolean;
}

export function IntakeTagPanel({
  store,
  trackId,
  suggestions = [],
  onAccept,
  onPick,
  tagProposals,
  proposalDrafts,
  onToggleProposedTag,
  onDecideTagProposal,
  onResolveNewerTag,
  busy = false,
  protectLibrary = false,
}: IntakeTagPanelProps) {
  const t = useTranslation();
  useStore(store);
  useTagReads(store, trackId);
  const { panel, failed } = store.panel(trackId);
  const host = useRef<HTMLElement>(null);
  const [columns, setColumns] = useState(6);
  const [splitRows, setSplitRows] = useState(false);
  const [bank, setBank] = useState(0);
  useLayoutEffect(() => {
    const element = host.current;
    if (!element) return;
    const resize = (width: number) => {
      const split = width < 900;
      setSplitRows(split);
      setColumns(Math.max(1, Math.min(6, Math.floor(width / (split ? 300 : 150)))));
    };
    resize(element.clientWidth);
    const observer = new ResizeObserver(([entry]) => { if (entry) resize(entry.contentRect.width); });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);
  const count = panel?.dimensions.length ?? 0;
  const first = Math.min(bank, Math.max(0, Math.ceil(count / columns) - 1)) * columns;
  const anyDeck = panel?.dimensions.some((d) => d.deck) ?? false;
  const factsUnavailable = panel?.track?.factsUnavailable ?? null;
  const failures = store.failures().filter((failure) => failure.track === trackId && failure.kind === "failed");

  return (
    <section ref={host} className={styles.tags} aria-label={t("Tags")} data-testid="intake-tags" data-track={trackId} data-own-activation>
      {failed !== null ? (
        <p className={styles.hint} data-testid="intake-tags-unavailable">
          {panel ? t("The tags could not be refreshed") : t("The tags could not be read")}: {failed}{" "}
          <button type="button" className={styles.small} onClick={() => store.refresh(trackId)}>{t("Retry")}</button>
        </p>
      ) : panel === null ? <p className={styles.hint}>{t("Reading the tags…")}</p> : null}
      {panel?.schemaProblem ? <p className={styles.hint} data-testid="intake-tags-schema-problem">{panel.schemaProblem}</p> : null}
      {factsUnavailable !== null ? <p className={styles.hint}>{t("Tags kept as Facts could not be read")}: {factsUnavailable}</p> : null}
      {failures.length > 0 ? (
        <ul className={styles.failures} data-testid="intake-tags-failed" role="alert">
          {failures.map((failure) => (
            <li key={failure.key} data-dimension={failure.dimension} data-kind={failure.kind}>
              {failure.kind === "failed" ? t("Not saved") : t("Saved, but not recorded as your Fact")}: {failure.label}: {failure.message}{" "}
              {failure.kind === "failed" ? <button type="button" className={styles.small} onClick={() => store.retry(failure.key)}>{t("Retry")}</button> : null}
              <button type="button" className={styles.small} onClick={() => store.acknowledge(failure.key)}>{t("Dismiss")}</button>
            </li>
          ))}
        </ul>
      ) : null}
      <div className={styles.toolbar}>
      <p className={styles.legend}>
        {anyDeck ? <><span className={styles.diamond} aria-hidden="true">◆</span> {t("Shows in the Track Filter on the deck")}</> : null}
        {/* What "needs" means, in one line (hidden at half width, where the line has no room). */}
        <span className={styles.rule} data-testid="intake-needs-rule">{anyDeck ? " · " : ""}{t(INTAKE_RULE)}</span>
      </p>
      {onPick ? <button type="button" className={styles.small} onClick={onPick}>{t("Find a tag")} <kbd>T</kbd></button> : null}
      </div>
      {count > columns ? <nav className={styles.dimensionNav} aria-label={t("Tag dimensions")}>
        {panel?.dimensions.map((dimension, at) => <button key={dimension.id} type="button"
          aria-pressed={at >= first && at < first + columns}
          onClick={() => setBank(Math.floor(at / columns))}>{dimension.label}</button>)}
      </nav> : null}
      {panel?.source === "my_tags" && panel.dimensions.some((d) => d.tags.some((tag) => tag.unused))
        ? <p className={styles.hint}>{t("Dimmed tags are unused in the Library.")}</p> : null}
      {panel && panel.dimensions.length === 0 ? <p className={styles.hint}>{t("There are no tags to set: the Library has no MyTags and there is no Tag schema.")}</p> : null}
      <div className={styles.dimensions} style={{ gridTemplateColumns: `repeat(${Math.min(columns, count) || 1}, minmax(0, 1fr))` }}>
        {panel?.dimensions.map((dimension, at) => (
          <DimensionRows
            key={dimension.id}
            store={store}
            trackId={trackId}
            dimension={dimension}
            splitRows={splitRows}
            hidden={at < first || at >= first + columns}
            disabled={dimension.edit === "fact" && factsUnavailable !== null}
            suggestions={suggestions}
            onAccept={onAccept}
            tagProposal={tagProposals?.get(dimension.id)}
            proposalDrafts={proposalDrafts}
            onToggleProposedTag={onToggleProposedTag}
            onDecideTagProposal={onDecideTagProposal}
            onResolveNewerTag={onResolveNewerTag}
            busy={busy}
            protectLibrary={protectLibrary}
          />
        ))}
      </div>
    </section>
  );
}

function DimensionRows({
  store,
  trackId,
  dimension,
  hidden,
  splitRows,
  disabled,
  suggestions,
  onAccept,
  tagProposal,
  proposalDrafts,
  onToggleProposedTag,
  onDecideTagProposal,
  onResolveNewerTag,
  busy,
  protectLibrary,
}: {
  store: TagStore;
  trackId: string;
  dimension: PanelDimension;
  hidden: boolean;
  splitRows: boolean;
  disabled: boolean;
  suggestions: readonly IntakeSuggestion[];
  onAccept: ((suggestion: IntakeSuggestion) => void) | undefined;
  tagProposal?: TagProposalInfo | undefined;
  proposalDrafts?: ProposalDraftMap | undefined;
  onToggleProposedTag?: ((dimension: PanelDimension, tagId: string) => void) | undefined;
  onDecideTagProposal?: ((key: ProposalKey, action: FieldDecisionAction) => void) | undefined;
  onResolveNewerTag?: ((key: ProposalKey, useNewer: boolean) => void) | undefined;
  busy: boolean;
  protectLibrary: boolean;
}) {
  const t = useTranslation();
  const set = store.shown(trackId, dimension);
  const unmapped = store.unmapped(trackId, dimension);
  const own = (act: () => void) => (event: KeyboardEvent<HTMLButtonElement>) => {
    if (event.key !== "Enter" && event.key !== " ") return;
    // The row's own: never the deck's or the view's, and once per press.
    event.preventDefault();
    event.stopPropagation();
    if (!event.repeat) act();
  };
  const acceptProposed = (suggestion: IntakeSuggestion) => (event: MouseEvent<HTMLButtonElement>) => {
    // A double click is one decision. Enter or Space (detail 0) was already
    // decided by the guarded key path and must not accept a second time.
    if (event.detail !== 1 || !onAccept) return;
    onAccept(suggestion);
  };
  const proposalKey: ProposalKey = `tag:${dimension.id}`;
  const draft = tagProposal ? proposalDrafts?.get(proposalKey) : undefined;
  const staged = tagProposal
    ? draft === undefined
      ? tagProposal.proposedResult
      : draft.status === "dismissed"
        ? set
        : (Array.isArray(draft.value) ? (draft.value as string[]) : [])
    : null;
  const savedNames = set.map((id) => dimension.tags.find((tag) => tag.id === id)?.name ?? id);
  const savedLabel = savedNames.length > 0 ? savedNames.join(", ") : t("none");
  return (
    <div hidden={hidden} style={{ "--tag-hue": tagHue(dimension.label) } as CSSProperties} className={styles.dimension} role="group" aria-label={dimension.label} data-deck={dimension.deck ? "true" : "false"} data-single={dimension.single ? "true" : undefined} data-has-proposal={tagProposal ? "true" : undefined}>
      <span className={styles.label} aria-hidden="true">
        {dimension.label}
        {dimension.deck ? <span className={styles.diamond} title={t("Reaches the deck as a MyTag category")}> ◆</span> : null}
        {dimension.single ? <span className={styles.single}> · {t("one")}</span> : null}
      </span>
      <div className={styles.rows} data-split={splitRows && dimension.tags.length + unmapped.length > 10 || undefined}
        style={splitRows && dimension.tags.length + unmapped.length > 10 ? { gridTemplateRows: `repeat(${Math.ceil((dimension.tags.length + unmapped.length) / 2)}, auto)` } : undefined}>
        {dimension.tags.map((tag) => {
          const notOnDeck = dimension.edit === "my_tag" && tag.myTag === null;
          if (tagProposal && staged !== null && onToggleProposedTag) {
            const savedState = tagState(dimension, set, tag.id);
            const stagedState = tagState(dimension, staged, tag.id);
            const isAdd = tagProposal.proposedAdds.includes(tag.id);
            const isRemove = tagProposal.proposedRemoves.includes(tag.id);
            const visualState = isAdd && stagedState === "set"
              ? "proposed"
              : isAdd && stagedState === "off"
                ? "proposed-dropped"
                : isRemove && stagedState === "off"
                  ? "proposed-remove"
                  : stagedState;
            const editedByDj = !isAdd && !isRemove && stagedState !== savedState;
            const keptDespiteRemove = isRemove && stagedState === "set";
            const toggleHere = () => onToggleProposedTag(dimension, tag.id);
            const titleHint = notOnDeck
              ? t("Not on the deck yet: the Library has no MyTag for this tag until the Tag schema is projected.")
              : visualState === "proposed"
                ? `${t("Proposed addition")} — ${t("click to take off, Y accepts, N rejects")}`
                : visualState === "proposed-dropped"
                  ? t("Proposed addition taken off — click to include again")
                  : visualState === "proposed-remove"
                    ? `${t("Proposed removal")} — ${t("click to keep, Y accepts, N rejects")}`
                    : keptDespiteRemove
                      ? t("Proposed for removal, kept by you — click to remove")
                      : undefined;
            return (
              <button
                key={tag.id}
                type="button"
                className={styles.tagRow}
                data-tag={tag.id}
                data-my-tag={tag.myTag ?? undefined}
                data-state={visualState}
                data-edited={editedByDj ? "true" : undefined}
                data-depth={tag.depth}
                data-unused={tag.unused && stagedState === "off" && !isRemove ? "true" : undefined}
                data-suggestion={isAdd || isRemove ? tagProposal.fact.fact : undefined}
                data-proposal-token={isAdd || isRemove ? tagProposal.token : undefined}
                data-own-activation=""
                aria-pressed={stagedState === "set"}
                disabled={notOnDeck || disabled}
                title={titleHint}
                onClick={toggleHere}
                onKeyDown={own(toggleHere)}
              >
                {visualState === "proposed" ? (
                  <span className={styles.proposedMark} aria-hidden="true">
                    {set.length > 0 && tagProposal.accept === "add" ? `+ ${t("proposed")}` : t("proposed")}
                  </span>
                ) : visualState === "proposed-remove" ? (
                  <span className={styles.removeMark} aria-hidden="true">− {t("removing")}</span>
                ) : (
                  <span className={styles.stateMark} aria-hidden="true" />
                )}
                <span>{tag.name}</span>
                {keptDespiteRemove ? <span className={styles.keptMark} aria-hidden="true">{t("kept")}</span> : null}
              </button>
            );
          }

          const state = tagState(dimension, set, tag.id);
          // Legacy fallback when `tagProposals` is not supplied.
          const proposal = onAccept && state === "off" ? proposalFor(suggestions, dimension.id, tag.id) : null;
          if (proposal) {
            const confidence = proposal.confidence.toFixed(2);
            const effect = acceptEffect(dimension, set, proposal, tag.name);
            return (
              <button
                key={tag.id}
                type="button"
                className={styles.tagRow}
                data-tag={tag.id}
                data-state="proposed"
                data-suggestion={proposal.fact}
                data-proposal-token={proposal.token}
                data-own-activation=""
                aria-pressed={false}
                data-replaces={effect.kind === "replaces" ? proposal.before : undefined}
                data-adds={effect.kind === "adds" ? "" : undefined}
                aria-label={`${t("Accept proposed")} ${dimension.label} “${tag.name}” ${t("from")} ${proposal.source} (${confidence})${effect.text === "" ? "" : `; ${effect.text}`}`}
                title={effect.text === "" ? `${t("Accept")} (Y)` : `${t("Accept")} (Y): ${effect.text}`}
                onClick={acceptProposed(proposal)}
              >
                <span className={styles.proposedMark} aria-hidden="true">{effect.kind === "adds" ? `+ ${t("proposed")}` : t("proposed")}</span>
                {tag.name}
                {effect.kind === "replaces" ? <span className={styles.proposedEffect} aria-hidden="true">{t("replaces")} {proposal.before}</span> : null}
                <kbd className={styles.key} aria-hidden="true">Y</kbd>
              </button>
            );
          }
          return (
            <button
              key={tag.id}
              type="button"
              className={styles.tagRow}
              data-tag={tag.id}
              data-my-tag={tag.myTag ?? undefined}
              data-state={state}
              data-depth={tag.depth}
              data-unused={tag.unused && state === "off" ? "true" : undefined}
              aria-pressed={state === "set"}
              disabled={notOnDeck || disabled}
              title={notOnDeck
                ? t("Not on the deck yet: the Library has no MyTag for this tag until the Tag schema is projected.")
                : state === "implied" ? t("Implied by a more specific tag; click to narrow to this one") : tag.unused ? t("Unused in the Library") : undefined}
              onClick={() => store.toggle(trackId, dimension, tag.id)}
              onKeyDown={own(() => store.toggle(trackId, dimension, tag.id))}
            >
              <span className={styles.stateMark} aria-hidden="true" />{tag.name}
            </button>
          );
        })}
        {unmapped.map((value) => (
          <button
            key={`unmapped:${value.id}`}
            type="button"
            className={styles.tagRow}
            data-unmapped={value.id}
            data-state="unmapped"
            aria-label={`${value.name} (${t("not in the Tag schema")}; ${t("click to take it off")})`}
            title={t("Not in the Tag schema: kept until you take it off. Click to take it off.")}
            onClick={() => store.dropUnmapped(trackId, dimension, value.id)}
            onKeyDown={own(() => store.dropUnmapped(trackId, dimension, value.id))}
          >
            {value.name}
          </button>
        ))}
      </div>
      {tagProposal && onDecideTagProposal ? (
        <ProposalMeta
          compact
          proposalKey={proposalKey}
          fieldLabel={dimension.label}
          bound={tagProposal}
          draft={draft}
          savedText={savedLabel}
          busy={busy}
          protectLibrary={protectLibrary}
          onAction={onDecideTagProposal}
          onResolveNewer={onResolveNewerTag}
        />
      ) : null}
    </div>
  );
}

/** Failures of tag writes on tracks other than `shownTrack`: kept until acknowledged or retried. */
export function TagFailures({ store, titleOf, shownTrack }: { store: TagStore; titleOf: (id: string) => string; shownTrack: string | null }) {
  const t = useTranslation();
  useStore(store);
  const failures = store.failures().filter((failure) => failure.track !== shownTrack && failure.kind === "failed");
  if (failures.length === 0) return null;
  return (
    <ul className={styles.failures} data-testid="intake-tag-failures" role="alert" data-own-activation="">
      {failures.map((failure) => (
        <li key={failure.key} data-track={failure.track}>
          {failure.kind === "failed" ? t("Tags not saved") : t("Tags saved, not recorded as your Fact")} — “{titleOf(failure.track)}”, {failure.label}: {failure.message}{" "}
          {failure.kind === "failed" ? <button type="button" className={styles.small} onClick={() => store.retry(failure.key)}>{t("Retry")}</button> : null}
          <button type="button" className={styles.small} onClick={() => store.acknowledge(failure.key)}>{t("Dismiss")}</button>
        </li>
      ))}
    </ul>
  );
}

/**
 * The palette's way to tag (wbx-65): a dialog listing every tag as
 * "Dimension: Tag", filtered as the DJ types; Up and Down move, Enter
 * toggles the chosen tag and closes, Escape closes. Focus goes back to
 * where it was when the picker opened.
 */
export function TagPicker({ store, trackId, onClose, suggestions = [], onAccept, tagProposals, onToggleProposedTag }: IntakeTagPanelProps & { onClose: () => void }) {
  const t = useTranslation();
  useStore(store);
  useTagReads(store, trackId);
  const [query, setQuery] = useState("");
  const [at, setAt] = useState(0);
  const returnTo = useRef<Element | null>(typeof document === "undefined" ? null : document.activeElement);
  const panel = store.panel(trackId).panel;
  const options = useMemo(() => {
    const words = query.toLowerCase().split(/\s+/).filter(Boolean);
    return (panel?.dimensions ?? []).flatMap((dimension) => dimension.tags
      .filter((tag) => dimension.edit !== "my_tag" || tag.myTag !== null)
      .map((tag) => ({ dimension, tag, text: `${dimension.label}: ${tag.name}` })))
      .filter((option) => words.every((word) => option.text.toLowerCase().includes(word)));
  }, [panel, query]);
  const list = useRef<HTMLUListElement>(null);
  useEffect(() => { list.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" }); }, [at, query]);
  const close = () => {
    onClose();
    const back = returnTo.current;
    if (back instanceof HTMLElement && back.isConnected) back.focus();
  };
  const choose = (index: number) => {
    const option = options[index];
    if (!option) return;
    if (option.dimension.edit === "fact" && panel?.track?.factsUnavailable) return;
    const state = tagState(option.dimension, store.shown(trackId, option.dimension), option.tag.id);
    if (tagProposals?.has(option.dimension.id) && onToggleProposedTag) {
      onToggleProposedTag(option.dimension, option.tag.id);
    } else {
      const proposal = state === "off" ? proposalFor(suggestions, option.dimension.id, option.tag.id) : null;
      if (proposal && onAccept) onAccept(proposal);
      else store.toggle(trackId, option.dimension, option.tag.id);
    }
    close();
  };
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    event.stopPropagation();
    if (event.key === "Tab") { event.preventDefault(); return; }
    if (event.key === "Escape") { event.preventDefault(); close(); }
    else if (event.key === "ArrowDown") { event.preventDefault(); setAt((i) => Math.min(i + 1, Math.max(options.length - 1, 0))); }
    else if (event.key === "ArrowUp") { event.preventDefault(); setAt((i) => Math.max(i - 1, 0)); }
    else if (event.key === "Enter") { event.preventDefault(); if (!event.repeat) choose(at); }
  };
  return (
    <div className={styles.backdrop} onPointerDown={(event) => { if (event.target === event.currentTarget) close(); }}>
      <div className={styles.picker} role="dialog" aria-modal="true" aria-label={t("Tag the track")} data-testid="tag-picker" onKeyDown={onKeyDown} data-own-activation="">
        <input
          className={styles.search}
          aria-label={t("Find a tag")}
          placeholder={t("Find a tag: dimension or tag")}
          autoFocus
          role="combobox"
          aria-expanded="true"
          aria-controls="intake-tag-options"
          aria-activedescendant={options[at] ? `intake-tag-option-${at}` : undefined}
          value={query}
          onChange={(event) => { setQuery(event.target.value); setAt(0); }}
        />
        <p className={styles.hint}>{t("↑ ↓ move · Enter toggles or accepts · Esc closes")}</p>
        {options.length === 0 ? <p role="status">{t("No matching tags")}</p> : null}
        <ul ref={list} id="intake-tag-options" className={styles.options} role="listbox" aria-label={t("Tags")}>
          {options.map((option, index) => {
            const shown = store.shown(trackId, option.dimension);
            const state = tagState(option.dimension, shown, option.tag.id);
            const proposal = state === "off" ? proposalFor(suggestions, option.dimension.id, option.tag.id) : null;
            // What accepting does, as the chip says it (wbx-hpd): "adds to …" or "replaces … with …".
            const effect = proposal ? acceptEffect(option.dimension, shown, proposal, option.tag.name).text : "";
            return (
              <li
                key={`${option.dimension.id}:${option.tag.id}`}
                id={`intake-tag-option-${index}`}
                role="option"
                aria-selected={index === at}
                data-state={state}
                className={styles.option}
                onPointerDown={(event) => { event.preventDefault(); choose(index); }}
              >
                {option.text}{proposal ? ` (${t("proposed")}${effect ? `; ${effect}` : ""})` : ""}{state === "set" ? ` ✓` : state === "implied" ? ` (${t("implied")})` : ""}
              </li>
            );
          })}
        </ul>
      </div>
    </div>
  );
}
