import { DEFAULT_PREFERENCES } from "./preferences";

/** Existing-layout tests opt in explicitly while the product defaults to the shell. */
export const LEGACY_PREFERENCES = {
  ...DEFAULT_PREFERENCES,
  view: { ...DEFAULT_PREFERENCES.view, viewShell: false },
};
