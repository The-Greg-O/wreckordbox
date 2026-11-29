/**
 * Preferences › Sources' commands (`src-tauri/src/sources.rs`): masked reads
 * (with optional single-field reveal), save, clear, CLI-access toggle, and
 * opening a source's registration page in the system browser.
 *
 * Kept apart from the main backend: none of it reads or changes the Library,
 * the Sidecar, or localStorage.
 *
 * The browser bundle (mock and tests) gets an in-memory stand-in that behaves
 * identically to `wreckordbox-sources` (including masking and single-field
 * reveal).
 */
import { tauriInvoke } from "./invoke";

export interface SourceLink {
  label: string;
  url: string;
}

export interface RevealTarget {
  source: string;
  field: string;
}

export interface SourcesField {
  id: string;
  label: string;
  hint: string;
  envVar: string;
  optional: boolean;
  isSet: boolean;
  masked: string | null;
  /** Present ONLY when `read` was asked to reveal this exact `(source, field)`. */
  revealedValue?: string;
}

export interface SourcesItem {
  id: string;
  name: string;
  summary: string;
  links: SourceLink[];
  fields: SourcesField[];
}

export interface SourcesView {
  storagePath: string;
  allowCliRead: boolean;
  sources: SourcesItem[];
  corruptError: string | null;
}

export interface SourcesBackend {
  read(reveal?: RevealTarget | null): Promise<SourcesView>;
  save(source: string, fields: Record<string, string>): Promise<SourcesView>;
  clear(source: string): Promise<SourcesView>;
  setCliRead(allow: boolean): Promise<SourcesView>;
  openPage(url: string): Promise<void>;
}

/** Matches `wreckordbox_sources::mask_secret` in Rust. */
export function maskSecret(value: string): string {
  if (value === "") return "";
  const chars = Array.from(value);
  if (chars.length <= 8) return "••••••••";
  return `••••••••${chars.slice(-4).join("")}`;
}

interface MockFieldSpec {
  id: string;
  label: string;
  hint: string;
  envVar: string;
  optional: boolean;
}

interface MockSourceSpec {
  id: string;
  name: string;
  summary: string;
  links: SourceLink[];
  fields: MockFieldSpec[];
}

const MOCK_CATALOG: readonly MockSourceSpec[] = [
  {
    id: "musicbrainz",
    name: "MusicBrainz",
    summary: "Title, artists, remixers, label, catalogue number, release date, ISRC and cover art. No key is needed; your contact string goes in the User-Agent header.",
    links: [{
      label: "User-Agent and rate-limiting guide",
      url: "https://musicbrainz.org/doc/MusicBrainz_API/Rate_Limiting",
    }],
    fields: [{
      id: "contact",
      label: "Contact string (User-Agent)",
      hint: "email address or project URL",
      envVar: "WRECKORDBOX_MUSICBRAINZ_CONTACT",
      optional: false,
    }],
  },
  {
    id: "acoustid",
    name: "AcoustID",
    summary: "Audio fingerprint lookup (with Chromaprint fpcalc) to match recordings to MusicBrainz when a file has no ISRC.",
    links: [
      { label: "Register an application", url: "https://acoustid.org/new-application" },
      { label: "Web service and user key", url: "https://acoustid.org/webservice" },
    ],
    fields: [
      {
        id: "application_key",
        label: "Application key",
        hint: "application key from acoustid.org",
        envVar: "WRECKORDBOX_ACOUSTID_KEY",
        optional: false,
      },
      {
        id: "user_key",
        label: "User key (required from 1 January 2027)",
        hint: "user key from acoustid.org",
        envVar: "WRECKORDBOX_ACOUSTID_USER_KEY",
        optional: true,
      },
    ],
  },
  {
    id: "discogs",
    name: "Discogs",
    summary: "Label, catalogue number, earliest release year and dance sub-genre styles.",
    links: [{
      label: "Developer settings (personal access token)",
      url: "https://www.discogs.com/settings/developers",
    }],
    fields: [{
      id: "token",
      label: "Personal access token",
      hint: "personal access token from discogs.com",
      envVar: "WRECKORDBOX_DISCOGS_TOKEN",
      optional: false,
    }],
  },
];

function tauriSources(): SourcesBackend {
  return {
    read: async (reveal = null) =>
      (await tauriInvoke())<SourcesView>("sources_read", { reveal }),
    save: async (source, fields) =>
      (await tauriInvoke())<SourcesView>("sources_save", { source, fields }),
    clear: async (source) =>
      (await tauriInvoke())<SourcesView>("sources_clear", { source }),
    setCliRead: async (allow) =>
      (await tauriInvoke())<SourcesView>("sources_set_cli_read", { allow }),
    openPage: async (url) => {
      const { openUrl } = await import("@tauri-apps/plugin-opener");
      await openUrl(url);
    },
  };
}

export interface MockSourcesOptions {
  storagePath?: string;
  allowCliRead?: boolean;
  values?: Record<string, Record<string, string>>;
  corruptError?: string | null;
}

/** In-memory stand-in for `pnpm dev:mock` and Vitest tests. */
export function createMockSources(
  options: MockSourcesOptions = {},
): SourcesBackend & { openedUrls: string[] } {
  const storagePath = options.storagePath ?? "~/.config/wreckordbox/sources.json";
  let allowCliRead = options.allowCliRead ?? false;
  const corruptError = options.corruptError ?? null;
  const store = new Map<string, Map<string, string>>();
  for (const [sourceId, fields] of Object.entries(options.values ?? {})) {
    const map = new Map<string, string>();
    for (const [fieldId, val] of Object.entries(fields)) {
      if (val.trim() !== "") map.set(fieldId, val.trim());
    }
    if (map.size > 0) store.set(sourceId, map);
  }
  const openedUrls: string[] = [];

  const snapshot = (reveal: RevealTarget | null): SourcesView => {
    if (corruptError !== null) {
      return {
        storagePath,
        allowCliRead: false,
        corruptError,
        sources: MOCK_CATALOG.map((spec) => ({
          ...spec,
          links: [...spec.links],
          fields: spec.fields.map((field) => ({
            ...field,
            isSet: false,
            masked: null,
          })),
        })),
      };
    }
    return {
      storagePath,
      allowCliRead,
      corruptError: null,
      sources: MOCK_CATALOG.map((spec) => ({
        ...spec,
        links: [...spec.links],
        fields: spec.fields.map((field) => {
          const raw = store.get(spec.id)?.get(field.id) ?? null;
          const out: SourcesField = {
            ...field,
            isSet: raw !== null,
            masked: raw !== null ? maskSecret(raw) : null,
          };
          if (reveal !== null && reveal.source === spec.id && reveal.field === field.id && raw !== null) {
            out.revealedValue = raw;
          }
          return out;
        }),
      })),
    };
  };

  return {
    openedUrls,
    read: (reveal = null) => {
      if (corruptError !== null && reveal !== null) {
        return Promise.reject(new Error(corruptError));
      }
      return Promise.resolve(snapshot(reveal ?? null));
    },
    save: (source, fields) => {
      if (corruptError !== null) return Promise.reject(new Error(corruptError));
      const spec = MOCK_CATALOG.find((s) => s.id === source);
      if (!spec) return Promise.reject(new Error(`Unknown source: ${source}.`));
      const current = store.get(source) ?? new Map<string, string>();
      for (const [fieldId, raw] of Object.entries(fields)) {
        if (!spec.fields.some((f) => f.id === fieldId)) {
          return Promise.reject(new Error(`Unknown field '${fieldId}' for source '${source}'.`));
        }
        const trimmed = raw.trim();
        if (trimmed === "") {
          current.delete(fieldId);
        } else if (/[\n\r\0]/.test(trimmed)) {
          return Promise.reject(new Error(`Invalid value for ${source}.${fieldId}: must be a single line with no null bytes.`));
        } else {
          current.set(fieldId, trimmed);
        }
      }
      if (current.size === 0) store.delete(source);
      else store.set(source, current);
      return Promise.resolve(snapshot(null));
    },
    clear: (source) => {
      if (corruptError !== null) return Promise.reject(new Error(corruptError));
      store.delete(source);
      return Promise.resolve(snapshot(null));
    },
    setCliRead: (allow) => {
      if (corruptError !== null) return Promise.reject(new Error(corruptError));
      allowCliRead = allow;
      return Promise.resolve(snapshot(null));
    },
    openPage: (url) => {
      openedUrls.push(url);
      return Promise.resolve();
    },
  };
}

let sources: SourcesBackend | null = null;

export function getSources(): SourcesBackend {
  const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
  sources ??= isTauri ? tauriSources() : createMockSources();
  return sources;
}

/** Test seam. */
export function __setSources(next: SourcesBackend | null): void {
  sources = next;
}
