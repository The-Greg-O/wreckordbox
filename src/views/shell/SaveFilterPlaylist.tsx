import { useEffect, useRef, useState, type FormEvent, type KeyboardEvent, type ReactNode } from "react";
import type { SaveFilterRequest } from "@/ipc/types";
import { suggestedPlaylistName, toSaveRequest } from "@/lib/saveFilterPlaylist";
import { hasPicks, type ShellFilter, type LoadedTrack } from "@/lib/shellTrackFilter";
import { OWN_ACTIVATION } from "@/lib/shortcuts";
import styles from "./SaveFilterPlaylist.module.css";

export interface SaveFilterPlaylistOptions {
  filter: ShellFilter;
  loaded: LoadedTrack;
  /** The open list's name when it is not All Tracks. */
  within: string | null;
  keyName: (identity: string) => string;
  /** Saves; answers `null` when saved, or why it was not. */
  save: (name: string, request: SaveFilterRequest) => Promise<string | null>;
  /** Saves the tracks the filter shows now as an ordinary playlist; `null` when saved, or why not. */
  saveTracks?: (name: string) => Promise<string | null>;
  /** How many tracks the filter shows now, when known. */
  shown?: number | null;
}

type Said = { kind: "saved"; name: string; tracks?: boolean } | { kind: "refused"; message: string } | null;

/**
 * How the backend's refusal ends when the filter needs a rule with groups
 * (OR choices together with another field), which rekordbox would read as
 * another rule (`filter_playlist.rs`, `nested_refusal`; the mock says the
 * same). The form then offers the tracks shown as an ordinary playlist,
 * which both programs read the same way.
 */
export const OFFERS_ORDINARY_PLAYLIST = "as an ordinary playlist";

/**
 * "Save as intelligent playlist" in the Track Filter bar (wbx-58): a button
 * for the bar's row, and the name form and the outcome under it. The form
 * keeps the filter it was opened on in view; a refusal is shown in the
 * form with the backend's reason, and the form stays open so the DJ can
 * change the filter and save again. Every control owns its activation, so
 * Space and Enter never reach the deck; Escape closes the form.
 */
export function useSaveFilterPlaylist({ filter, loaded, within, keyName, save, saveTracks, shown }: SaveFilterPlaylistOptions): { control: ReactNode; panel: ReactNode } {
  const [open, setOpen] = useState(false);
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<Said>(null);
  const button = useRef<HTMLButtonElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const concrete = toSaveRequest(filter, null, loaded);
  const frozen = [filter.keyMatch ? `keys ${concrete.keys?.length === 0 ? "none (the key choices do not overlap)" : concrete.keys?.join(", ") || "unrestricted (no matching loaded key)"}` : null,
    filter.bpmMatch ? `BPM ${concrete.bpm_ranges?.join(", ").replaceAll("..", "–") || "unrestricted (no loaded tempo)"}` : null].filter(Boolean).join("; ");
  const empty = !hasPicks(filter) && filter.text.trim() === "";

  // What was said is about the filter it was said of.
  const saidOf = useRef(filter);
  useEffect(() => {
    if (saidOf.current !== filter && said?.kind === "saved") setSaid(null);
    saidOf.current = filter;
  }, [filter, said]);

  useEffect(() => {
    if (open) field.current?.select();
  }, [open]);

  const close = () => {
    setOpen(false);
    button.current?.focus();
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    const wanted = name.trim();
    if (wanted === "") {
      setSaid({ kind: "refused", message: "The intelligent playlist needs a name." });
      return;
    }
    setBusy(true);
    void save(wanted, toSaveRequest(filter, within, loaded)).then(
      (refusal) => {
        setBusy(false);
        if (refusal === null) {
          setSaid({ kind: "saved", name: wanted });
          close();
        } else {
          setSaid({ kind: "refused", message: refusal });
        }
      },
      (error: unknown) => {
        setBusy(false);
        setSaid({ kind: "refused", message: error instanceof Error ? error.message : String(error) });
      },
    );
  };
  const submitTracks = () => {
    const wanted = name.trim();
    if (busy || !saveTracks || wanted === "") return;
    setBusy(true);
    void saveTracks(wanted).then(
      (refusal) => {
        setBusy(false);
        if (refusal === null) {
          setSaid({ kind: "saved", name: wanted, tracks: true });
          close();
        } else {
          setSaid({ kind: "refused", message: refusal });
        }
      },
      (error: unknown) => {
        setBusy(false);
        setSaid({ kind: "refused", message: error instanceof Error ? error.message : String(error) });
      },
    );
  };
  const offerTracks = said?.kind === "refused" && saveTracks !== undefined && said.message.includes(OFFERS_ORDINARY_PLAYLIST);
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      close();
    }
  };

  const control = (
    <button
      ref={button}
      type="button"
      className={styles.open}
      aria-expanded={open}
      aria-controls={open ? "save-filter-playlist" : undefined}
      disabled={empty}
      title={empty ? "Pick something in the Track Filter first" : undefined}
      onClick={() => {
        if (open) {
          close();
          return;
        }
        setName(suggestedPlaylistName(filter, keyName));
        setSaid(null);
        setOpen(true);
      }}
    >
      Save as intelligent playlist
    </button>
  );

  const panel = (
    <>
      {open ? (
        <form
          id="save-filter-playlist"
          className={styles.form}
          aria-label="Save the filter as an intelligent playlist"
          onSubmit={submit}
          onKeyDown={onKeyDown}
          {...{ [OWN_ACTIVATION]: "" }}
        >
          {(filter.keyMatch || filter.bpmMatch) ? <p className={styles.note}>Frozen for this playlist: {frozen}. It will not follow the next loaded track.</p> : null}
          <p className={styles.note}>Saved as rekordbox reads it: one list of conditions. A filter with several choices in one field and another field picked cannot be an intelligent playlist.</p>
          <label className={styles.field}>
            Name
            <input ref={field} type="text" aria-label="Intelligent playlist name" value={name}
              onChange={(event) => setName(event.target.value)} />
          </label>
          <button type="submit" className={styles.save} disabled={busy}>{busy ? "Saving…" : "Save"}</button>
          <button type="button" className={styles.cancel} onClick={close}>Cancel</button>
          {said?.kind === "refused" ? <p className={styles.problem} role="alert">Not saved: {said.message}</p> : null}
          {offerTracks ? (
            <button type="button" className={styles.save} disabled={busy} onClick={submitTracks}>
              {typeof shown === "number" ? `Save the ${shown} ${shown === 1 ? "track" : "tracks"} shown as a playlist` : "Save the tracks shown as a playlist"}
            </button>
          ) : null}
        </form>
      ) : null}
      {!open && said?.kind === "saved" ? (
        <p className={styles.note} role="status">
          {said.tracks ? `Saved “${said.name}” as a playlist of the tracks shown. It does not update itself.` : `Saved “${said.name}” as an intelligent playlist.`}
        </p>
      ) : null}
    </>
  );

  return { control, panel };
}
