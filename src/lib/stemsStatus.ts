/**
 * Whether a track has Stems (wbx-67), in the view's terms. The service's
 * `stems.status` only reads: it never marks Stems stale or makes a
 * Sidecar, so the window may ask each time a track is loaded.
 */
export type StemsState = "none" | "current" | "stale";

/**
 * How `state` stands to the track's audio file (wbx-2ce). `unchecked`: the
 * service has not compared the Stems with the audio the file holds now
 * (the disk has not answered, or the file is being read in the
 * background); `state` is then as last recorded, and the window asks again.
 */
export type StemsAudio = "checked" | "unchecked" | "missing";

export interface StemsStatus {
  state: StemsState;
  /** When the Stems the state describes were made (ms since the epoch). */
  madeAt: number | null;
  /** The track any client is separating now. */
  separating: string | null;
  /** Why the state could not be read in full (audio missing, Sidecar refused). */
  unavailable: { code: string; message: string } | null;
  /** Whether `state` was compared with the audio the file holds now. */
  audio: StemsAudio;
  /** Why nothing can be split on this computer (no separation engine), or `null`. */
  engineMissing: string | null;
}

/** The service's snake_case answer as the view reads it; unknown fields ignored. */
export function fromServiceStatus(raw: unknown): StemsStatus {
  const value = (raw ?? {}) as Record<string, unknown>;
  const state = value.state === "current" || value.state === "stale" ? value.state : "none";
  const unavailable = value.unavailable as { code?: unknown; message?: unknown } | null | undefined;
  return {
    state,
    madeAt: typeof value.made_at === "number" ? value.made_at : null,
    separating: typeof value.separating === "string" ? value.separating : null,
    unavailable: unavailable && typeof unavailable.message === "string"
      ? { code: typeof unavailable.code === "string" ? unavailable.code : "", message: unavailable.message }
      : null,
    audio: value.audio === "unchecked" || value.audio === "missing" ? value.audio : "checked",
    engineMissing: typeof value.engine_missing === "string" ? value.engine_missing : null,
  };
}
