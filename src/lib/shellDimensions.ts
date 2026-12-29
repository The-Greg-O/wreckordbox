/** Remembered sizes are CSS pixels, before the whole-interface scale. */
export const JOURNEY_HEIGHT = { min: 160, max: 420, initial: 240 };
export const TREE_WIDTH = { min: 150, max: 420, initial: 186 };
export const WAVEFORM_HEIGHT = { min: 140, max: 400, initial: 240 };
/** Set view's Wave height, remembered separately so lanes + order list open with >= 60% height. */
export const SET_VIEW_WAVEFORM_HEIGHT = { min: 48, max: 360, initial: 68 };
/** The Library view's track information panel: wide enough to read lyrics and long fields. */
export const INFO_WIDTH = { min: 260, max: 900, initial: 340 };
export function shellDimension(value: unknown, bounds: typeof TREE_WIDTH): number {
  return typeof value === "number" && Number.isFinite(value)
    ? Math.round(Math.min(bounds.max, Math.max(bounds.min, value))) : bounds.initial;
}
