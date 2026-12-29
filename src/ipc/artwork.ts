/**
 * Where a track's artwork comes from.
 *
 * A custom scheme rather than `invoke`: a JPEG is tens of kilobytes, which
 * blows the 64 KB IPC cap, and a base64 payload would cost a main-thread
 * decode for every row. An `<img src>` lets the webview fetch, decode and
 * cache it off the UI thread.
 *
 * Outside Tauri — `pnpm dev:mock` and the Playwright suite — there is no such
 * scheme, so this returns nothing and the tint stands in.
 */
import { mockArtworkUrl } from "./mock-artwork";
import { convertFileSrc } from "@tauri-apps/api/core";

const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export function artworkUrl(trackId: string): string | undefined {
  if (!isTauri) return typeof __RBL_MOCK_BACKEND__ !== "undefined" && __RBL_MOCK_BACKEND__ ? mockArtworkUrl(trackId) : undefined;
  // The scheme's root as this platform's webview spells it: `rbl://localhost/`
  // on macOS and Linux, `http://rbl.localhost/` on Windows, where WebView2
  // does not load custom schemes and `rbl://` fails as an unknown scheme.
  // Both reach the handler as `rbl://localhost/…`.
  //
  // The backend resolves the id against the library; it never takes a path
  // from here, so nothing in the webview can name a file to read.
  return `${convertFileSrc("", "rbl")}artwork/${encodeURIComponent(trackId)}`;
}

/**
 * Whether the image has to be asked for with CORS, and how.
 *
 * WebKitGTK 2.54.0 and 2.54.1 refuse a plain (no-CORS) request to a scheme
 * the app serves when the page itself came over HTTP, as it does from the dev
 * server under `pnpm dev`: "Unsafe attempt to load URL rbl://…", and the app
 * is never asked. Every sleeve was blank there, a Stick's and the Library's
 * alike, while the built app, whose page is `tauri://localhost`, showed them
 * (#44). A CORS request is let through, and the backend already answers an
 * image with `Access-Control-Allow-Origin: *`. WebKitGTK 2.54.2 dropped the
 * check (https://bugs.webkit.org/show_bug.cgi?id=326992).
 *
 * Only there: the built app on Linux, and macOS and Windows in any form, ask
 * as they always have.
 */
export function artworkCrossOrigin(
  src: string,
  page: string = window.location.protocol,
  agent: string = window.navigator.userAgent,
): "anonymous" | undefined {
  const overHttp = /^https?:/i;
  // Windows' `http://rbl.localhost/…` is an ordinary web address already.
  return /\bLinux\b/.test(agent) && overHttp.test(page) && !overHttp.test(src) ? "anonymous" : undefined;
}

/**
 * Attempts after the first, which is enough to outlast the library opening.
 *
 * A sleeve asked for before the library is open fails, and an `<img>` never
 * asks again on its own: the square would stay empty for as long as the row
 * stayed on screen. Three more tries cover the second the library takes.
 */
export const ARTWORK_RETRIES = 3;

/** The first wait, doubling on each attempt after it. */
export const ARTWORK_RETRY_MS = 250;

/** How long to wait before asking again, or null once there is no point. */
export function retryDelay(attempt: number): number | null {
  if (!Number.isInteger(attempt) || attempt < 0) return null;
  if (attempt >= ARTWORK_RETRIES) return null;
  return ARTWORK_RETRY_MS * 2 ** attempt;
}

/**
 * The source for one attempt.
 *
 * The attempt goes in the query because a browser will not re-request a URL it
 * has already failed on; the backend resolves the id and ignores the rest.
 */
export function attemptUrl(src: string, attempt: number): string {
  return attempt <= 0 ? src : `${src}?retry=${attempt}`;
}
