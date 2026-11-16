/**
 * The rule of the intelligent playlist the list shows, in words above the
 * list, with "Edit rule" (round 3 of the user tests: a saved intelligent
 * playlist opened as a plain list, with no way to see or change what it
 * matches). Read-only here; the edit is the rule editor's, the one the
 * tree's menu opens.
 *
 * Loaded on demand with the editor, whose vocabulary it shares.
 *
 * A rule that nests groups of conditions (an earlier build saved such rules
 * from a compound Track Filter) is said whole, each group in brackets, with
 * a plain warning of what rekordbox reads of it: rekordbox skips the groups
 * (review 3.2, ADR 0001). The flat editor would drop the groups, so no
 * "Edit rule" is offered for one.
 */
import { useEffect, useState } from "react";

import { getBackend } from "@/ipc/client";
import type { SmartRuleRead, TrackLookups } from "@/ipc/types";
import { describeRekordboxReading, describeRule } from "@/views/tree/SmartPlaylistEditor";
import styles from "./SmartRuleLine.module.css";

type Read = { state: "reading" } | { state: "read"; rule: SmartRuleRead; tags: TrackLookups["myTagCategories"] } | { state: "failed"; why: string };

export function SmartRuleLine({ playlist, generation, onEdit }: {
  playlist: string;
  /** Bumped when the Library changes: the rule is read again. */
  generation: number;
  /** Opens the rule editor; absent when the Library takes no edits. */
  onEdit?: (() => void) | undefined;
}) {
  const [read, setRead] = useState<Read>({ state: "reading" });
  useEffect(() => {
    let live = true;
    void (async () => {
      try {
        const backend = await getBackend();
        const [rule, lookups] = await Promise.all([backend.smartRule(playlist), backend.trackLookups().catch(() => null)]);
        if (live) setRead({ state: "read", rule, tags: lookups?.myTagCategories ?? [] });
      } catch (error) {
        if (live) setRead({ state: "failed", why: error instanceof Error ? error.message : String(error) });
      }
    })();
    return () => { live = false; };
  }, [playlist, generation]);
  // `undefined` for a flat rule; else what rekordbox lists: the conditions
  // outside any group, or nothing (`null`) when there are none.
  const rekordbox = read.state === "read" ? describeRekordboxReading(read.rule, read.tags) : undefined;
  return (
    <p className={styles.line} data-testid="smart-rule" role="note">
      <span className={styles.label}>Intelligent playlist</span>
      <span className={styles.rule} title={read.state === "read" ? describeRule(read.rule, read.tags) : undefined}>
        {read.state === "reading" ? "Reading its rule…"
          : read.state === "failed" ? `Its rule cannot be shown here: ${read.why}`
            : `Rule: ${describeRule(read.rule, read.tags)}`}
      </span>
      {rekordbox !== undefined ? (
        <span className={styles.warning} role="alert">
          rekordbox reads this rule differently: it skips the bracketed groups, so there it lists {rekordbox ?? "no tracks"}. The rule editor cannot change a rule with groups.
        </span>
      ) : null}
      {read.state === "read" && rekordbox === undefined && onEdit ? <button type="button" className={styles.edit} onClick={onEdit}>Edit rule</button> : null}
    </p>
  );
}
