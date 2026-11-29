/**
 * The Tags view (hands-on 2026-11-28): the DJ's whole tag vocabulary on one
 * page, and which of it reaches a Stick.
 *
 * rekordbox, a Stick and the player's Track Filter know four MyTag
 * categories and no more (ADR 0006). Wreckordbox's Tag schema may hold any
 * number of dimensions, of which four at most are projected as those
 * categories; the rest are wreckordbox's own. The window did not show that
 * anywhere, so the DJ could not tell which tags would be on the deck. This
 * page does: the four deck slots across the top, every other dimension
 * below, each with its tags (the genre tree indented).
 *
 * First version: it reads and explains. It is drawn from the same
 * description as Intake's tag panel (`intake.tag_panel` with no track), so
 * the two can never disagree about what is on the deck. Changing the Tag
 * schema from here comes after the DJ has seen it.
 */
import { useEffect, useState } from "react";

import { useTranslation } from "@/i18n";
import { getBackend } from "@/ipc/client";
import type { PanelDimension, TagPanel } from "@/lib/tagPanel";
import styles from "./TagsView.module.css";

/** How many MyTag categories rekordbox has. */
const DECK_SLOTS = 4;
/** How often the page reads again while it shows: a Tag schema edited on disk appears this soon. */
const REFRESH_MS = 4000;

export function TagsView({ libraryAbsent = null }: { libraryAbsent?: string | null }) {
  const t = useTranslation();
  const [panel, setPanel] = useState<TagPanel | null>(null);
  const [failed, setFailed] = useState<string | null>(null);

  useEffect(() => {
    if (libraryAbsent !== null) return undefined;
    let gone = false;
    const read = async () => {
      try {
        const next = await (await getBackend()).intakeTagPanel(null);
        if (gone) return;
        setFailed(null);
        setPanel((was) => (was !== null && was.schemaVersion === next.schemaVersion && was.source === next.source ? was : next));
      } catch (error) {
        if (!gone) setFailed(error instanceof Error ? error.message : String(error));
      }
    };
    void read();
    const timer = window.setInterval(() => { void read(); }, REFRESH_MS);
    return () => { gone = true; window.clearInterval(timer); };
  }, [libraryAbsent]);

  if (libraryAbsent !== null) return <div className={styles.view} data-testid="tags-view"><p className={styles.note}>{t(libraryAbsent)}</p></div>;
  if (panel === null) {
    return (
      <div className={styles.view} data-testid="tags-view">
        <p className={styles.note} role={failed ? "alert" : undefined}>{failed ? `${t("The tags could not be read")}: ${failed}` : t("Reading the tags…")}</p>
      </div>
    );
  }

  const deck = panel.dimensions.filter((dimension) => dimension.deck);
  const own = panel.dimensions.filter((dimension) => !dimension.deck);
  const free = Math.max(0, DECK_SLOTS - deck.length);
  const fromSchema = panel.source === "tag_schema";

  return (
    <div className={styles.view} data-testid="tags-view" data-source={panel.source}>
      <header className={styles.head}>
        <h2 className={styles.title}>{t("Tags")}</h2>
        <p className={styles.lede}>
          {t("A Stick and the player's Track Filter carry four MyTag categories, and no more. Those four are the deck slots below. Every other dimension is wreckordbox's own: usable here and by an assistant, never on the player.")}
        </p>
        <p className={styles.source} data-testid="tags-source">
          {fromSchema
            ? t("From your Tag schema (tag-schema.toml beside the Library).")
            : t("There is no Tag schema yet, so these are the Library's own MyTag categories, and all of them are on the deck. A Tag schema is what lets you keep more than four dimensions and choose which four the deck gets.")}
        </p>
        {panel.schemaProblem ? <p className={styles.problem} role="alert">{panel.schemaProblem}</p> : null}
      </header>

      <section className={styles.band} aria-label={t("On the deck")}>
        <h3 className={styles.bandTitle}>
          <span className={styles.mark} aria-hidden>◆</span>
          {t("On the deck")}
          <span className={styles.bandCount} data-testid="tags-deck-count">{deck.length} / {DECK_SLOTS}</span>
        </h3>
        <div className={styles.slots}>
          {deck.map((dimension, at) => <Dimension key={dimension.id} dimension={dimension} slot={at + 1} />)}
          {Array.from({ length: free }, (_, at) => (
            <div key={`free-${at}`} className={`${styles.card} ${styles.free}`} data-testid="tags-free-slot">
              <div className={styles.cardHead}><span className={styles.slot}>{deck.length + at + 1}</span><span className={styles.cardName}>{t("Free slot")}</span></div>
              <p className={styles.cardNote}>{t("No dimension is projected here.")}</p>
            </div>
          ))}
        </div>
      </section>

      <section className={styles.band} aria-label={t("Wreckordbox only")}>
        <h3 className={styles.bandTitle}>
          {t("Wreckordbox only")}
          <span className={styles.bandCount} data-testid="tags-own-count">{own.length}</span>
        </h3>
        {own.length === 0 ? (
          <p className={styles.note} data-testid="tags-own-empty">
            {fromSchema
              ? t("Every dimension of your Tag schema is on the deck. A fifth dimension added to the schema would appear here.")
              : t("None yet: a dimension beyond the four needs a Tag schema.")}
          </p>
        ) : (
          <div className={styles.slots}>{own.map((dimension) => <Dimension key={dimension.id} dimension={dimension} slot={null} />)}</div>
        )}
      </section>
    </div>
  );
}

function Dimension({ dimension, slot }: { dimension: PanelDimension; slot: number | null }) {
  const t = useTranslation();
  const used = dimension.tags.filter((tag) => tag.unused !== true).length;
  const facts = [
    `${dimension.tags.length} ${dimension.tags.length === 1 ? t("tag") : t("tags")}`,
    used < dimension.tags.length ? `${dimension.tags.length - used} ${t("unused")}` : "",
    dimension.tree ? t("a tree: a child implies its parent") : "",
    dimension.single ? t("one tag a track") : "",
  ].filter((part) => part !== "").join(" · ");
  return (
    <article className={styles.card} data-testid="tags-dimension" data-dimension={dimension.id} data-deck={dimension.deck || undefined}>
      <div className={styles.cardHead}>
        {slot !== null ? <span className={styles.slot} title={t("MyTag category on the deck")}>{slot}</span> : null}
        <span className={styles.cardName}>{dimension.label}</span>
      </div>
      <p className={styles.cardNote}>{facts}</p>
      <ul className={styles.tags}>
        {dimension.tags.map((tag) => (
          <li
            key={tag.id}
            className={styles.tag}
            data-unused={tag.unused === true || undefined}
            data-off-deck={dimension.deck && tag.myTag === null ? "" : undefined}
            style={{ paddingLeft: `calc(${tag.depth} * var(--s-shell-space-5))` }}
            title={dimension.deck && tag.myTag === null ? t("Not on the deck yet: the Library has no MyTag for this tag until the Tag schema is projected.") : tag.unused === true ? t("No track carries this tag.") : undefined}
          >
            {tag.name}
          </li>
        ))}
      </ul>
    </article>
  );
}
