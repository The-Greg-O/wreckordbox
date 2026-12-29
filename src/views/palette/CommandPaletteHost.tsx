/**
 * The command palette's place in the window (ticket #54), without its code.
 *
 * The palette's registry and list (`CommandPalette.tsx`, `lib/palette.ts`)
 * are a chunk of their own: nothing of them is drawn until the DJ opens the
 * palette, so the window's first paint does not wait for them.
 * `CommandPaletteHost` is drawn once by the window, in both layouts, and
 * fetches that chunk as soon as the window has drawn. Until it arrives, a
 * press of the palette's own key or of its button is remembered, and the
 * palette opens when its code is here; no press is lost.
 *
 * `CommandPaletteButton` opens the palette with the pointer, and
 * `openCommandPalette` from anywhere else.
 */
import { useEffect, useSyncExternalStore, type ComponentType } from "react";

import { useTranslation } from "@/i18n";
import { asksToOpenPalette, PALETTE_OPEN_CHORD, PALETTE_SURFACE } from "@/lib/paletteSurface";
import { describeChord, type KeyOverrides, type Platform } from "@/lib/shortcuts";
import type { PreferencesTarget } from "@/views/settings/Preferences";
import styles from "./CommandPalette.module.css";

const openers = new Set<() => void>();
/** A press that came before the palette's code: opened once it is drawn. */
let askedEarly = false;

/** The drawn palette's own opener; returns what takes it away again. */
export function registerPaletteOpener(open: () => void): () => void {
  openers.add(open);
  return () => { openers.delete(open); };
}

/** Opens the palette, unless something modal owns the keyboard. */
export function openCommandPalette(): void {
  if (openers.size === 0) {
    // Its code is still on the way: remembered, and opened by the host once drawn.
    askedEarly = true;
    loadCommandPalette().catch(() => undefined);
    return;
  }
  for (const open of [...openers]) open();
}

/**
 * Whether a modal dialog owns the keyboard: a native `<dialog>` opened with
 * `showModal()` (the browser's top layer, which nothing drawn in the page
 * can sit above or take the focus from), or an ARIA `dialog` /
 * `alertdialog` that says it is modal, or the press itself came from inside
 * any dialog. The palette does not open over one: it would be drawn under
 * it, with its field out of reach.
 */
export function modalOwnsInput(target: EventTarget | null = null): boolean {
  if (typeof document === "undefined") return false;
  if (target instanceof Element && target.closest('dialog, [role="dialog"], [role="alertdialog"]') !== null &&
      target.closest(`[${PALETTE_SURFACE}]`) === null) {
    return true;
  }
  let nativeModal: boolean;
  try {
    nativeModal = document.querySelector("dialog:modal") !== null;
  } catch {
    // An engine without `:modal`: any open native dialog counts.
    nativeModal = document.querySelector("dialog[open]") !== null;
  }
  if (nativeModal) return true;
  for (const element of document.querySelectorAll('[role="alertdialog"], [role="dialog"][aria-modal="true"]')) {
    if (element.closest(`[${PALETTE_SURFACE}]`) !== null) continue;
    if (element.getClientRects().length > 0) return true;
  }
  return false;
}

export interface CommandPaletteHostProps {
  platform: Platform;
  /** The DJ's own keys, as every key handler reads them. */
  keyOverrides: KeyOverrides;
  /** The view shell is drawn, so the old layout's parts are not. */
  shell: boolean;
  /** The Library is locked for editing (rekordbox, or Library Protection). */
  readOnly: boolean;
  /** Whether the Library's own history has an edit to undo or redo. */
  history: { undo: boolean; redo: boolean };
  /** Whether each deck holds a track. */
  loaded: { a: boolean; b: boolean };
  /** The window's menu handler: what a native menu item's click ran. */
  runMenu: (id: string) => void;
  /** From the view shell: switches to the old layout and shows the part a menu item names. */
  runOldLayout: (id: string) => void;
  /** Shows the view shell (true) or the old layout (false). */
  setShell: (on: boolean) => void;
  openPreferences: (pane: PreferencesTarget) => void;
}

let Loaded: ComponentType<CommandPaletteHostProps> | null = null;
let loading: Promise<void> | null = null;
const waiting = new Set<() => void>();
const subscribe = (listener: () => void) => { waiting.add(listener); return () => { waiting.delete(listener); }; };
const loaded = () => Loaded;

/** Fetches the palette's code; resolves once it can be drawn. A failed fetch is tried again by the next call. */
export function loadCommandPalette(): Promise<void> {
  if (Loaded !== null) return Promise.resolve();
  loading ??= import("./CommandPalette").then(
    (module) => { Loaded = module.LoadedCommandPalette; loading = null; for (const listener of [...waiting]) listener(); },
    (error: unknown) => { loading = null; throw error; },
  );
  return loading;
}

export function CommandPaletteHost(props: CommandPaletteHostProps) {
  const Palette = useSyncExternalStore(subscribe, loaded, loaded);
  const { platform } = props;
  const arrived = Palette !== null;

  useEffect(() => {
    if (arrived) return undefined;
    loadCommandPalette().catch(() => undefined);
    // The palette's own key, kept until the palette can answer it.
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented || !asksToOpenPalette(event, platform)) return;
      if (modalOwnsInput(event.target)) return;
      event.preventDefault();
      event.stopPropagation();
      if (!event.repeat) openCommandPalette();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [arrived, platform]);

  // After the palette's own effects (a child's run first), so its opener is there.
  useEffect(() => {
    if (!arrived || !askedEarly) return;
    askedEarly = false;
    openCommandPalette();
  }, [arrived]);

  return Palette === null ? null : <Palette {...props} />;
}

/** Opens the palette with the pointer, showing its key. */
export function CommandPaletteButton({ platform, className }: { platform: Platform; className?: string }) {
  const t = useTranslation();
  const key = describeChord(PALETTE_OPEN_CHORD, platform);
  return (
    <button
      type="button"
      className={className === undefined ? styles.opener : `${styles.opener} ${className}`}
      aria-label={t("Command palette")}
      aria-keyshortcuts={key}
      title={t("Command palette")}
      onClick={() => openCommandPalette()}
    >
      {/* At the shell's narrowest (wbx-45.22) a prompt glyph stands in for the word; the name stays. */}
      <svg className={styles.openerGlyph} viewBox="0 0 12 10" aria-hidden>
        <path d="M1 1.5 4.5 5 1 8.5M6 8.5h5" stroke="currentColor" strokeWidth="1.3" fill="none" />
      </svg>
      <span className={styles.openerWord}>{t("Commands")}</span>
      <kbd className={styles.key}>{key}</kbd>
    </button>
  );
}
