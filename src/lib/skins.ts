/**
 * Skins (wbx-k5r; docs/design/tokens.md, Skins): named, complete sets of the
 * window's colour roles, chosen in Preferences > View > Color or from the
 * command palette (`view.skin`).
 *
 * `system` is no skin: the roles are the desktop theme's (Omarchy, with the
 * DJ's theme file over it), or upstream's grey where there is none. A named
 * skin replaces the roles everywhere they are used, and the Theme waveform's
 * three colours with its own. It never touches a colour that carries meaning
 * (Prep, Energy, key lights, cues, phrases, the measured waveforms), and
 * leaves the faces, sizes and the theme file's waveform choice alone.
 *
 * Every skin keeps the contrast rule `skins.test.ts` computes from these
 * tables: text 7:1 and secondary text 4.5:1 on every ground, a visible
 * selection and focus, quiet hairlines, and an accent apart from every
 * meaning colour. Keep the tables small: they are in the start-up bundle.
 */
import type { Theme, ThemeRoles, ThemeWave } from "./themeRoles";

export type SkinId = "graphite" | "midnight" | "ember" | "ultraviolet" | "vinyl" | "booth";
/** What `view.skin` holds: a skin, or `system` to follow the desktop theme. */
export type SkinChoice = "system" | SkinId;

export interface Skin {
  /** Its name, as the DJ reads it. Not translated: it is a name. */
  name: string;
  /** What it is for, in a line. */
  mood: string;
  roles: ThemeRoles;
  /** The Theme waveform's low, mid and high bands under this skin. */
  wave: ThemeWave;
}

const skin = (
  name: string, mood: string, mode: "dark" | "light",
  [ground, panel, working, hairline, selection, border]: string[],
  [text, textDim, textBright]: string[],
  [accent, onAccent, tabFrom, tabTo]: string[],
  [low, mid, high]: string[],
): Skin => ({
  name,
  mood,
  roles: {
    mode, ground: ground!, panel: panel!, working: working!, hairline: hairline!, selection: selection!, border: border!,
    text: text!, textDim: textDim!, textBright: textBright!,
    accent: accent!, onAccent: onAccent!, tabFrom: tabFrom!, tabTo: tabTo!,
  },
  wave: { low: low!, mid: mid!, high: high! },
});

/* Grounds: deepest, panel, working, hairline, selection, border. Ink: text,
   secondary, emphasised. Accent: accent, on-accent, the tab line's two ends.
   Waveform: low, mid, high. */
export const SKINS: Record<SkinId, Skin> = {
  graphite: skin("Graphite", "Refined neutral: cool greys, a mint accent", "dark",
    ["#0b0c0e", "#131518", "#1a1d21", "#2a2e34", "#253b3a", "#4d545e"],
    ["#d6dae0", "#9aa2ad", "#f5f7fa"],
    ["#62e3c9", "#0b0c0e", "#62e3c9", "#d6dae0"],
    ["#5f7186", "#62e3c9", "#f5f7fa"]),
  midnight: skin("Midnight", "Deep navy, ice-cyan accent", "dark",
    ["#050916", "#0a1022", "#0f172e", "#1b2646", "#1a3760", "#3a4a80"],
    ["#ccd6f6", "#95a2d3", "#eef3ff"],
    ["#a5f3fc", "#050916", "#5b7cfa", "#a5f3fc"],
    ["#3d5bd9", "#58c7f3", "#e3fbff"]),
  ember: skin("Ember", "Warm charcoal, glowing orange", "dark",
    ["#0e0907", "#16100c", "#1d1612", "#33261f", "#4a2c1c", "#66503f"],
    ["#eaddd0", "#b5a08c", "#fff6ea"],
    ["#ff6a2b", "#0e0907", "#ff6a2b", "#ffc247"],
    ["#b23a1c", "#ff8a3d", "#ffe9c4"]),
  ultraviolet: skin("Ultraviolet", "Near-black, violet accent, a neon tab line", "dark",
    ["#050308", "#0b0812", "#110d1b", "#231b38", "#301c56", "#52437f"],
    ["#dcd3f0", "#9787ba", "#faf5ff"],
    ["#c04bff", "#050308", "#c04bff", "#4df3ff"],
    ["#6d2fe0", "#d65cff", "#f6e4ff"]),
  vinyl: skin("Vinyl", "Warm paper, ink text, a red accent", "light",
    ["#dfd5c0", "#ebe3d2", "#f4eee1", "#d6cab2", "#e6bda6", "#9a8d75"],
    ["#221d17", "#5a5143", "#0e0b08"],
    ["#b3261e", "#fff8ec", "#b3261e", "#8a5a00"],
    ["#b3261e", "#e0a458", "#f4eee1"]),
  booth: skin("Booth", "True black, high contrast, for bright or dim rooms", "dark",
    ["#000000", "#0d0d0d", "#000000", "#333333", "#2b4a00", "#8c8c8c"],
    ["#ffffff", "#c8c8c8", "#ffffff"],
    ["#c6ff00", "#000000", "#c6ff00", "#ffffff"],
    ["#737373", "#c6ff00", "#ffffff"]),
};

export const SKIN_IDS = Object.keys(SKINS) as SkinId[];
/** Every choice `view.skin` may hold, `system` first. */
export const SKIN_CHOICES: readonly SkinChoice[] = ["system", ...SKIN_IDS];

/** `theme` as the window shows it under `choice`: itself for `system`, else with the skin's roles and waveform colours. */
export function skinned(theme: Theme, choice: SkinChoice): Theme {
  if (choice === "system") return theme;
  const { roles, wave } = SKINS[choice];
  return { ...theme, roles, wave, skin: choice };
}
