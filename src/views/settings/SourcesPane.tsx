/**
 * Preferences › Sources: per-user accounts and keys for outside lookup
 * services (MusicBrainz, AcoustID, Discogs, and any future entry in the
 * backend catalogue).
 *
 * Values are fetched masked; raw values only enter this pane when the DJ
 * clicks Show for one specific field, and are cleared from component state
 * as soon as Hide, Save or Clear is clicked. There is no "test this key"
 * button: wreckordbox never uses the network.
 */
import { useCallback, useEffect, useState } from "react";

import { getSources, type SourcesField, type SourcesItem, type SourcesView } from "@/ipc/sources";
import { errorMessage } from "@/lib/errorMessage";
import layout from "./PaneLayout.module.css";
import styles from "./SourcesPane.module.css";
import { Button, Note, Section, Toggle } from "./controls";

const fieldKey = (sourceId: string, fieldId: string) => `${sourceId}:${fieldId}`;

export function SourcesPane() {
  const [view, setView] = useState<SourcesView | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  // Draft text typed by the DJ, keyed by `${sourceId}:${fieldId}`.
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  // Revealed raw values fetched on demand for one field at a time.
  const [revealed, setRevealed] = useState<Record<string, string>>({});
  // Which fields are currently drawn as plain text (`type="text"`).
  const [visible, setVisible] = useState<Record<string, boolean>>({});
  const [busySource, setBusySource] = useState<string | null>(null);
  const [cliBusy, setCliBusy] = useState(false);
  const [messages, setMessages] = useState<Record<string, { text: string; failed: boolean }>>({});
  const [cliMessage, setCliMessage] = useState<{ text: string; failed: boolean } | null>(null);

  const load = useCallback(async () => {
    try {
      const next = await getSources().read(null);
      setView(next);
      setLoadError(null);
    } catch (error) {
      setLoadError(errorMessage(error));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const clearSourceLocalState = (source: SourcesItem) => {
    setDrafts((prev) => {
      const next = { ...prev };
      for (const field of source.fields) delete next[fieldKey(source.id, field.id)];
      return next;
    });
    setRevealed((prev) => {
      const next = { ...prev };
      for (const field of source.fields) delete next[fieldKey(source.id, field.id)];
      return next;
    });
    setVisible((prev) => {
      const next = { ...prev };
      for (const field of source.fields) delete next[fieldKey(source.id, field.id)];
      return next;
    });
  };

  const toggleShow = async (source: SourcesItem, field: SourcesField) => {
    const key = fieldKey(source.id, field.id);
    if (visible[key]) {
      setVisible((prev) => ({ ...prev, [key]: false }));
      // Drop any revealed secret from component state immediately on Hide.
      setRevealed((prev) => {
        if (!(key in prev)) return prev;
        const next = { ...prev };
        delete next[key];
        return next;
      });
      return;
    }

    // If the DJ already typed a draft or the field is empty, flip visibility locally.
    if (key in drafts || !field.isSet) {
      setVisible((prev) => ({ ...prev, [key]: true }));
      return;
    }

    setBusySource(source.id);
    setMessages((prev) => {
      const next = { ...prev };
      delete next[source.id];
      return next;
    });
    try {
      const nextView = await getSources().read({ source: source.id, field: field.id });
      const matched = nextView.sources
        .find((s) => s.id === source.id)
        ?.fields.find((f) => f.id === field.id);
      setView(nextView);
      if (matched?.revealedValue !== undefined) {
        setRevealed((prev) => ({ ...prev, [key]: matched.revealedValue! }));
      }
      setVisible((prev) => ({ ...prev, [key]: true }));
    } catch (error) {
      setMessages((prev) => ({ ...prev, [source.id]: { text: errorMessage(error), failed: true } }));
    } finally {
      setBusySource(null);
    }
  };

  const saveSource = async (source: SourcesItem) => {
    const updates: Record<string, string> = {};
    for (const field of source.fields) {
      const key = fieldKey(source.id, field.id);
      if (key in drafts) {
        updates[field.id] = drafts[key] ?? "";
      }
    }
    if (Object.keys(updates).length === 0) return;

    setBusySource(source.id);
    setMessages((prev) => {
      const next = { ...prev };
      delete next[source.id];
      return next;
    });
    try {
      const nextView = await getSources().save(source.id, updates);
      setView(nextView);
      clearSourceLocalState(source);
      setMessages((prev) => ({ ...prev, [source.id]: { text: `Saved ${source.name}.`, failed: false } }));
    } catch (error) {
      setMessages((prev) => ({ ...prev, [source.id]: { text: errorMessage(error), failed: true } }));
    } finally {
      setBusySource(null);
    }
  };

  const clearSource = async (source: SourcesItem) => {
    setBusySource(source.id);
    setMessages((prev) => {
      const next = { ...prev };
      delete next[source.id];
      return next;
    });
    try {
      const nextView = await getSources().clear(source.id);
      setView(nextView);
      clearSourceLocalState(source);
      setMessages((prev) => ({ ...prev, [source.id]: { text: `Cleared ${source.name}.`, failed: false } }));
    } catch (error) {
      setMessages((prev) => ({ ...prev, [source.id]: { text: errorMessage(error), failed: true } }));
    } finally {
      setBusySource(null);
    }
  };

  const toggleCliRead = async (allow: boolean) => {
    setCliBusy(true);
    setCliMessage(null);
    try {
      const nextView = await getSources().setCliRead(allow);
      setView(nextView);
    } catch (error) {
      setCliMessage({ text: errorMessage(error), failed: true });
    } finally {
      setCliBusy(false);
    }
  };

  const corrupt = view?.corruptError ?? null;

  return <>
    <Section title="Sources">
      <p className={layout.help}>
        Lookup accounts and keys for outside assistants researching track metadata.
        Wreckordbox itself never uses the network and never sends these values anywhere.
      </p>
      <div className={styles.facts} data-testid="sources-storage-info">
        <p className={styles.fact}>
          Stored in your user configuration folder{view ? <> at <code>{view.storagePath}</code></> : null} with
          owner-only permissions (0600 on Unix). Never kept in the Library, the Sidecar, a backup, or browser storage.
        </p>
      </div>
      {loadError ? <Note failed>{loadError}</Note> : null}
      {corrupt ? <Note failed>{corrupt}</Note> : null}
    </Section>

    {view?.sources.map((source) => {
      const isBusy = busySource === source.id;
      const hasDraft = source.fields.some((f) => fieldKey(source.id, f.id) in drafts);
      const hasSaved = source.fields.some((f) => f.isSet);
      const note = messages[source.id];

      return (
        <Section key={source.id} title={source.name}>
          <p className={layout.help}>{source.summary}</p>
          {source.links.length > 0 ? (
            <div className={styles.links}>
              {source.links.map((link) => (
                <button
                  key={link.url}
                  type="button"
                  className={styles.link}
                  onClick={() => void getSources().openPage(link.url)}
                >
                  {link.label}
                </button>
              ))}
            </div>
          ) : null}

          {source.fields.map((field) => {
            const key = fieldKey(source.id, field.id);
            const isShown = visible[key] === true;
            const inputValue = key in drafts
              ? drafts[key]
              : (isShown && key in revealed ? revealed[key] : "");
            const placeholder = field.isSet && !(key in drafts)
              ? (field.masked ?? "••••••••")
              : field.hint;

            return (
              <div key={field.id} className={styles.fieldBlock}>
                <div className={styles.fieldHeader}>
                  <label htmlFor={`source-${source.id}-${field.id}`}>{field.label}</label>
                  <code className={styles.envName}>{field.envVar}</code>
                </div>
                <div className={styles.inputRow}>
                  <input
                    id={`source-${source.id}-${field.id}`}
                    className={styles.input}
                    type={isShown ? "text" : "password"}
                    autoComplete="off"
                    spellCheck={false}
                    disabled={isBusy || corrupt !== null}
                    placeholder={placeholder}
                    value={inputValue}
                    aria-label={`${source.name} ${field.label}`}
                    onChange={(event) => {
                      const next = event.target.value;
                      setDrafts((prev) => ({ ...prev, [key]: next }));
                    }}
                  />
                  <Button
                    className={styles.small}
                    disabled={isBusy || corrupt !== null || (!field.isSet && !(key in drafts))}
                    onClick={() => void toggleShow(source, field)}
                  >
                    {isShown ? "Hide" : "Show"}
                  </Button>
                </div>
                {field.isSet && !(key in drafts) && !isShown ? (
                  <p className={styles.status} data-testid={`source-masked-${source.id}-${field.id}`}>
                    Saved ({field.masked})
                  </p>
                ) : null}
              </div>
            );
          })}

          <div className={styles.actions}>
            <Button
              className={styles.primary}
              disabled={isBusy || corrupt !== null || !hasDraft}
              onClick={() => void saveSource(source)}
            >
              Save
            </Button>
            <Button
              disabled={isBusy || corrupt !== null || (!hasSaved && !hasDraft)}
              onClick={() => void clearSource(source)}
            >
              Clear
            </Button>
            {note && !note.failed ? <span className={styles.ok} role="status">{note.text}</span> : null}
          </div>
          {note?.failed ? <Note failed>{note.text}</Note> : null}
        </Section>
      );
    })}

    <Section title="Command-line access">
      <Toggle
        label="Let command-line tools read these keys"
        checked={view?.allowCliRead ?? false}
        disabled={cliBusy || view === null || corrupt !== null}
        onChange={(allow) => void toggleCliRead(allow)}
      />
      <p className={styles.dim}>
        Off by default. Turn this on only if you want <code>wreckordbox sources env</code> to print{" "}
        <code>export NAME=value</code> lines for an agent started outside wreckordbox.{" "}
        <code>wreckordbox sources list</code> always shows only whether a field is set, never its value.
      </p>
      <p className={styles.dim}>
        To pass these keys automatically to an assistant launched from wreckordbox, turn on{" "}
        “Give the assistant my Sources keys” in Preferences › Assistant.
      </p>
      {cliMessage ? <Note failed={cliMessage.failed}>{cliMessage.text}</Note> : null}
    </Section>
  </>;
}
